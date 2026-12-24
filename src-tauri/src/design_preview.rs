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

//! Design-file previews: Krita `.kra`, OpenRaster `.ora`, Sketch `.sketch`
//! and Procreate `.procreate` (IMP-052).
//!
//! All four are zip containers. We read a saved composite image plus canvas
//! size + layer names from each format's own metadata: `maindoc.xml` (Krita),
//! `stack.xml` (ORA), `document.json` pages/artboards (Sketch, modern
//! single-file layout only), `Document.archive` bplist (Procreate, see
//! `bplist.rs`). Bounded: 24 MiB image cap, 1 MiB metadata cap, 200 layers;
//! nothing is written to disk and no member path is extracted.

use crate::book_preview::base64_encode;
use regex::Regex;
use serde::Serialize;
use std::fs;
use std::io::Read;
use std::path::Path;

pub const MAX_IMAGE_BYTES: u64 = 24 * 1024 * 1024;
pub const MAX_XML_BYTES: u64 = 1024 * 1024;
pub const MAX_JSON_BYTES: u64 = 1024 * 1024;
pub const MAX_LAYERS: usize = 200;

#[derive(Debug, Clone, Serialize)]
pub struct DesignInfo {
    /// "Krita" or "OpenRaster".
    pub format: String,
    pub width: u32,
    pub height: u32,
    pub layers: Vec<String>,
    pub mime: String,
    pub b64: String,
    pub image_name: String,
}

fn design_format(path: &Path) -> Result<&'static str, String> {
    let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
    if name.ends_with(".kra") {
        Ok("Krita")
    } else if name.ends_with(".ora") {
        Ok("OpenRaster")
    } else if name.ends_with(".sketch") {
        Ok("Sketch")
    } else if name.ends_with(".procreate") {
        Ok("Procreate")
    } else {
        Err("Only Krita (.kra), OpenRaster (.ora), Sketch (.sketch) and Procreate (.procreate) design files can be previewed.".to_string())
    }
}

/// Case-insensitive member read (bounded) from a zip archive.
fn read_member(z: &mut zip::ZipArchive<fs::File>, name: &str, cap: u64) -> Result<Option<Vec<u8>>, String> {
    for i in 0..z.len() {
        let f = match z.by_index(i) {
            Ok(f) => f,
            Err(_) => continue,
        };
        let candidate = f.name().replace('\\', "/");
        if candidate.eq_ignore_ascii_case(name) {
            let mut buf = Vec::new();
            f.take(cap + 1)
                .read_to_end(&mut buf)
                .map_err(|e| format!("Could not read “{name}” inside the design file: {e}"))?;
            if buf.len() as u64 > cap {
                return Err(format!("“{name}” inside this design file is too large to preview."));
            }
            return Ok(Some(buf));
        }
    }
    Ok(None)
}

