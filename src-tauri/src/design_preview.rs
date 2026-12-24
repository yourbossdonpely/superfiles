//! Design-file previews: Krita `.kra` and OpenRaster `.ora` (IMP-052).
//!
//! Both are zip containers. We read the saved composite image
//! (`mergedimage.png`, falling back to `Thumbnails/thumbnail.png`) and the
//! canvas size + layer names from `maindoc.xml` (Krita) or `stack.xml` (ORA).
//! Bounded: 24 MiB image cap, 1 MiB XML cap, 200 layers; nothing is written
//! to disk and no member path is extracted.

use crate::book_preview::base64_encode;
use regex::Regex;
use serde::Serialize;
use std::fs;
use std::io::Read;
use std::path::Path;

pub const MAX_IMAGE_BYTES: u64 = 24 * 1024 * 1024;
pub const MAX_XML_BYTES: u64 = 1024 * 1024;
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
    } else {
        Err("Only Krita (.kra) and OpenRaster (.ora) design files can be previewed.".to_string())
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

/// Read the saved artwork, size, and layer list of a `.kra` or `.ora` file.
pub fn preview_design(path: &Path) -> Result<DesignInfo, String> {
    let format = design_format(path)?;
    let meta = fs::symlink_metadata(path).map_err(|e| format!("Could not read '{}': {}", path.display(), e))?;
    if !meta.is_file() {
        return Err(format!("'{}' is not a file.", path.display()));
    }
    let file = fs::File::open(path).map_err(|e| format!("Could not open '{}': {}", path.display(), e))?;
    let mut z = zip::ZipArchive::new(file).map_err(|e| format!("Could not read this design file: {e}"))?;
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
        let other = root.join("photo.sketch");
        fs::write(&other, b"x").unwrap();
        assert!(preview_design(&other).unwrap_err().contains("Only Krita"));
        let damaged = root.join("broken.kra");
        fs::write(&damaged, b"not a zip").unwrap();
        assert!(preview_design(&damaged).is_err());
        let _ = fs::remove_dir_all(&root);
    }
}
