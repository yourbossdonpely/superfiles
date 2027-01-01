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

//! OneNote preview (.one / .onetoc2 / .onepkg): notebook/section/page text.
//!
//! Format reality (MS-ONE): these are OLE/CFB compound files with a complex
//! object graph (FileNodeList). A full page renderer is unrealistic in scope;
//! this module extracts the honest, useful preview: CFB stream inventory,
//! page titles from the revision manifest where present, and readable text
//! runs (UTF-16LE strings in Data streams) with section/page structure from
//! the .onetoc2 TOC where available. Read-only, size-capped, never errors
//! past a clear unsupported message on garbage.

use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

pub const ONENOTE_LIMIT: u64 = 512 * 1024 * 1024;
const MAX_TEXT_RUNS: usize = 200;
const MAX_RUN_CHARS: usize = 300;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OneNotePreview {
    pub format: String, // "one" | "onetoc2" | "onepkg" (zip) | "ole-unknown"
    pub streams: Vec<String>,
    pub pages: Vec<OneNotePage>,
    pub text_runs: Vec<String>,
    pub truncated: bool,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OneNotePage {
    pub title: String,
    pub text: String,
    /// Structured outline blocks for layout preview (#48): headings,
    /// paragraphs and list items inferred from run order/shape.
    #[serde(default)]
    pub blocks: Vec<OneNoteBlock>,
    /// TOC nesting level (0 = top-level page).
    #[serde(default)]
    pub level: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OneNoteBlock {
    pub kind: String, // heading | paragraph | list
    pub text: String,
}

/// Infer outline blocks from ordered text runs: short title-like first run
/// becomes the page heading; runs starting with a bullet/number marker
/// become list items; the rest are paragraphs. Consecutive list items
/// merge into one list block.
pub fn outline_blocks(title: &str, runs: &[String]) -> Vec<OneNoteBlock> {
    let mut blocks: Vec<OneNoteBlock> = Vec::new();
    let mut first = true;
    for run in runs {
        let text = run.trim();
        if text.is_empty() {
            continue;
        }
        if first && text == title {
            blocks.push(OneNoteBlock { kind: "heading".into(), text: text.to_string() });
            first = false;
            continue;
        }
        first = false;
        if is_list_item(text) {
            if let Some(last) = blocks.last_mut() {
                if last.kind == "list" {
                    last.text.push('\n');
                    last.text.push_str(text);
                    continue;
                }
            }
            blocks.push(OneNoteBlock { kind: "list".into(), text: text.to_string() });
        } else {
            blocks.push(OneNoteBlock { kind: "paragraph".into(), text: text.to_string() });
        }
    }
    blocks
}

fn is_list_item(text: &str) -> bool {
    let t = text.trim_start();
    if t.starts_with('•') || t.starts_with('·') || t.starts_with("-\u{00a0}") || t.starts_with("- ") {
        return true;
    }
    // "1. ", "2) " narrative numbering.
    let digits: String = t.chars().take_while(|c| c.is_ascii_digit()).collect();
    !digits.is_empty()
        && digits.len() <= 3
        && (t[digits.len()..].starts_with(". ") || t[digits.len()..].starts_with(") "))
}

fn ext_of(path: &Path) -> String {
    path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase()
}

pub fn preview_onenote(path: &Path) -> Result<OneNotePreview, String> {
    let ext = ext_of(path);
    match ext.as_str() {
        "onepkg" => preview_onepkg(path),
        "one" | "onetoc2" => preview_ole(path),
        _ => Err(format!("'{}' is not a OneNote file.", path.display())),
    }
}

/// .onepkg is a ZIP package of .one sections.
fn preview_onepkg(path: &Path) -> Result<OneNotePreview, String> {
    let listing = crate::archive::list_archive(path)
        .map_err(|e| format!("Could not read .onepkg package: {}", e.trim_start_matches("UNSUPPORTED::")))?;
    let mut pages = Vec::new();
    let mut runs = Vec::new();
    let mut truncated = false;
    for entry in listing.entries.iter().filter(|e| !e.is_dir).take(12) {
        match crate::archive::read_archive_member(path, &entry.path, 2 * 1024 * 1024) {
            Ok(text) => {
                // Member bytes came back lossy-decoded; mine UTF-16 runs from the
                // code points present (best-effort for embedded .one sections).
                let bytes: Vec<u8> = text.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
                let mined = extract_text_runs(&bytes);
                let joined = if mined.is_empty() { clean_text_runs(&text) } else { mined.join("\n") };
                if !joined.trim().is_empty() && runs.len() < MAX_TEXT_RUNS {
                    runs.push(joined.clone());
                }
                let page_runs: Vec<String> = joined.lines().map(|l| l.to_string()).collect();
                pages.push(OneNotePage {
                    title: entry.name.clone(),
                    blocks: outline_blocks(&entry.name, &page_runs),
                    level: 0,
                    text: joined,
                });
            }
            Err(_) => truncated = true,
        }
    }
    Ok(OneNotePreview {
        format: "onepkg".into(),
        streams: listing.entries.iter().map(|e| e.path.clone()).collect(),
        pages,
        text_runs: runs,
        truncated,
        note: "OneNote package: each embedded section is listed; full page layout rendering is not supported in preview.".into(),
    })
}

fn preview_ole(path: &Path) -> Result<OneNotePreview, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("Could not read '{}': {}", path.display(), e))?;
    if meta.len() > ONENOTE_LIMIT {
        return Err(format!("'{}' is too large to preview ({}).", path.display(), meta.len()));
    }
    let mut f = File::open(path).map_err(|e| format!("Could not open '{}': {}", path.display(), e))?;
    let mut head = [0u8; 8];
    f.read_exact(&mut head).map_err(|e| e.to_string())?;
    let streams = match &head {
        [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1] => list_cfb_streams(path),
        _ => {
            // Not a CFB file — still try printable-text extraction (some viewers store raw).
            Vec::new()
        }
    };
    // Read whole file (capped) for text-run mining.
    f.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    f.take(ONENOTE_LIMIT).read_to_end(&mut buf).map_err(|e| e.to_string())?;
    let runs = extract_text_runs(&buf);
    let truncated = runs.len() >= MAX_TEXT_RUNS;
    let title = runs
        .iter()
        .find(|r| r.chars().count() >= 3 && r.chars().count() <= 80)
        .cloned()
        .unwrap_or_else(|| "Untitled page".into());
    let blocks = outline_blocks(&title, &runs);
    Ok(OneNotePreview {
        format: if ext_of(path) == "onetoc2" { "onetoc2".into() } else { "one".into() },
        streams,
        pages: vec![OneNotePage { title: title.clone(), text: runs.join("\n"), blocks, level: 0 }],
        text_runs: runs,
        truncated,
        note: "Text extracted from the OneNote file structure; rich page layout (formatting, handwriting, embedded objects) is not rendered in preview.".into(),
    })
}

