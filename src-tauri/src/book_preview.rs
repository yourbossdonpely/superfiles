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

//! Book previews for Super Files by Don PELY (IMP-052 slice).
//!
//! EPUB (chapters + cover through container/OPF/spine) and comics (CBZ/CBT
//! page images), following upstream BookArchive rules: 8MB image cap, cover
//! metadata first, spine reading order. Chapter HTML is passed through raw;
//! the UI sanitizes it before display. Images ship as base64 data URIs.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::path::Path;

pub const ZIP_ENTRY_LIMIT: usize = 50_000;
pub const IMAGE_BYTE_LIMIT: u64 = 8 * 1024 * 1024;
pub const CHAPTER_BYTE_LIMIT: usize = 512 * 1024;
pub const CHAPTER_TOTAL_LIMIT: usize = 2 * 1024 * 1024;
pub const CHAPTER_LIMIT: usize = 100;
pub const XML_PART_LIMIT: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EpubChapter {
    pub label: String,
    pub html: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EpubCover {
    pub mime: String,
    pub b64: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EpubPreview {
    pub title: String,
    pub creator: String,
    pub language: String,
    pub chapters: Vec<EpubChapter>,
    pub cover: Option<EpubCover>,
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComicInfo {
    pub pages: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComicPage {
    pub name: String,
    pub index: usize,
    pub total: usize,
    pub mime: String,
    pub b64: String,
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let mut n: u32 = 0;
        for (i, &b) in chunk.iter().enumerate() {
            n |= (b as u32) << (16 - 8 * i);
        }
        out.push(B64[(n >> 18) as usize & 63] as char);
        out.push(B64[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { B64[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { B64[n as usize & 63] as char } else { '=' });
    }
    out
}

fn image_mime(name: &str) -> Option<&'static str> {
    let lower = name.to_lowercase();
    if lower.ends_with(".png") {
        Some("image/png")
    } else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        Some("image/jpeg")
    } else if lower.ends_with(".gif") {
        Some("image/gif")
    } else if lower.ends_with(".webp") {
        Some("image/webp")
    } else if lower.ends_with(".bmp") {
        Some("image/bmp")
    } else if lower.ends_with(".avif") {
        Some("image/avif")
    } else if lower.ends_with(".svg") {
        Some("image/svg+xml")
    } else {
        None
    }
}

/// Natural order (page2 < page10), byte-safe.
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let split = |s: &str| -> Vec<String> {
        let mut parts = Vec::new();
        let mut cur = String::new();
        let mut cur_digit: Option<bool> = None;
        for ch in s.chars() {
            let d = ch.is_ascii_digit();
            if cur_digit == Some(d) || cur.is_empty() {
                cur.push(ch);
            } else {
                parts.push(std::mem::take(&mut cur));
                cur.push(ch);
            }
            cur_digit = Some(d);
        }
        if !cur.is_empty() {
            parts.push(cur);
        }
        parts
    };
    let (pa, pb) = (split(a), split(b));
    for (x, y) in pa.iter().zip(pb.iter()) {
        let (xd, yd) = (x.bytes().all(|c| c.is_ascii_digit()), y.bytes().all(|c| c.is_ascii_digit()));
        let ord = match (xd, yd) {
            (true, true) => {
                let (xs, ys) = (x.trim_start_matches('0'), y.trim_start_matches('0'));
                xs.len().cmp(&ys.len()).then_with(|| xs.cmp(ys))
            }
            _ => x.to_lowercase().cmp(&y.to_lowercase()),
        };
        if ord != std::cmp::Ordering::Equal {
            return ord;
        }
    }
    pa.len().cmp(&pb.len())
}

// ---------------- zip helpers (guarded like grid workbooks) ----------------

use crate::archive::validate_member_path;

fn zip_names_validated(path: &Path, what: &str) -> Result<Vec<String>, String> {
    let file = fs::File::open(path).map_err(|e| format!("Could not read '{}': {}", path.display(), e))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|_| format!("This {} is damaged.", what))?;
    if zip.len() > ZIP_ENTRY_LIMIT {
        return Err(format!("This {} is too large to preview.", what));
    }
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::with_capacity(zip.len());
    for i in 0..zip.len() {
        let raw = zip.by_index(i).map_err(|_| format!("This {} is damaged.", what))?.name().to_string();
        let clean = validate_member_path(&raw).map_err(|_| format!("This {} is damaged.", what))?;
        if !seen.insert(clean.clone()) {
            return Err(format!("This {} is damaged.", what));
        }
        out.push(clean);
    }
    Ok(out)
}

fn zip_member_capped(path: &Path, want: &str, cap: u64, what: &str) -> Result<Vec<u8>, String> {
    let file = fs::File::open(path).map_err(|e| format!("Could not read '{}': {}", path.display(), e))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|_| format!("This {} is damaged.", what))?;
    for i in 0..zip.len().min(ZIP_ENTRY_LIMIT + 1) {
        let f = zip.by_index(i).map_err(|_| format!("This {} is damaged.", what))?;
        if validate_member_path(f.name()).as_deref() == Ok(want) {
            let mut buf = Vec::new();
            f.take(cap + 1).read_to_end(&mut buf).map_err(|_| format!("This {} is damaged.", what))?;
            if buf.len() as u64 > cap {
                return Err(format!("'{}' inside this {} is too large to preview.", want, what));
            }
            return Ok(buf);
        }
    }
    Err(format!("'{}' is missing from this {}.", want, what))
}

// ---------------- EPUB ----------------

use quick_xml::{Reader, events::Event};

fn xml_reader(xml: &[u8]) -> Result<Reader<&[u8]>, String> {
    if std::str::from_utf8(xml).is_err() {
        return Err("This book uses an encoding this preview can’t read.".to_string());
    }
    Ok(Reader::from_reader(xml))
}

fn attr_value(e: &quick_xml::events::BytesStart, key: &str) -> Option<String> {
    for attr in e.attributes() {
        let attr = attr.ok()?;
        if attr.key.as_ref() == key {
            return attr.normalized_value(quick_xml::XmlVersion::Explicit1_0).ok().map(|s| s.into_owned());
        }
    }
    None
}

fn opf_path(container: &[u8]) -> Result<String, String> {
    let mut reader = xml_reader(container)?;
    loop {
        match reader.read_event().map_err(|_| "This book is damaged.".to_string())? {
            Event::Empty(e) | Event::Start(e) => {
                if e.name().as_ref() == "rootfile" {
                    if let Some(p) = attr_value(&e, "full-path") {
                        if !p.is_empty() && p.len() <= 4096 {
                            return Ok(p);
                        }
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Err("This book is damaged.".to_string())
}

struct OpfManifestItem {
    href: String,
    media: String,
    properties: String,
}

struct OpfData {
    title: String,
    creator: String,
    language: String,
    items: std::collections::HashMap<String, OpfManifestItem>,
    spine: Vec<String>,
    cover_id: Option<String>,
    guide_cover: Option<String>,
}

fn parse_opf(xml: &[u8]) -> Result<OpfData, String> {
    let mut data = OpfData {
        title: String::new(),
        creator: String::new(),
        language: String::new(),
        items: std::collections::HashMap::new(),
        spine: Vec::new(),
        cover_id: None,
        guide_cover: None,
    };
    let mut reader = xml_reader(xml)?;
    let mut text_elem: Option<String> = None;
    let mut text_buf = String::new();
    loop {
        match reader.read_event().map_err(|_| "This book is damaged.".to_string())? {
            Event::Start(e) => match e.name().as_ref() {
                "item" => {
                    if let (Some(id), Some(href)) = (attr_value(&e, "id"), attr_value(&e, "href")) {
                        if data.items.len() > 5000 {
                            return Err("This book is too large to preview.".to_string());
                        }
                        data.items.insert(id, OpfManifestItem {
                            href,
                            media: attr_value(&e, "media-type").unwrap_or_default(),
                            properties: attr_value(&e, "properties").unwrap_or_default(),
                        });
                    }
                }
                "itemref" => {
                    if let Some(id) = attr_value(&e, "idref") {
                        if data.spine.len() < CHAPTER_LIMIT + 50 {
                            data.spine.push(id);
                        }
                    }
                }
                "meta" => {
                    if attr_value(&e, "name").as_deref() == Some("cover") {
                        data.cover_id = attr_value(&e, "content").filter(|s| !s.is_empty());
                    }
                }
                "reference" => {
                    if attr_value(&e, "type").as_deref() == Some("cover") {
                        data.guide_cover = attr_value(&e, "href").filter(|s| !s.is_empty());
                    }
                }
                "dc:title" | "dc:creator" | "dc:language" => {
                    text_elem = Some(e.name().as_ref().to_string());
                    text_buf.clear();
                }
                _ => {}
            },
            Event::Empty(e) => match e.name().as_ref() {
                "item" => {
                    if let (Some(id), Some(href)) = (attr_value(&e, "id"), attr_value(&e, "href")) {
                        if data.items.len() > 5000 {
                            return Err("This book is too large to preview.".to_string());
                        }
                        data.items.insert(id, OpfManifestItem {
                            href,
                            media: attr_value(&e, "media-type").unwrap_or_default(),
                            properties: attr_value(&e, "properties").unwrap_or_default(),
                        });
                    }
                }
                "itemref" => {
                    if let Some(id) = attr_value(&e, "idref") {
                        if data.spine.len() < CHAPTER_LIMIT + 50 {
                            data.spine.push(id);
                        }
                    }
                }
                "meta" => {
                    if attr_value(&e, "name").as_deref() == Some("cover") {
                        data.cover_id = attr_value(&e, "content").filter(|s| !s.is_empty());
                    }
                }
                "reference" => {
                    if attr_value(&e, "type").as_deref() == Some("cover") {
                        data.guide_cover = attr_value(&e, "href").filter(|s| !s.is_empty());
                    }
                }
                _ => {}
            },
            Event::Text(e) => {
                if text_elem.is_some() {
                    text_buf.push_str(&e.xml_content(quick_xml::XmlVersion::Explicit1_0));
                }
            }
            Event::End(e) => match e.name().as_ref() {
                "dc:title" => {
                    if data.title.is_empty() {
                        data.title = text_buf.trim().chars().take(300).collect();
                    }
                    text_elem = None;
                }
                "dc:creator" => {
                    if data.creator.is_empty() {
                        data.creator = text_buf.trim().chars().take(300).collect();
                    }
                    text_elem = None;
                }
                "dc:language" => {
                    if data.language.is_empty() {
                        data.language = text_buf.trim().chars().take(60).collect();
                    }
                    text_elem = None;
                }
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(data)
}

fn doc_title(xhtml: &[u8]) -> Option<String> {
    let mut reader = xml_reader(xhtml).ok()?;
    let mut in_title = false;
    let mut out = String::new();
    loop {
        match reader.read_event().ok()? {
            Event::Start(e) if e.name().as_ref() == "title" => in_title = true,
            Event::Text(e) => {
                if in_title {
                    out.push_str(&e.xml_content(quick_xml::XmlVersion::Explicit1_0));
                }
            }
            Event::End(e) if e.name().as_ref() == "title" => {
                let t = out.trim();
                return if t.is_empty() { None } else { Some(t.chars().take(200).collect()) };
            }
            Event::Eof => break,
            _ => {}
        }
    }
    None
}

/// Join an OPF-relative href onto its folder, refusing escapes.
fn join_href(folder: &str, href: &str) -> Option<String> {
    let href = href.split(['#', '?']).next().unwrap_or("");
    if href.is_empty() || href.contains("://") || href.starts_with('/') || href.starts_with("data:") {
        return None;
    }
    let mut parts: Vec<&str> = folder.split('/').filter(|p| !p.is_empty()).collect();
    let norm = href.replace('\\', "/");
    for comp in norm.split('/') {
        if comp.is_empty() || comp == "." {
            continue;
        } else if comp == ".." {
            // Popping past the archive root refuses the href.
            if parts.pop().is_none() {
                return None;
            }
        } else {
            parts.push(comp);
        }
    }
    let joined = parts.join("/");
    validate_member_path(&joined).ok()
}

pub fn preview_epub(path: &Path) -> Result<EpubPreview, String> {
    let names = zip_names_validated(path, "book")?;
    let has = |want: &str| names.iter().any(|n| n == want);
    let container = zip_member_capped(path, "META-INF/container.xml", XML_PART_LIMIT, "book")?;
    let opf_raw = opf_path(&container)?;
    let opf = validate_member_path(&opf_raw).map_err(|_| "This book is damaged.".to_string())?;
    if !has(&opf) {
        return Err("This book is damaged.".to_string());
    }
    let folder = opf.rfind('/').map(|i| opf[..i].to_string()).unwrap_or_default();
    let opf_bytes = zip_member_capped(path, &opf, XML_PART_LIMIT, "book")?;
    let data = parse_opf(&opf_bytes)?;
    if data.spine.is_empty() {
        return Err("This book has no readable chapters.".to_string());
    }
    // Cover: properties flag, then meta id, then guide page.
    let mut cover_href: Option<String> = data
        .items
        .values()
        .find(|it| it.properties.split_whitespace().any(|p| p == "cover-image"))
        .map(|it| it.href.clone());
    if cover_href.is_none() {
        if let Some(id) = data.cover_id.as_ref().and_then(|id| data.items.get(id)) {
            cover_href = Some(id.href.clone());
        }
    }
    let cover = cover_href
        .as_deref()
        .and_then(|h| join_href(&folder, h))
        .filter(|p| has(p) && image_mime(p).is_some())
        .and_then(|p| {
            zip_member_capped(path, &p, IMAGE_BYTE_LIMIT, "book")
                .ok()
                .map(|bytes| EpubCover { mime: image_mime(&p).unwrap_or("image/jpeg").into(), b64: base64_encode(&bytes) })
        });
    // Chapters in spine order (cover page itself skipped).
    let cover_path = cover_href.as_deref().and_then(|h| join_href(&folder, h));
    let mut chapters = Vec::new();
    let mut used = 0usize;
    let mut truncated = false;
    for id in &data.spine {
        if chapters.len() >= CHAPTER_LIMIT {
            truncated = true;
            break;
        }
        let Some(item) = data.items.get(id) else { continue };
        if !(item.media.contains("xhtml") || item.media.contains("html")) {
            continue;
        }
        let Some(part) = join_href(&folder, &item.href) else { continue };
        if Some(part.as_str()) == cover_path.as_deref() || !has(&part) {
            continue;
        }
        let bytes = match zip_member_capped(path, &part, CHAPTER_BYTE_LIMIT as u64, "book") {
            Ok(b) => b,
            Err(_) => {
                truncated = true;
                continue;
            }
        };
        if used + bytes.len() > CHAPTER_TOTAL_LIMIT {
            truncated = true;
            break;
        }
        used += bytes.len();
        let html = String::from_utf8_lossy(&bytes).into_owned();
        let label = doc_title(&bytes).unwrap_or_else(|| format!("Chapter {}", chapters.len() + 1));
        chapters.push(EpubChapter { label, html });
    }
    if chapters.is_empty() {
        return Err("This book has no readable chapters.".to_string());
    }
    let fallback_title = path.file_stem().and_then(|s| s.to_str()).unwrap_or("EPUB").to_string();
    Ok(EpubPreview {
        title: if data.title.is_empty() { fallback_title } else { data.title },
        creator: data.creator,
        language: data.language,
        chapters,
        cover,
        truncated,
    })
}

// ---------------- Comics (CBZ zip / CBT tar) ----------------

fn tar_image_members(path: &Path) -> Result<Vec<String>, String> {
    let file = fs::File::open(path).map_err(|e| format!("Could not read '{}': {}", path.display(), e))?;
    let mut ar = tar::Archive::new(file);
    let mut out = Vec::new();
    let mut seen = 0usize;
    for entry in ar.entries().map_err(|_| "This comic is damaged.".to_string())? {
        let e = entry.map_err(|_| "This comic is damaged.".to_string())?;
        seen += 1;
        if seen > ZIP_ENTRY_LIMIT {
            return Err("This comic is too large to preview.".to_string());
        }
        if !e.header().entry_type().is_file() {
            continue;
        }
        let raw = e.path().map_err(|_| "This comic is damaged.".to_string())?.to_string_lossy().into_owned();
        let Ok(clean) = validate_member_path(&raw) else { continue };
        if image_mime(&clean).is_some() {
            out.push(clean);
        }
    }
    out.sort_by(|a, b| natural_cmp(a, b));
    Ok(out)
}

fn comic_format(path: &Path) -> Result<&'static str, String> {
    let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
    if name.ends_with(".cbz") {
        Ok("zip")
    } else if name.ends_with(".cbt") {
        Ok("tar")
    } else {
        Err("Only CBZ and CBT comics can be previewed (CBR needs its own decoder).".to_string())
    }
}

fn comic_pages_sorted(path: &Path) -> Result<Vec<String>, String> {
    let mut pages = match comic_format(path)? {
        "zip" => zip_names_validated(path, "comic")?
            .into_iter()
            .filter(|n| image_mime(n).is_some())
            .collect::<Vec<_>>(),
        _ => tar_image_members(path)?,
    };
    pages.sort_by(|a, b| natural_cmp(a, b));
    if pages.is_empty() {
        return Err("This comic has no readable pages.".to_string());
    }
    Ok(pages)
}

pub fn preview_comic_info(path: &Path) -> Result<ComicInfo, String> {
    let pages = comic_pages_sorted(path)?;
    Ok(ComicInfo { pages })
}

pub fn preview_comic_page(path: &Path, index: usize) -> Result<ComicPage, String> {
    let pages = comic_pages_sorted(path)?;
    let name = pages.get(index).ok_or_else(|| "Unknown comic page.".to_string())?.clone();
    let bytes = match comic_format(path)? {
        "zip" => zip_member_capped(path, &name, IMAGE_BYTE_LIMIT, "comic")?,
        _ => {
            let file = fs::File::open(path).map_err(|e| format!("Could not read '{}': {}", path.display(), e))?;
            let mut ar = tar::Archive::new(file);
            let mut found = None;
            for entry in ar.entries().map_err(|_| "This comic is damaged.".to_string())? {
                let e = entry.map_err(|_| "This comic is damaged.".to_string())?;
                let raw = e.path().map_err(|_| "This comic is damaged.".to_string())?.to_string_lossy().into_owned();
                if validate_member_path(&raw).as_deref() == Ok(name.as_str()) {
                    let mut buf = Vec::new();
                    e.take(IMAGE_BYTE_LIMIT + 1).read_to_end(&mut buf).map_err(|_| "This comic is damaged.".to_string())?;
                    if buf.len() as u64 > IMAGE_BYTE_LIMIT {
                        return Err("This comic page is too large to preview.".to_string());
                    }
                    found = Some(buf);
                    break;
                }
            }
            found.ok_or_else(|| "This comic is damaged.".to_string())?
        }
    };
    Ok(ComicPage {
        mime: image_mime(&name).unwrap_or("image/jpeg").into(),
        b64: base64_encode(&bytes),
        name,
        index,
        total: pages.len(),
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManufacturingParts {
    /// Model-part path → base64 XML, for the renderer's DOMParser stage.
    pub parts: std::collections::HashMap<String, String>,
    /// Package relationships (`_rels/.rels`), base64 XML.
    pub relationships: String,
}

pub const MODEL_PART_LIMIT: usize = 32;
pub const MODEL_XML_LIMIT: u64 = 16 * 1024 * 1024;

/// Unpack a 3MF archive for the JS renderer: validated member names, the
/// relationships part plus every `.model` part (capped). Parsing, transform
/// composition and unit handling stay in JS, mirroring upstream.
pub fn preview_3mf_parts(path: &Path) -> Result<ManufacturingParts, String> {
    let names = zip_names_validated(path, "3D model")?;
    if !names.iter().any(|n| n == "_rels/.rels") {
        return Err("This 3D model is damaged.".to_string());
    }
    let models: Vec<&String> = names.iter().filter(|n| n.to_lowercase().ends_with(".model")).collect();
    if models.is_empty() {
        return Err("This 3D model has no readable geometry.".to_string());
    }
    if models.len() > MODEL_PART_LIMIT {
        return Err("This 3D model is too large to preview.".to_string());
    }
    let mut parts = std::collections::HashMap::new();
    for name in models {
        let bytes = zip_member_capped(path, name, MODEL_XML_LIMIT, "3D model")?;
        parts.insert(name.clone(), base64_encode(&bytes));
    }
    let relationships = zip_member_capped(path, "_rels/.rels", MODEL_XML_LIMIT, "3D model")?;
    Ok(ManufacturingParts { parts, relationships: base64_encode(&relationships) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_root(tag: &str) -> PathBuf {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("superfiles-book-{}-{}-{}", tag, std::process::id(), n));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn write_zip(path: &Path, members: &[(&str, &[u8])]) {
        let f = fs::File::create(path).unwrap();
        let mut z = zip::ZipWriter::new(f);
        let opts = zip::write::SimpleFileOptions::default();
        for (name, content) in members {
            z.start_file(*name, opts).unwrap();
            z.write_all(content).unwrap();
        }
        z.finish().unwrap();
    }

    #[test]
    fn base64_vectors() {
        for (raw, want) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg=="), ("fooba", "Zm9vYmE="), ("foobar", "Zm9vYmFy")] {
            assert_eq!(base64_encode(raw.as_bytes()), want);
        }
    }

    #[test]
    fn natural_ordering() {
        let mut names = vec!["p10.png", "p2.png", "p1.png", "cover.png", "a/p2.png"];
        names.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(names, vec!["a/p2.png", "cover.png", "p1.png", "p2.png", "p10.png"]);
        assert_eq!(natural_cmp("a", "A"), std::cmp::Ordering::Equal);
    }

    const CONTAINER: &str = r#"<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#;
    const OPF: &str = r#"<?xml version="1.0"?><package xmlns="http://x" version="3.0"><metadata xmlns:dc="http://d"><dc:title>Test Book</dc:title><dc:creator>Auth Or</dc:creator><dc:language>en</dc:language></metadata><manifest><item id="ch1" href="ch1.xhtml" media-type="application/xhtml+xml"/><item id="ch2" href="ch2.xhtml" media-type="application/xhtml+xml"/><item id="cover" href="cover.jpg" media-type="image/jpeg" properties="cover-image"/><item id="css" href="style.css" media-type="text/css"/></manifest><spine><itemref idref="ch1"/><itemref idref="ch2"/></spine></package>"#;
    const CH1: &str = r#"<?xml version="1.0"?><html xmlns="http://www.w3.org/1999/xhtml"><head><title>First</title></head><body><p>Hi</p></body></html>"#;
    const CH2: &str = r#"<?xml version="1.0"?><html xmlns="http://www.w3.org/1999/xhtml"><head></head><body><p>Tail</p></body></html>"#;

    fn write_epub(path: &Path) {
        write_zip(path, &[
            ("META-INF/container.xml", CONTAINER.as_bytes()),
            ("OEBPS/content.opf", OPF.as_bytes()),
            ("OEBPS/ch1.xhtml", CH1.as_bytes()),
            ("OEBPS/ch2.xhtml", CH2.as_bytes()),
            ("OEBPS/cover.jpg", b"FAKEJPGDATA"),
            ("OEBPS/style.css", b"p{color:red}"),
        ]);
    }

    #[test]
    fn epub_chapters_cover_and_meta() {
        let root = temp_root("epub");
        let p = root.join("b.epub");
        write_epub(&p);
        let book = preview_epub(&p).unwrap();
        assert_eq!(book.title, "Test Book");
        assert_eq!(book.creator, "Auth Or");
        assert_eq!(book.language, "en");
        assert_eq!(book.chapters.len(), 2);
        assert_eq!(book.chapters[0].label, "First");
        assert!(book.chapters[0].html.contains("<p>Hi</p>"));
        assert_eq!(book.chapters[1].label, "Chapter 2");
        let cover = book.cover.unwrap();
        assert_eq!(cover.mime, "image/jpeg");
        assert_eq!(cover.b64, base64_encode(b"FAKEJPGDATA"));
        assert!(!book.truncated);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn epub_traversal_and_damage_refused() {
        let root = temp_root("epub2");
        let evil_opf = OPF.replace("ch2.xhtml", "../../evil.xhtml");
        let p = root.join("e.epub");
        write_zip(&p, &[
            ("META-INF/container.xml", CONTAINER.as_bytes()),
            ("OEBPS/content.opf", evil_opf.as_bytes()),
            ("OEBPS/ch1.xhtml", CH1.as_bytes()),
        ]);
        // Evil spine item skipped, good chapter kept.
        let book = preview_epub(&p).unwrap();
        assert_eq!(book.chapters.len(), 1);
        let q = root.join("q.epub");
        write_zip(&q, &[("../evil.txt", b"x".as_slice())]);
        assert!(preview_epub(&q).unwrap_err().contains("damaged"));
        let r = root.join("r.epub");
        fs::write(&r, "not a zip").unwrap();
        assert!(preview_epub(&r).unwrap_err().contains("damaged"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn cbz_pages_natural_and_bytes() {
        let root = temp_root("cbz");
        let p = root.join("c.cbz");
        write_zip(&p, &[
            ("p10.png", b"TEN".as_slice()),
            ("p2.png", b"TWO".as_slice()),
            ("note.txt", b"readme".as_slice()),
        ]);
        let info = preview_comic_info(&p).unwrap();
        assert_eq!(info.pages, vec!["p2.png", "p10.png"]);
        let page = preview_comic_page(&p, 1).unwrap();
        assert_eq!(page.name, "p10.png");
        assert_eq!(page.mime, "image/png");
        assert_eq!(page.b64, base64_encode(b"TEN"));
        assert_eq!((page.index, page.total), (1, 2));
        assert!(preview_comic_page(&p, 7).is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn manufacturing_parts_unpack_and_guard() {
        let root = temp_root("3mf");
        let rels = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="r1" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel" Target="/3D/3dmodel.model"/></Relationships>"#;
        let model = r#"<?xml version="1.0"?><model unit="millimeter" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02"><resources><object id="1" type="model"><mesh><vertices><vertex x="0" y="0" z="0"/><vertex x="1" y="0" z="0"/><vertex x="0" y="1" z="0"/></vertices><triangles><triangle v1="0" v2="1" v3="2"/></triangles></mesh></object></resources><build><item objectid="1"/></build></model>"#;
        let p = root.join("a.3mf");
        write_zip(&p, &[("_rels/.rels", rels.as_bytes()), ("3D/3dmodel.model", model.as_bytes())]);
        let out = preview_3mf_parts(&p).unwrap();
        assert_eq!(out.parts.len(), 1);
        assert!(out.parts.contains_key("3D/3dmodel.model"));
        assert!(!out.relationships.is_empty());
        let q = root.join("q.3mf");
        write_zip(&q, &[("3D/3dmodel.model", model.as_bytes())]);
        assert!(preview_3mf_parts(&q).unwrap_err().contains("damaged"));
        let r = root.join("r.3mf");
        write_zip(&r, &[("_rels/.rels", rels.as_bytes()), ("../evil.model", model.as_bytes())]);
        assert!(preview_3mf_parts(&r).unwrap_err().contains("damaged"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn cbt_tar_pages_and_cbr_refused() {
        let root = temp_root("cbt");
        let p = root.join("c.cbt");
        {
            let f = fs::File::create(&p).unwrap();
            let mut ar = tar::Builder::new(f);
            for (name, data) in [("b.jpg", b"B".as_slice()), ("a.jpg", b"A".as_slice())] {
                let mut header = tar::Header::new_gnu();
                header.set_size(data.len() as u64);
                header.set_entry_type(tar::EntryType::Regular);
                header.set_path(name).unwrap();
                header.set_cksum();
                ar.append(&header, data).unwrap();
            }
            let _f = ar.into_inner().unwrap();
        }
        // Note: plain (uncompressed) tar; .cbt readers accept both.
        let info = preview_comic_info(&p).unwrap();
        assert_eq!(info.pages, vec!["a.jpg", "b.jpg"]);
        let r = root.join("r.cbr");
        fs::write(&r, "x").unwrap();
        assert!(preview_comic_info(&r).unwrap_err().contains("CBR"));
        let _ = fs::remove_dir_all(&root);
    }
}
