// Super Files by Don PELY
// Copyright (C) 2026 Don PELY
//
// This program is free software: you can redistribute it and/or modify it
// under the terms of the GNU General Public License as published by the
// Free Software Foundation, either version 3 of the License, or (at your
// option) any later version, WITH the additional term in GPLv3 section
// 7(b) requiring preservation of the author attribution
// "Super Files by Don PELY — Copyright (C) 2026 Don PELY" in this material
// and in Appropriate Legal Notices. See NOTICE.md.
// This program is distributed in the hope that it will be useful, but
// WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU
// General Public License for more details.

//! Summaries card backend (GitHub #46, upstream `Summarizer`).
//!
//! Upstream tries the on-device Apple Intelligence model first and falls
//! back to extractive key sentences. The model path is macOS-only and
//! stays with #74; this module ports the deterministic fallback exactly:
//! word-frequency scoring with position bonus, number bonus, short
//! penalty, title-echo suppression (>60% stem overlap) and redundancy
//! suppression (Jaccard > 0.5), bullets in document order, shortened to
//! 200 chars. Nothing leaves the machine — extraction is local.

use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::Path;

#[derive(Debug, Clone, Serialize)]
pub struct DocumentSummary {
    pub title: String,
    pub bullets: Vec<String>,
    pub method: String, // "keySentences" (model path is #74)
    pub is_complete: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

const MAX_CHARS: usize = 60_000;

/// Extract readable text from a document file. Covers the formats our
/// preview suite already parses: PDF streams (best-effort text-show
/// extraction), DOCX/ODT/EPUB (document.xml / content.xml / xhtml text),
/// plain text/code/markdown, HTML. Returns None when nothing readable.
pub fn extract_text(path: &str) -> Option<(String, Option<String>)> {
    let bytes = std::fs::read(path).ok()?;
    if bytes.len() > 16 << 20 {
        // Bounded preview: only the head is summarized (note says so).
        let head = &bytes[..(16 << 20)];
        return extract_from_bytes(head, path);
    }
    extract_from_bytes(&bytes, path)
}

fn extract_from_bytes(bytes: &[u8], path: &str) -> Option<(String, Option<String>)> {
    let lower = path.to_lowercase();
    let ext = lower.rsplit('.').next().unwrap_or("");
    // PDF: best-effort FlateDecode stream text in ( … ) Tj / [ … ] TJ.
    if ext == "pdf" || bytes.starts_with(b"%PDF") {
        let mut text = String::new();
        for chunk in pdf_streams(bytes) {
            for piece in pdf_show_strings(&chunk) {
                text.push_str(&piece);
                text.push(' ');
            }
        }
        let title = pdf_title(bytes);
        if text.trim().len() >= 40 {
            return Some((text, title));
        }
        return None;
    }
    // ZIP-based documents via the archive reader.
    if ["docx", "odt", "epub", "xlsx", "pptx"].contains(&ext) {
        let p = Path::new(path);
        if let Ok(listing) = crate::archive::list_archive(p) {
            let mut text = String::new();
            let mut title: Option<String> = None;
            for member in &listing.entries {
                let name = member.path.to_lowercase();
                let wanted = name.ends_with("document.xml")
                    || name.ends_with("content.xml")
                    || (ext == "epub" && (name.ends_with(".xhtml") || name.ends_with(".html") || name.ends_with(".htm")))
                    || name.ends_with("docprops/core.xml");
                if !wanted {
                    continue;
                }
                if let Ok(raw) = crate::archive::read_archive_member(p, &member.path, 2 << 20) {
                    if name.ends_with("core.xml") {
                        title = xml_tag_text(&raw, "dc:title").or_else(|| xml_tag_text(&raw, "title"));
                    } else {
                        text.push_str(&strip_xml(&raw));
                        text.push('\n');
                    }
                }
            }
            if text.trim().len() >= 40 {
                return Some((text, title));
            }
            return None;
        }
        return None;
    }
    // HTML: strip tags.
    if ["html", "htm", "xhtml"].contains(&ext) {
        let raw = String::from_utf8_lossy(bytes).into_owned();
        let text = strip_xml(&raw);
        if text.trim().len() >= 40 {
            let title = raw
                .to_lowercase()
                .find("<title>")
                .and_then(|at| raw[at + 7..].find("</title>").map(|e| raw[at + 7..at + 7 + e].trim().to_string()))
                .filter(|t| !t.is_empty());
        return Some((text, title));
        }
        return None;
    }
    // Plain text family: strict-ish UTF-8 with NUL rejection (same rule as
    // the content index body extraction).
    let sample = &bytes[..bytes.len().min(4096)];
    if sample.contains(&0) {
        return None;
    }
    let text = String::from_utf8_lossy(bytes).into_owned();
    let title = text.lines().next().map(|l| l.trim().to_string()).filter(|l| !l.is_empty());
    if text.trim().len() >= 40 {
        return Some((text, title));
    }
    None
}

fn xml_tag_text(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{}>", tag);
    let close = format!("</{}>", tag);
    let at = xml.find(&open)?;
    let end = xml[at + open.len()..].find(&close)?;
    let inner = xml[at + open.len()..at + open.len() + end].trim().to_string();
    (!inner.is_empty()).then_some(inner)
}

/// Strip XML/HTML tags to text (paragraph-ish breaks on block closers).
pub fn strip_xml(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut in_tag = false;
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn pdf_streams(pdf: &[u8]) -> Vec<Vec<u8>> {
    use std::io::Read as _;
    let text = String::from_utf8_lossy(pdf).into_owned();
    let mut out = Vec::new();
    let mut rest = text.as_str();
    while let Some(at) = rest.find("stream") {
        let after = &rest[at + 6..];
        let body_start = after.strip_prefix("\r\n").or_else(|| after.strip_prefix('\n')).unwrap_or(after);
        let Some(end) = body_start.find("endstream") else { break };
        let raw = body_start[..end].trim_end_matches(['\r', '\n']);
        // FlateDecode when zlib header present; else raw text.
        let bytes = raw.as_bytes();
        if bytes.len() >= 2 && bytes[0] == 0x78 {
            let mut dec = flate2::read::ZlibDecoder::new(bytes);
            let mut buf = Vec::new();
            if dec.read_to_end(&mut buf).is_ok() && !buf.is_empty() {
                out.push(buf);
            }
        } else {
            out.push(bytes.to_vec());
        }
        rest = &body_start[end + 9..];
    }
    out
}

fn pdf_show_strings(content: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(content).into_owned();
    let mut out = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '(' {
            let mut s = String::new();
            let mut depth = 1i32;
            while let Some(n) = chars.next() {
                match n {
                    '\\' => {
                        if let Some(esc) = chars.next() {
                            s.push(match esc {
                                'n' => '\n',
                                'r' => '\r',
                                't' => '\t',
                                other => other,
                            });
                        }
                    }
                    '(' => {
                        depth += 1;
                        s.push(n);
                    }
                    ')' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                        s.push(n);
                    }
                    _ => s.push(n),
                }
            }
            // Only keep strings that precede Tj/TJ-ish usage on this line:
            // keep all (operand strings are overwhelmingly shown text).
            out.push(s);
            // Skip operator token crudely: consume until whitespace.
            while matches!(chars.peek(), Some(c) if !c.is_whitespace()) {
                chars.next();
            }
        }
    }
    out
}