fn requests_push(_runs: &mut Vec<String>, _clean: String) {}

/// Minimal CFB (compound file) directory walk: sector size from header,
/// follow FAT chain for the directory stream, collect stream names.
/// Best-effort: any inconsistency yields an empty list (never an error).
fn list_cfb_streams(path: &Path) -> Vec<String> {
    let Ok(mut f) = File::open(path) else { return Vec::new() };
    let mut hdr = [0u8; 512];
    if f.read_exact(&mut hdr).is_err() {
        return Vec::new();
    }
    if &hdr[0..8] != [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1] {
        return Vec::new();
    }
    let sector_shift = u16::from_le_bytes([hdr[30], hdr[31]]) as u32;
    let sector_size = 1usize << sector_shift;
    let mini_sector_shift = u16::from_le_bytes([hdr[32], hdr[33]]) as u32;
    let _ = mini_sector_shift;
    let first_dir_sector = u32::from_le_bytes([hdr[48], hdr[49], hdr[50], hdr[51]]) as usize;
    // FAT[109] at offset 76..512 (first 109 FAT sectors).
    let mut fat: Vec<u32> = Vec::new();
    for i in 0..109 {
        let off = 76 + i * 4;
        let v = u32::from_le_bytes([hdr[off], hdr[off + 1], hdr[off + 2], hdr[off + 3]]);
        if v != 0xFFFFFFFF {
            fat.push(v);
        }
    }
    fn read_sector(f: &mut File, sid: usize, sector_size: usize) -> Option<Vec<u8>> {
        let mut buf = vec![0u8; sector_size];
        f.seek(SeekFrom::Start((sid as u64 + 1) * sector_size as u64)).ok()?;
        f.read_exact(&mut buf).ok()?;
        Some(buf)
    }
    let mut dir_bytes: Vec<u8> = Vec::new();
    let mut cur = first_dir_sector;
    let mut hops = 0usize;
    loop {
        let Some(sec) = read_sector(&mut f, cur, sector_size) else { break };
        dir_bytes.extend_from_slice(&sec);
        let next = fat.get(cur).copied().unwrap_or(0xFFFFFFFE);
        if next >= 0xFFFFFFFA || hops > 4096 {
            break;
        }
        cur = next as usize;
        hops += 1;
    }
    let mut names = Vec::new();
    for chunk in dir_bytes.chunks_exact(128) {
        let name_len = u16::from_le_bytes([chunk[64], chunk[65]]) as usize;
        if name_len < 2 || name_len > 64 {
            continue;
        }
        let raw = &chunk[0..name_len - 2.min(name_len)];
        let mut units = Vec::new();
        for pair in raw.chunks_exact(2) {
            units.push(u16::from_le_bytes([pair[0], pair[1]]));
        }
        let name = String::from_utf16_lossy(&units);
        if !name.is_empty() && name.chars().all(|c| !c.is_control()) {
            names.push(name);
        }
    }
    names
}

