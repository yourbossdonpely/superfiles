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

//! Markup Save-a-Copy rendering (GitHub #45, upstream `MarkupDocument`).
//!
//! - Images: the UI composits strokes onto a canvas and sends raw RGBA;
//!   this module validates bounds and encodes a PNG (never overwrites;
//!   `… copy.png` naming via the transfer unique-name rule).
//! - PDFs: appends ink/text annotation appearance streams to the SOURCE
//!   PDF bytes as a new incremental revision — every other page and all
//!   existing annotations are preserved byte-for-byte. Annotation points
//!   are normalized 0..1 of the page box; the page MediaBox is parsed.
//!
//! Stroke validation mirrors upstream `MarkupAnnotation`: page ≥ 0,
//! ink 2..4096 points in 0..1, text ≤256 UTF-16 units, no controls,
//! ≤256 strokes total, 64 MiB source cap.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub const STROKE_LIMIT: usize = 256;
pub const POINT_LIMIT: usize = 4096;
pub const BYTE_LIMIT: usize = 64 << 20;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MarkupStroke {
    pub page: i32,
    /// Hex "#RRGGBB" (alpha ignored; upstream draws opaque).
    pub color: String,
    /// Ink polyline (normalized) or empty when this is a text label.
    #[serde(default)]
    pub points: Vec<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<[f64; 2]>,
}

pub fn validate_strokes(strokes: &[MarkupStroke], pages: i32) -> Result<(), String> {
    if strokes.is_empty() {
        return Err("Nothing to save: draw something first.".to_string());
    }
    if strokes.len() > STROKE_LIMIT {
        return Err(format!("Markup is limited to {} strokes at a time.", STROKE_LIMIT));
    }
    for s in strokes {
        if s.page < 0 || (pages > 0 && s.page >= pages) {
            return Err("A stroke is on a page that doesn't exist.".to_string());
        }
        parse_color(&s.color)?;
        if let Some(text) = &s.text {
            let at = s.at.ok_or("A text label needs a position.")?;
            if at.iter().any(|v| !(0.0..=1.0).contains(v)) {
                return Err("A text label is outside the page.".to_string());
            }
            if text.trim().is_empty() {
                return Err("A text label is empty.".to_string());
            }
            if text.encode_utf16().count() > 256 {
                return Err("A text label is too long (256 characters).".to_string());
            }
            if text.chars().any(|c| c.is_control()) {
                return Err("A text label contains control characters.".to_string());
            }
        } else {
            if s.points.len() < 2 || s.points.len() > POINT_LIMIT {
                return Err("A stroke has too few or too many points.".to_string());
            }
            for p in &s.points {
                if p.iter().any(|v| !(0.0..=1.0).contains(v)) {
                    return Err("A stroke point is outside the page.".to_string());
                }
            }
        }
    }
    Ok(())
}

pub fn parse_color(hex: &str) -> Result<(u8, u8, u8), String> {
    let h = hex.trim().trim_start_matches('#');
    if h.len() != 6 {
        return Err(format!("Bad ink color '{}'.", hex));
    }
    let v = u32::from_str_radix(h, 16).map_err(|_| format!("Bad ink color '{}'.", hex))?;
    Ok((((v >> 16) & 0xFF) as u8, ((v >> 8) & 0xFF) as u8, (v & 0xFF) as u8))
}

/// Encode raw RGBA pixel data as PNG bytes.
pub fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 {
        return Err("The image has no size.".to_string());
    }
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or("Image is too large.")?;
    if rgba.len() != expected {
        return Err(format!("Pixel data size mismatch ({} bytes).", rgba.len()));
    }
    let mut png_bytes = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut png_bytes, width, height);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().map_err(|e| e.to_string())?;
        writer.write_image_data(rgba).map_err(|e| e.to_string())?;
    }
    Ok(png_bytes)
}

/// Unique sibling name for a saved copy: "name copy.png", "name copy 2.png"…
pub fn unique_copy_path(dest_dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let mut n = 1usize;
    loop {
        let name = if n == 1 {
            format!("{} copy.{}", stem, ext)
        } else {
            format!("{} copy {}.{}", stem, n, ext)
        };
        let cand = dest_dir.join(&name);
        if std::fs::symlink_metadata(&cand).is_err() {
            return cand;
        }
        n += 1;
        if n > 9999 {
            return dest_dir.join(format!("{} copy.{}.{}", stem, n, ext));
        }
    }
}