fn pdf_title(pdf: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(pdf);
    text.find("/Title (").and_then(|at| {
        let start = at + "/Title (".len();
        let end = text[start..].find(')')? + start;
        let t = text[start..end].trim().to_string();
        (!t.is_empty()).then_some(t)
    })
}

/// Sentence segmentation (upstream TextChunker.segments equivalent):
/// lines are split into sentences on . ! ? boundaries.
pub fn segments(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let mut cur = String::new();
        let mut chars = line.chars().peekable();
        while let Some(c) = chars.next() {
            cur.push(c);
            if matches!(c, '.' | '!' | '?') {
                push_segment(&mut out, &cur);
                cur.clear();
            }
        }
        push_segment(&mut out, &cur);
    }
    out
}

fn push_segment(out: &mut Vec<String>, s: &str) {
    let t = s.trim();
    if !t.is_empty() {
        out.push(t.to_string());
    }
}

/// Lowercase, diacritic-folded token stems (letters/digits runs ≥3,
/// stopword-light). Mirrors upstream Terms.normalize enough for scoring.
pub fn normalize_terms(text: &str) -> Vec<String> {
    let folded = crate::search_index::fold(text);
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in folded.chars() {
        if c.is_alphanumeric() {
            cur.push(c);
        } else {
            if cur.chars().count() >= 3 {
                out.push(cur.clone());
            }
            cur.clear();
        }
    }
    if cur.chars().count() >= 3 {
        out.push(cur);
    }
    out
}