fn xml_unescape(s: &str) -> String {
    s.replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

fn tag_attr(tag: &str, keys: &[&str]) -> Option<String> {
    for k in keys {
        let re = Regex::new(&format!(r#"(?i)\b{}\s*=\s*"([^"]*)""#, regex::escape(k))).ok()?;
        if let Some(c) = re.captures(tag) {
            return Some(xml_unescape(&c[1]));
        }
    }
    None
}

fn parse_canvas_and_layers(xml: &str) -> (u32, u32, Vec<String>) {
    let mut width = 0u32;
    let mut height = 0u32;
    if let Ok(re) = Regex::new(r"(?i)<image\b[^>]*>") {
        // Krita wraps <IMAGE width=..> inside a root <image>; take the first tag that has a size.
        for m in re.find_iter(xml) {
            let tag = m.as_str();
            let w = tag_attr(tag, &["width", "w"]).and_then(|v| v.parse::<u32>().ok());
            let h = tag_attr(tag, &["height", "h"]).and_then(|v| v.parse::<u32>().ok());
            if let (Some(wv), Some(hv)) = (w, h) {
                width = wv;
                height = hv;
                break;
            }
        }
    }
    let mut layers = Vec::new();
    if let Ok(re) = Regex::new(r#"(?i)<layer\b[^>]*\bname\s*=\s*"([^"]*)""#) {
        for c in re.captures_iter(xml) {
            if layers.len() >= MAX_LAYERS {
                break;
            }
            let name = xml_unescape(&c[1]).trim().to_string();
            if !name.is_empty() {
                layers.push(name);
            }
        }
    }
    (width, height, layers)
}

/// Largest `.png` member under `prefix` (or anywhere when `None`), by
/// uncompressed size. The winner is read bounded; sizes may lie (zip bombs).
fn largest_png_member(
    z: &mut zip::ZipArchive<fs::File>,
    prefix: Option<&str>,
) -> Result<Option<(String, Vec<u8>)>, String> {
    let mut best: Option<(usize, u64)> = None;
    for i in 0..z.len() {
        let f = match z.by_index(i) {
            Ok(f) => f,
            Err(_) => continue,
        };
        let candidate = f.name().replace('\\', "/");
        let lower = candidate.to_lowercase();
        if !lower.ends_with(".png") {
            continue;
        }
        if let Some(pre) = prefix {
            if !lower.starts_with(&pre.to_lowercase()) {
                continue;
            }
        }
        let size = f.size();
        if best.map(|(_, s)| size > s).unwrap_or(true) {
            best = Some((i, size));
        }
    }
    let Some((idx, _)) = best else {
        return Ok(None);
    };
    let mut f = z.by_index(idx).map_err(|e| format!("Could not read this design file: {e}"))?;
    let name = f.name().replace('\\', "/");
    let mut buf = Vec::new();
    f.by_ref()
        .take(MAX_IMAGE_BYTES + 1)
        .read_to_end(&mut buf)
        .map_err(|e| format!("Could not read “{name}” inside the design file: {e}"))?;
    if buf.len() as u64 > MAX_IMAGE_BYTES {
        return Err(format!("“{name}” inside this design file is too large to preview."));
    }
    Ok(Some((name, buf)))
}

fn json_str(v: &serde_json::Value) -> String {
    v.as_str().unwrap_or("").trim().to_string()
}

fn json_f64(v: &serde_json::Value) -> f64 {
    v.as_f64().unwrap_or(0.0)
}

/// Sketch `document.json`: page/artboard names plus the bounding box of all
/// artboard frames. Tolerant of version drift — unknown shapes are skipped.
fn parse_sketch_doc(json: &[u8]) -> (u32, u32, Vec<String>) {
    let mut width = 0u32;
    let mut height = 0u32;
    let mut layers = Vec::new();
    let Ok(doc) = serde_json::from_slice::<serde_json::Value>(json) else {
        return (width, height, layers);
    };
    let pages = doc.get("pages").and_then(|p| p.as_array());
    let Some(pages) = pages else {
        return (width, height, layers);
    };
    fn walk(value: &serde_json::Value, out: &mut Vec<(String, f64, f64, f64, f64)>, depth: usize) {
        if depth > 32 || out.len() >= MAX_LAYERS {
            return;
        }
        let Some(arr) = value.as_array() else { return };
        for item in arr {
            if out.len() >= MAX_LAYERS {
                return;
            }
            if item.get("_class").and_then(|c| c.as_str()) == Some("artboard") {
                let name = json_str(item.get("name").unwrap_or(&serde_json::Value::Null));
                let frame = item.get("frame").unwrap_or(&serde_json::Value::Null);
                let x = json_f64(frame.get("x").unwrap_or(&serde_json::Value::Null));
                let y = json_f64(frame.get("y").unwrap_or(&serde_json::Value::Null));
                let w = json_f64(frame.get("width").unwrap_or(&serde_json::Value::Null));
                let h = json_f64(frame.get("height").unwrap_or(&serde_json::Value::Null));
                out.push((name, x, y, w, h));
            }
            if let Some(nested) = item.get("layers") {
                walk(nested, out, depth + 1);
            }
        }
    }
    for (pi, page) in pages.iter().enumerate() {
        if layers.len() >= MAX_LAYERS {
            break;
        }
        let mut pname = json_str(page.get("name").unwrap_or(&serde_json::Value::Null));
        if pname.is_empty() {
            pname = format!("Page {}", pi + 1);
        }
        let mut boards = Vec::new();
        if let Some(top) = page.get("layers") {
            walk(top, &mut boards, 0);
        }
        if boards.is_empty() {
            layers.push(pname);
            continue;
        }
        for (name, x, y, w, h) in boards {
            if layers.len() >= MAX_LAYERS {
                break;
            }
            let label = if name.is_empty() { pname.clone() } else { format!("{} › {}", pname, name) };
            layers.push(label);
            width = width.max((x + w).max(0.0) as u32);
            height = height.max((y + h).max(0.0) as u32);
        }
    }
    (width, height, layers)
}

/// Read the saved artwork, size, and layer list of a design file.
pub fn preview_design(path: &Path) -> Result<DesignInfo, String> {
    let format = design_format(path)?;
    let meta = fs::symlink_metadata(path).map_err(|e| format!("Could not read '{}': {}", path.display(), e))?;
    if !meta.is_file() {
        return Err(format!("'{}' is not a file.", path.display()));
    }
    let file = fs::File::open(path).map_err(|e| format!("Could not open '{}': {}", path.display(), e))?;
    let mut z = zip::ZipArchive::new(file).map_err(|e| format!("Could not read this design file: {e}"))?;
    let (width, height, layers, picked): (u32, u32, Vec<String>, Option<(String, Vec<u8>)>) = match format {
        "Krita" | "OpenRaster" => {
            let xml_name = if format == "Krita" { "maindoc.xml" } else { "stack.xml" };
            let xml_bytes = read_member(&mut z, xml_name, MAX_XML_BYTES)?.unwrap_or_default();
            let xml = String::from_utf8_lossy(&xml_bytes);
            let (width, height, layers) = parse_canvas_and_layers(&xml);
            let mut picked: Option<(String, Vec<u8>)> = None;
            for name in ["mergedimage.png", "Thumbnails/thumbnail.png"] {
                if let Some(bytes) = read_member(&mut z, name, MAX_IMAGE_BYTES)? {
                    picked = Some((name.to_string(), bytes));
                    break;
                }
            }
            (width, height, layers, picked)
        }
        "Sketch" => {
            let json_bytes = read_member(&mut z, "document.json", MAX_JSON_BYTES)?.unwrap_or_default();
            let (width, height, layers) = parse_sketch_doc(&json_bytes);
            let mut picked = largest_png_member(&mut z, Some("previews/"))?;
            if picked.is_none() {
                picked = largest_png_member(&mut z, None)?;
            }
            (width, height, layers, picked)
        }
        _ => {
            // Procreate: metadata degrades gracefully (artwork still shows).
            let (mut width, mut height, mut layers) = (0u32, 0u32, Vec::new());
            if let Some(archive) = read_member(&mut z, "Document.archive", MAX_XML_BYTES)? {
                if let Some(doc) = crate::bplist::parse_procreate_doc(&archive) {
                    width = doc.width;
                    height = doc.height;
                    layers = doc.layers;
                }
            }
            let mut picked = read_member(&mut z, "QuickLook/Thumbnail.png", MAX_IMAGE_BYTES)?
                .map(|bytes| ("QuickLook/Thumbnail.png".to_string(), bytes));
            if picked.is_none() {
                picked = largest_png_member(&mut z, None)?;
            }
            (width, height, layers, picked)
        }
    };
    let (image_name, bytes) = picked.ok_or_else(|| {
        "This design file has no saved composite image to show. Press Enter to open it in its app.".to_string()
    })?;
    if bytes.is_empty() {
        return Err("The saved artwork image in this design file is empty.".to_string());
    }
    Ok(DesignInfo {
        format: format.to_string(),
        width,
        height,
        layers,
        mime: "image/png".to_string(),
        b64: base64_encode(&bytes),
        image_name,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_root(tag: &str) -> std::path::PathBuf {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("sf-design-{}-{}-{}", tag, std::process::id(), nanos));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn make_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let f = fs::File::create(path).unwrap();
        let mut zw = zip::ZipWriter::new(f);
        let opts = zip::write::SimpleFileOptions::default();
        for (name, data) in entries {
            zw.start_file(*name, opts).unwrap();
            zw.write_all(data).unwrap();
        }
        zw.finish().unwrap();
    }

    #[test]
    fn previews_krita_document() {
        let root = temp_root("kra");
        let path = root.join("painting.kra");
        let xml = r#"<?xml version="1.0"?><image><IMAGE width="640" height="480" name="painting"><layers><layer name="Background" opacity="255"/><layer name="Sketch &amp; Ink"/></layers></IMAGE></image>"#;
        make_zip(&path, &[("maindoc.xml", xml.as_bytes()), ("mergedimage.png", b"PNGDATA")]);
        let info = preview_design(&path).unwrap();
        assert_eq!(info.format, "Krita");
        assert_eq!(info.width, 640);
        assert_eq!(info.height, 480);
        assert_eq!(info.layers, vec!["Background".to_string(), "Sketch & Ink".to_string()]);
        assert_eq!(info.image_name, "mergedimage.png");
        assert_eq!(info.b64, base64_encode(b"PNGDATA"));
        assert_eq!(info.mime, "image/png");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn previews_openraster_thumbnail_fallback() {
        let root = temp_root("ora");
        let path = root.join("drawing.ora");
        let xml = r#"<image version="0.0.3" w="320" h="200"><stack><layer name="Base" src="data/layer0.png"/><layer name="Highlights" src="data/layer1.png"/></stack></image>"#;
        make_zip(&path, &[("stack.xml", xml.as_bytes()), ("Thumbnails/thumbnail.png", b"THUMB")]);
        let info = preview_design(&path).unwrap();
        assert_eq!(info.format, "OpenRaster");
        assert_eq!(info.width, 320);
        assert_eq!(info.height, 200);
        assert_eq!(info.layers, vec!["Base".to_string(), "Highlights".to_string()]);
        assert_eq!(info.image_name, "Thumbnails/thumbnail.png");
        assert_eq!(info.b64, base64_encode(b"THUMB"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn refuses_missing_artwork_and_other_formats() {
        let root = temp_root("bad");
        let no_image = root.join("empty.ora");
        make_zip(&no_image, &[("stack.xml", b"<image w=\"10\" h=\"10\"><stack/></image>")]);
        let err = preview_design(&no_image).unwrap_err();
        assert!(err.contains("no saved composite image"), "{err}");
        let other = root.join("photo.psd");
        fs::write(&other, b"x").unwrap();
        assert!(preview_design(&other).unwrap_err().contains("Only Krita"), "{}", preview_design(&other).unwrap_err());
        let damaged = root.join("broken.kra");
        fs::write(&damaged, b"not a zip").unwrap();
        assert!(preview_design(&damaged).is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn previews_sketch_pages_and_artboards() {
        let root = temp_root("sketch");
        let path = root.join("ui.sketch");
        let doc = serde_json::json!({
            "pages": [
                {"name": "Home", "layers": [
                    {"_class": "artboard", "name": "Hero", "frame": {"x": 0, "y": 0, "width": 1440, "height": 900}},
                    {"_class": "group", "name": "Bits", "layers": [
                        {"_class": "artboard", "name": "Card", "frame": {"x": 1500, "y": 100, "width": 400, "height": 300}}
                    ]}
                ]},
                {"name": "Empty", "layers": [{"_class": "shape", "name": "blob"}]}
            ]
        });
        let doc_bytes = serde_json::to_vec(&doc).unwrap();
        make_zip(&path, &[
            ("document.json", doc_bytes.as_slice()),
            ("previews/small.png", b"SMALL"),
            ("previews/page-big.png", b"BIGGER-BYTES-HERE"),
        ]);
        let info = preview_design(&path).unwrap();
        assert_eq!(info.format, "Sketch");
        assert_eq!((info.width, info.height), (1900, 900));
        assert_eq!(info.layers, vec!["Home › Hero".to_string(), "Home › Card".to_string(), "Empty".to_string()]);
        assert_eq!(info.image_name, "previews/page-big.png");
        assert_eq!(info.b64, base64_encode(b"BIGGER-BYTES-HERE"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn previews_procreate_thumbnail_and_layers() {
        let root = temp_root("procreate");
        let path = root.join("painting.procreate");
        let archive = crate::bplist::tests::procreate_fixture();
        make_zip(&path, &[
            ("Document.archive", archive.as_slice()),
            ("QuickLook/Thumbnail.png", b"THUMBNAIL"),
        ]);
        let info = preview_design(&path).unwrap();
        assert_eq!(info.format, "Procreate");
        assert_eq!((info.width, info.height), (1024, 768));
        assert_eq!(info.layers, vec!["Sketch".to_string(), "Group".to_string(), "Shade".to_string(), "Ink".to_string()]);
        assert_eq!(info.image_name, "QuickLook/Thumbnail.png");
        assert_eq!(info.b64, base64_encode(b"THUMBNAIL"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn procreate_without_archive_still_shows_artwork() {
        let root = temp_root("procreatebare");
        let path = root.join("bare.procreate");
        make_zip(&path, &[("QuickLook/Thumbnail.png", b"THUMB")]);
        let info = preview_design(&path).unwrap();
        assert_eq!(info.format, "Procreate");
        assert_eq!((info.width, info.height), (0, 0));
        assert!(info.layers.is_empty());
        let _ = fs::remove_dir_all(&root);
    }
}