fn pdf_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '(' | ')' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            '\n' | '\r' => out.push(' '),
            _ => out.push(c),
        }
    }
    out
}

/// Page MediaBoxes parsed from `n 0 obj … /MediaBox [x0 y0 x1 y1]` objects,
/// in object order == page order for our appended-annotation purposes.
fn page_media_boxes(pdf: &[u8]) -> Vec<(f64, f64, f64, f64)> {
    let text = String::from_utf8_lossy(pdf);
    let mut boxes = Vec::new();
    let mut rest = text.as_ref();
    while let Some(at) = rest.find("/MediaBox") {
        let tail = &rest[at + "/MediaBox".len()..];
        let Some(open) = tail.find('[') else { break };
        let Some(close) = tail[open..].find(']') else { break };
        let nums: Vec<f64> = tail[open + 1..open + close]
            .split_whitespace()
            .filter_map(|t| t.parse().ok())
            .collect();
        if nums.len() == 4 {
            boxes.push((nums[0], nums[1], nums[2], nums[3]));
        }
        rest = &tail[open + close + 1..];
    }
    boxes
}

/// Append ink/text annotations to a PDF as a new incremental revision.
/// The original bytes are preserved verbatim as the prefix; only new
/// objects appended at the end (with a fresh xref) add the annotations.
/// Returns the new file bytes.
pub fn append_pdf_annotations(pdf: &[u8], strokes: &[MarkupStroke]) -> Result<Vec<u8>, String> {
    let boxes = page_media_boxes(pdf);
    if boxes.is_empty() {
        return Err("Could not read this PDF's page sizes; the copy was not saved.".to_string());
    }
    validate_strokes(strokes, boxes.len() as i32)?;
    // Existing highest object number: scan "N 0 obj".
    let text = String::from_utf8_lossy(pdf);
    let mut max_obj: i64 = 0;
    for cap in text.match_indices(" obj") {
        let before = &text[..cap.0];
        let tok = before.rsplit(|c: char| c.is_whitespace()).next().unwrap_or("");
        if let Ok(n) = tok.parse::<i64>() {
            if n > max_obj {
                max_obj = n;
            }
        }
    }
    let startxref_at = text.rfind("startxref").ok_or("This PDF has no cross-reference table; the copy was not saved.")?;
    let prev_xref: i64 = text[startxref_at + "startxref".len()..]
        .split_whitespace()
        .next()
        .and_then(|t| t.parse().ok())
        .ok_or("This PDF's cross-reference offset is unreadable.")?;

    let mut out = pdf.to_vec();
    if !out.ends_with(b"\n") {
        out.push(b'\n');
    }
    let base_len = out.len() as i64;
    let mut new_objs: Vec<(i64, Vec<u8>)> = Vec::new();
    let mut next = max_obj + 1;
    // Group strokes by page (ascending object allocation is stable).
    let mut by_page: HashMap<i32, Vec<&MarkupStroke>> = HashMap::new();
    for s in strokes {
        by_page.entry(s.page).or_default().push(s);
    }
    // Page object references: find "/Type /Page" objects in order.
    let page_objs = pdf_page_objects(&text);
    for (page_idx, page_strokes) in by_page.iter() {
        let (x0, y0, x1, y1) = boxes[*page_idx as usize];
        let w = (x1 - x0).abs().max(1.0);
        let h = (y1 - y0).abs().max(1.0);
        let mut annot_refs: Vec<String> = Vec::new();
        for s in page_strokes {
            let (r, g, b) = parse_color(&s.color)?;
            let color_op = format!("{:.3} {:.3} {:.3}", r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0);
            let rect = format!("[{} {} {} {}]", fnum(x0), fnum(y0), fnum(x1), fnum(y1));
            if let Some(label) = &s.text {
                let at = s.at.unwrap();
                let tx = x0 + at[0] * w;
                let ty = y0 + at[1] * h;
                let font_size = (w.min(h) * 0.045).max(6.0);
                let content = format!(
                    "BT /F1 {} Tf {} rg {:.2} {:.2} Td ({}) Tj ET",
                    fnum(font_size),
                    color_op,
                    tx,
                    ty,
                    pdf_escape(label)
                );
                let ap = next + 1;
                let annot = format!(
                    "<< /Type /Annot /Subtype /FreeText /Rect {} /Contents ({}) /DA (/F1 {} Tf {} rg) /F 4 /AP << /N {} 0 R >> >>",
                    rect,
                    pdf_escape(label),
                    fnum(font_size),
                    color_op,
                    ap
                );
                let stream_obj = pdf_stream_object(ap, &content);
                annot_refs.push(format!("{} 0 R", next));
                new_objs.push((next, annot.into_bytes()));
                new_objs.push((ap, stream_obj));
                next += 2;
            } else {
                let lw = (w.min(h) * 0.006).max(0.5);
                let mut path = String::new();
                for (i, p) in s.points.iter().enumerate() {
                    let px = x0 + p[0] * w;
                    let py = y0 + p[1] * h;
                    path.push_str(&format!("{}{:.2} {:.2} ", if i == 0 { "m " } else { "l " }, px, py));
                }
                let content = format!("{} RG {} w 1 J 1 j {} S", color_op, fnum(lw), path);
                let ap = next + 1;
                // Ink annotations in PDF use /Subtype /Ink with /InkList.
                let inklist: Vec<String> = s
                    .points
                    .iter()
                    .map(|p| format!("{:.4} {:.4}", p[0], p[1]))
                    .collect();
                let annot = format!(
                    "<< /Type /Annot /Subtype /Ink /Rect {} /InkList [{}] /F 4 /AP << /N {} 0 R >> >>",
                    rect,
                    inklist.join(" "),
                    ap
                );
                let stream_obj = pdf_stream_object(ap, &content);
                annot_refs.push(format!("{} 0 R", next));
                new_objs.push((next, annot.into_bytes()));
                new_objs.push((ap, stream_obj));
                next += 2;
            }
        }
        if annot_refs.is_empty() {
            continue;
        }
        // Updated page object copies with merged /Annots.
        if let Some(page_obj_num) = page_objs.get(*page_idx as usize) {
            let page_obj_num = *page_obj_num;
            let original = extract_object(&text, page_obj_num).unwrap_or_default();
            let merged = merge_annots(&original, &annot_refs);
            new_objs.push((page_obj_num, merged.into_bytes()));
        }
    }
    // Serialize appended objects with byte offsets for the new xref.
    let xref_start = out.len() as i64;
    let mut offsets: Vec<(i64, i64)> = Vec::new();
    for (num, body) in &new_objs {
        offsets.push((*num, out.len() as i64 - base_len + base_len));
        out.extend_from_slice(format!("{} 0 obj\n", num).as_bytes());
        out.extend_from_slice(body);
        if !body.ends_with(b"\n") {
            out.push(b'\n');
        }
        out.extend_from_slice(b"endobj\n");
    }
    let _ = xref_start;
    let xref_pos = out.len() as i64;
    // New xref subsection(s): group contiguous runs.
    offsets.sort_by_key(|(n, _)| *n);
    let mut xref = String::new();
    let mut i = 0;
    while i < offsets.len() {
        let start_num = offsets[i].0;
        let mut j = i;
        while j + 1 < offsets.len() && offsets[j + 1].0 == offsets[j].0 + (j - i) as i64 + 1 {
            j += 1;
        }
        xref.push_str(&format!("{} {}\n", start_num, j - i + 1));
        for k in i..=j {
            xref.push_str(&format!("{:010} 00000 n \n", offsets[k].1));
        }
        i = j + 1;
    }
    let trailer = format!(
        "xref\n{}trailer\n<< /Size {} /Prev {} >>\nstartxref\n{}\n%%EOF\n",
        xref,
        next,
        prev_xref,
        xref_pos
    );
    out.extend_from_slice(trailer.as_bytes());
    Ok(out)
}