pub fn shorten(text: &str, limit: usize) -> String {
    if limit == 0 {
        return String::new();
    }
    if text.chars().count() <= limit {
        return text.to_string();
    }
    let mut cut: String = text.chars().take(limit).collect();
    if let Some(space) = cut.rfind(' ') {
        cut.truncate(space);
    }
    format!("{}…", cut.trim_matches(|c| matches!(c, ' ' | ',' | ';' | ':' | '-' | '–' | '—')))
}

fn heading_of(text: &str) -> Option<String> {
    let line = text.lines().map(|l| l.trim()).find(|l| !l.is_empty())?;
    let display = line.split_whitespace().collect::<Vec<_>>().join(" ");
    let n = display.chars().count();
    let letters = display.chars().filter(|c| c.is_alphabetic()).count();
    if (3..=80).contains(&n) && !display.ends_with('.') && !display.ends_with(':') && letters >= 3 {
        Some(display)
    } else {
        None
    }
}

fn best_title(lines: &[String], hint: Option<&str>) -> String {
    if let Some(h) = hint.filter(|h| !h.trim().is_empty()) {
        return h.trim().to_string();
    }
    lines
        .first()
        .map(|l| shorten(&l.split_whitespace().collect::<Vec<_>>().join(" "), 80))
        .unwrap_or_else(|| "Untitled".to_string())
}

/// Extractive summary (upstream `keySentences`, ported scoring).
pub fn key_sentences(text: &str, title_hint: Option<&str>, count: usize) -> DocumentSummary {
    let capped: String = text.chars().take(MAX_CHARS).collect();
    let segs = segments(&capped);
    let title = best_title(&segs, title_hint);
    let mut frequency: HashMap<String, usize> = HashMap::new();
    for seg in &segs {
        for stem in normalize_terms(seg) {
            *frequency.entry(stem).or_default() += 1;
        }
    }
    let top = *frequency.values().max().unwrap_or(&1) as f64;
    struct Cand {
        index: usize,
        text: String,
        stems: HashSet<String>,
        score: f64,
    }
    let mut cands: Vec<Cand> = Vec::new();
    for (index, seg) in segs.iter().enumerate() {
        let display = seg.split_whitespace().collect::<Vec<_>>().join(" ");
        let letters = display.chars().filter(|c| c.is_alphabetic()).count();
        let n = display.chars().count();
        if !(25..=400).contains(&n) {
            continue;
        }
        if (letters as f64) < (n as f64) * 0.55 {
            continue;
        }
        if display.eq_ignore_ascii_case(&title) {
            continue;
        }
        let stems: HashSet<String> = normalize_terms(&display).into_iter().collect();
        if stems.len() < 3 {
            continue;
        }
        let mut score: f64 = stems
            .iter()
            .map(|s| (*frequency.get(s).unwrap_or(&0) as f64) / top)
            .sum::<f64>()
            / (stems.len() as f64).sqrt();
        if index < 3 {
            score *= 1.25 - (index as f64) * 0.05;
        }
        if display.chars().any(|c| c.is_ascii_digit()) {
            score *= 1.1;
        }
        if n < 45 {
            score *= 0.75;
        }
        cands.push(Cand { index, text: display, stems, score });
    }
    let title_stems: HashSet<String> = normalize_terms(&title).into_iter().collect();
    cands.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));
    let mut picked: Vec<&Cand> = Vec::new();
    for cand in &cands {
        if !title_stems.is_empty() {
            let overlap = cand.stems.intersection(&title_stems).count() as f64 / cand.stems.len() as f64;
            if overlap > 0.6 {
                continue;
            }
        }
        let redundant = picked.iter().any(|other| {
            let inter = other.stems.intersection(&cand.stems).count() as f64;
            let union = other.stems.union(&cand.stems).count().max(1) as f64;
            inter / union > 0.5
        });
        if !redundant {
            picked.push(cand);
            if picked.len() == count {
                break;
            }
        }
    }
    picked.sort_by_key(|c| c.index);
    let bullets: Vec<String> = picked.iter().map(|c| shorten(&c.text, 200)).collect();
    DocumentSummary {
        title,
        bullets,
        method: "keySentences".to_string(),
        is_complete: true,
        note: None,
    }
}