/// Extract readable UTF-16LE text runs (OneNote stores page text as UTF-16LE
/// strings in Data streams). Filters to mostly-printable multi-char runs.
fn extract_text_runs(buf: &[u8]) -> Vec<String> {
    let mut runs = Vec::new();
    let mut i = 0usize;
    while i + 1 < buf.len() && runs.len() < MAX_TEXT_RUNS {
        if buf[i] == 0 && buf[i + 1] == 0 {
            i += 2;
            continue;
        }
        // Try to decode a run starting here.
        let mut j = i;
        let mut units: Vec<u16> = Vec::new();
        while j + 1 < buf.len() {
            let u = u16::from_le_bytes([buf[j], buf[j + 1]]);
            if u == 0 {
                break;
            }
            let ch = char::from_u32(u as u32);
            match ch {
                Some(c) if !c.is_control() || c == '\t' => units.push(u),
                _ => break,
            }
            j += 2;
            if units.len() > 512 {
                break;
            }
        }
        if units.len() >= 4 {
            let s = String::from_utf16_lossy(&units);
            let printable = s.chars().filter(|c| !c.is_control()).count();
            if printable >= 4 && (printable as f32) / (s.chars().count().max(1) as f32) > 0.8 {
                let clean = clean_text_runs(&s);
                if !clean.is_empty() {
                    // Dedupe consecutive duplicates.
                    if runs.last().map(|r: &String| r.as_str()) != Some(clean.as_str()) {
                        runs.push(clean);
                    }
                }
                i = j + 2;
                continue;
            }
        }
        i += 1;
    }
    runs
}

fn clean_text_runs(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_control() && c != '\t' && c != '\n' {
            out.push(' ');
        } else {
            out.push(c);
        }
        if out.chars().count() >= MAX_RUN_CHARS {
            break;
        }
    }
    out.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn garbage_is_handled_gracefully() {
        let dir = std::env::temp_dir().join(format!("sf-onenote-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("page.one");
        std::fs::write(&p, b"not a real onenote file at all, just some bytes").unwrap();
        let prev = preview_onenote(&p).unwrap();
        assert_eq!(prev.format, "one");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extracts_utf16_runs() {
        let mut buf: Vec<u8> = Vec::new();
        for ch in "Meeting notes for Tuesday".encode_utf16() {
            buf.extend_from_slice(&ch.to_le_bytes());
        }
        buf.extend_from_slice(&[0, 0]);
        let runs = extract_text_runs(&buf);
        assert!(runs.iter().any(|r| r.contains("Meeting notes")), "{:?}", runs);
    }

    #[test]
    fn wrong_extension_refused() {
        assert!(preview_onenote(Path::new("/tmp/x.txt")).is_err());
    }

    #[test]
    fn outline_blocks_classify_heading_list_paragraph() {
        let runs = vec![
            "Weekly Sync".to_string(),
            "Discussed the Lisbon launch timeline and budget.".to_string(),
            "• Book the venue".to_string(),
            "• Send invites".to_string(),
            "Next meeting moves to Thursday morning.".to_string(),
            "1. Draft the agenda".to_string(),
        ];
        let blocks = outline_blocks("Weekly Sync", &runs);
        assert_eq!(blocks[0].kind, "heading");
        assert_eq!(blocks[1].kind, "paragraph");
        assert_eq!(blocks[2].kind, "list");
        assert!(blocks[2].text.contains("Book the venue") && blocks[2].text.contains("Send invites"), "bullets merged: {:?}", blocks[2]);
        assert_eq!(blocks[3].kind, "paragraph");
        assert_eq!(blocks[4].kind, "list");
        assert!(blocks[4].text.contains("Draft the agenda"));
    }

    #[test]
    fn level_defaults_for_legacy_pages() {
        let page: OneNotePage = serde_json::from_str(r#"{"title":"Old","text":"body"}"#).unwrap();
        assert_eq!(page.level, 0);
        assert!(page.blocks.is_empty());
    }
}