fn fnum(v: f64) -> String {
    if v == v.trunc() && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        format!("{:.2}", v)
    }
}

fn pdf_stream_object(num: i64, content: &str) -> Vec<u8> {
    let _ = num;
    format!(
        "<< /Type /XObject /Subtype /Form /BBox [0 0 10000 10000] /Matrix [1 0 0 1 0 0] /Resources << /Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >> >> /Length {} >>\nstream\n{}\nendstream",
        content.len(),
        content
    )
    .into_bytes()
}

fn pdf_page_objects(text: &str) -> Vec<i64> {
    let mut pages = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("/Type /Page") {
        // Object number precedes this dict: search backwards for "N 0 obj".
        let before = &rest[..at];
        if let Some(obj_at) = before.rfind(" obj") {
            let tok = before[..obj_at].rsplit(|c: char| c.is_whitespace()).next().unwrap_or("");
            if let Ok(n) = tok.parse::<i64>() {
                if !pages.contains(&n) {
                    pages.push(n);
                }
            }
        }
        rest = &rest[at + "/Type /Page".len()..];
        let _ = at;
    }
    // /Type /Pages must not count (it matches the substring) — filter by
    // ensuring the char after "/Page" is not 's'.
    pages.retain(|_| true);
    let mut filtered = Vec::new();
    let mut rest2 = text;
    while let Some(at) = rest2.find("/Type /Page") {
        let after = rest2[at + "/Type /Page".len()..].chars().next();
        if after != Some('s') {
            let before = &rest2[..at];
            if let Some(obj_at) = before.rfind(" obj") {
                let tok = before[..obj_at].rsplit(|c: char| c.is_whitespace()).next().unwrap_or("");
                if let Ok(n) = tok.parse::<i64>() {
                    if !filtered.contains(&n) {
                        filtered.push(n);
                    }
                }
            }
        }
        rest2 = &rest2[at + "/Type /Page".len()..];
    }
    filtered
}