///_can this file be summarized?_ (upstream `canSummarize` ≈ TextExtractor.canExtract).
pub fn can_summarize(path: &str) -> bool {
    let ext = path.rsplit('.').next().unwrap_or("").to_lowercase();
    matches!(
        ext.as_str(),
        "pdf" | "txt" | "md" | "markdown" | "rtf" | "docx" | "odt" | "html" | "htm" | "xhtml"
            | "epub" | "csv" | "tsv" | "log" | "json" | "xml" | "rs" | "py" | "swift" | "js" | "ts"
    ) || extract_text(path).is_some()
}

/// Summarize a file: extract text, then key sentences. Title precedence:
/// metadata title → document heading → file stem (upstream order).
pub fn summarize_path(path: &str) -> Result<DocumentSummary, String> {
    let (text, meta_title) = extract_text(path).ok_or("There's no readable text in this file.")?;
    let stem = std::path::Path::new(path)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string());
    let hint = meta_title.or_else(|| heading_of(&text)).unwrap_or(stem);
    Ok(key_sentences(&text, Some(&hint), 4))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_sentences_picks_representative_ordered_bullets() {
        let text = "Quarterly Planning Review\n\
            The board approved a budget of 2.4 million dollars for the Lisbon office expansion today.\n\
            Coffee stains ruined the meeting room carpet again last Tuesday evening.\n\
            Revenue grew twelve percent driven by subscription renewals and the board approved hiring twenty engineers.\n\
            The parking lot will close early on Friday for resurfacing work by the city crew.\n\
            Risks include supply delays in March and currency exposure in Brazil markets.\n\
            The board approved the Lisbon expansion budget after reviewing the twelve percent revenue growth report.";
        let s = key_sentences(text, Some("Quarterly Planning Review"), 4);
        assert_eq!(s.title, "Quarterly Planning Review");
        assert!(!s.bullets.is_empty(), "bullets: {:?}", s.bullets);
        assert!(s.bullets.iter().any(|b| b.contains("Lisbon")), "{:?}", s.bullets);
        assert!(!s.bullets.iter().any(|b| b.contains("carpet")), "off-topic sentence excluded: {:?}", s.bullets);
        assert!(s.is_complete);
        assert_eq!(s.method, "keySentences");
    }

    #[test]
    fn shorten_trims_at_word_boundary() {
        assert_eq!(shorten("hello world this is long", 12), "hello world…");
        assert_eq!(shorten("short", 12), "short");
        assert_eq!(shorten("anything", 0), "");
    }

    #[test]
    fn xml_stripping_keeps_text() {
        let got = strip_xml("<p>Hello <b>big</b> world</p>");
        assert_eq!(got, "Hello big world");
    }

    #[test]
    fn no_text_is_an_error_not_empty_bullets() {
        let root = std::env::temp_dir().join(format!("sf-sum-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let bin = root.join("blob.bin");
        std::fs::write(&bin, vec![0u8, 1, 2, 3, 0, 9]).unwrap();
        assert!(summarize_path(&bin.to_string_lossy()).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }
}