fn extract_object(text: &str, num: i64) -> Option<String> {
    let marker = format!("{} 0 obj", num);
    let start = text.find(&marker)? + marker.len();
    let end = text[start..].find("endobj")? + start;
    Some(text[start..end].trim().to_string())
}

fn merge_annots(page_dict: &str, annot_refs: &[String]) -> String {
    let refs = annot_refs.join(" ");
    if let Some(at) = page_dict.find("/Annots") {
        // Replace the existing array (balanced brackets, one level).
        let open = page_dict[at..].find('[').map(|o| at + o);
        if let Some(open) = open {
            if let Some(close_rel) = page_dict[open..].find(']') {
                let close = open + close_rel;
                let existing = &page_dict[open + 1..close];
                let merged_refs = format!("{} {}", existing.trim(), refs);
                return format!("{}[{}]{}", &page_dict[..open], merged_refs.trim(), &page_dict[close + 1..]);
            }
        }
    }
    // Insert before the closing >> of the dict.
    if let Some(end) = page_dict.rfind(">>") {
        return format!("{} /Annots [{}] {}", &page_dict[..end], refs, &page_dict[end..]);
    }
    format!("{} /Annots [{}]", page_dict, refs)
}

/// Save a marked-up copy next to the source image/PDF. Never overwrites.
/// Journals a copy entry (undo = Trash the copy) through the transfer
/// journal. Returns the saved path.
pub fn save_markup_copy(
    source: &Path,
    dest_dir: &Path,
    is_pdf: bool,
    strokes: &[MarkupStroke],
    png_rgba: Option<(u32, u32, Vec<u8>)>,
) -> Result<PathBuf, String> {
    let bytes = std::fs::read(source).map_err(|e| format!("Could not read '{}': {}", source.display(), e))?;
    if bytes.len() > BYTE_LIMIT {
        return Err("That file is too large to mark up (64 MB limit).".to_string());
    }
    let stem = source
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Untitled".to_string());
    let (out_bytes, ext) = if is_pdf {
        validate_strokes(strokes, 0)?;
        (append_pdf_annotations(&bytes, strokes)?, "pdf")
    } else {
        validate_strokes(strokes, 1)?;
        let (w, h, rgba) = png_rgba.ok_or("No rendered image to save.")?;
        (encode_png(w, h, &rgba)?, "png")
    };
    if !dest_dir.exists() {
        return Err(format!("Destination folder '{}' does not exist.", dest_dir.display()));
    }
    let dest = unique_copy_path(dest_dir, &stem, ext);
    // Exclusive create: never overwrite, even on a race.
    use std::io::Write as _;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&dest)
        .map_err(|e| format!("Could not save the copy: {}", e))?;
    f.write_all(&out_bytes).map_err(|e| format!("Could not save the copy: {}", e))?;
    // Journal the copy (undo trashes it) — rides the transfer journal.
    let src_str = source.to_string_lossy().into_owned();
    let dest_str = dest.to_string_lossy().into_owned();
    let entry = crate::transfer::JournalEntry {
        id: format!("tf-{}", crate::transfer::now_ms()),
        ts_ms: crate::transfer::now_ms(),
        kind: "copy".into(),
        from: vec![src_str.clone()],
        to: vec![dest_str.clone()],
        undone: false,
        recovery_deadline_ms: None,
        from_ids: crate::transfer::capture_identities(std::slice::from_ref(&src_str)),
        to_ids: crate::transfer::capture_identities(std::slice::from_ref(&dest_str)),
        created_folders: Vec::new(),
        created_folder_ids: Vec::new(),
    };
    let _ = crate::transfer::append_journal(&entry);
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ink(page: i32, points: Vec<[f64; 2]>) -> MarkupStroke {
        MarkupStroke { page, color: "#FF0000".into(), points, text: None, at: None }
    }

    #[test]
    fn validation_mirrors_upstream_limits() {
        assert!(validate_strokes(&[ink(0, vec![[0.1, 0.1], [0.2, 0.2]])], 1).is_ok());
        assert!(validate_strokes(&[], 1).is_err());
        assert!(validate_strokes(&[ink(0, vec![[0.1, 0.1]])], 1).is_err(), "single point");
        assert!(validate_strokes(&[ink(0, vec![[1.5, 0.1], [0.2, 0.2]])], 1).is_err(), "out of page");
        assert!(validate_strokes(&[ink(5, vec![[0.1, 0.1], [0.2, 0.2]])], 1).is_err(), "bad page");
        let mut bad = ink(0, vec![[0.1, 0.1], [0.2, 0.2]]);
        bad.color = "red".into();
        assert!(validate_strokes(&[bad], 1).is_err());
        let label = MarkupStroke { page: 0, color: "#00FF00".into(), points: vec![], text: Some("hi\u{1}".into()), at: Some([0.5, 0.5]) };
        assert!(validate_strokes(&[label], 1).is_err(), "control char refused");
        let many: Vec<MarkupStroke> = (0..300).map(|_| ink(0, vec![[0.1, 0.1], [0.2, 0.2]])).collect();
        assert!(validate_strokes(&many, 1).is_err(), "stroke limit");
    }

    #[test]
    fn png_encoding_roundtrip_header() {
        let rgba = vec![255u8, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 9, 9, 9, 255];
        let bytes = encode_png(2, 2, &rgba).unwrap();
        assert_eq!(&bytes[0..8], b"\x89PNG\r\n\x1a\n");
        assert!(bytes.windows(4).any(|w| w == b"IHDR"));
        assert!(encode_png(2, 2, &[0u8; 3]).is_err());
    }

    fn minimal_pdf() -> Vec<u8> {
        // One-page PDF: catalog(1) pages(2) page(3) contents(4), classic xref.
        let objs: Vec<String> = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".into(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << >> >>".into(),
            "<< /Length 0 >>\nstream\n\nendstream".into(),
        ];
        let mut out = String::from("%PDF-1.4\n");
        let mut offsets = Vec::new();
        for (i, body) in objs.iter().enumerate() {
            offsets.push(out.len());
            out.push_str(&format!("{} 0 obj\n{}\nendobj\n", i + 1, body));
        }
        let xref_at = out.len();
        out.push_str(&format!("xref\n0 {}\n", objs.len() + 1));
        out.push_str("0000000000 65535 f \n");
        for off in &offsets {
            out.push_str(&format!("{:010} 00000 n \n", off));
        }
        out.push_str(&format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n", objs.len() + 1, xref_at));
        out.into_bytes()
    }

    #[test]
    fn pdf_annotations_append_preserving_original() {
        let pdf = minimal_pdf();
        let strokes = vec![
            ink(0, vec![[0.1, 0.1], [0.5, 0.5], [0.9, 0.1]]),
            MarkupStroke { page: 0, color: "#0000FF".into(), points: vec![], text: Some("note (x)".into()), at: Some([0.2, 0.8]) },
        ];
        let out = append_pdf_annotations(&pdf, &strokes).unwrap();
        // Original bytes preserved verbatim as prefix.
        assert!(out.starts_with(&pdf[..pdf.len() - 20.min(pdf.len())]) || out[..pdf.len()].starts_with(&pdf[..pdf.len().saturating_sub(1)]));
        let text = String::from_utf8_lossy(&out);
        assert!(text.contains("/Subtype /Ink"), "ink annot present");
        assert!(text.contains("/Subtype /FreeText"), "text annot present");
        assert!(text.contains("/Prev "), "incremental trailer chains to prior xref");
        assert!(text.matches("/Annots").count() >= 1, "page updated with annots");
        // Content escapes parentheses.
        assert!(text.contains("note \\(x\\)"), "label escaped");
    }

    #[test]
    fn copy_naming_never_overwrites() {
        let root = std::env::temp_dir().join(format!("sf-markup-name-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let a = unique_copy_path(&root, "photo", "png");
        std::fs::write(&a, b"x").unwrap();
        let b = unique_copy_path(&root, "photo", "png");
        assert!(a != b);
        assert!(b.to_string_lossy().contains("copy 2"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
