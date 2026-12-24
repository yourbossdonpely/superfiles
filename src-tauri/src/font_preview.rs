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

//! Font previews for Super Files by Don PELY (IMP-052 slice).
//!
//! Reads sfnt name tables (family/style/full/version) and glyph counts from
//! TrueType/OpenType/TTC/WOFF files without rendering anything: the UI draws
//! the specimen with the platform's own text stack. WOFF2 needs Brotli and
//! is honestly refused.

use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Read;
use std::path::Path;

pub const FONT_BYTE_LIMIT: u64 = 64 * 1024 * 1024;
pub const FACE_LIMIT: usize = 64;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FontFaceInfo {
    pub family: String,
    pub style: String,
    pub full: String,
    pub version: String,
    pub glyphs: u32,
    pub postscript: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FontPreview {
    pub format: String,
    pub faces: Vec<FontFaceInfo>,
}

fn rd16(data: &[u8], at: usize) -> Option<u16> {
    data.get(at..at + 2).map(|b| u16::from_be_bytes([b[0], b[1]]))
}

fn rd32(data: &[u8], at: usize) -> Option<u32> {
    data.get(at..at + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

/// Macintosh Roman high half (0x80–0xFF), for platform-1 name strings.
const MAC_ROMAN: &str = "ÄÅÇÉÑÖÜáàâäãåçéèêëíìîïñóòôöõúùûü†°¢£§•¶ß®©™´¨≠ÆØ∞±≤≥¥µ∂Σ∏π∫ªºΩæø¿¡¬√ƒ≈∆«»… ÀÃÕŒœ–—“”‘’÷◊ÿŸ⁄¤‹›ﬁﬂ‡·‚„‰ÂÊÁËÈÍÎÏÌÓÔÒÚÛÙıˆ˜¯˘˙˚¸˝˛ˇ";

fn decode_name(bytes: &[u8], platform: u16) -> String {
    if platform == 1 {
        return bytes
            .iter()
            .map(|&b| {
                if b < 0x80 {
                    b as char
                } else {
                    MAC_ROMAN.chars().nth((b - 0x80) as usize).unwrap_or('\u{FFFD}')
                }
            })
            .collect();
    }
    if bytes.len() % 2 != 0 {
        return String::from_utf8_lossy(bytes).into_owned();
    }
    let units: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
    String::from_utf16_lossy(&units)
}

struct NameRecord {
    platform: u16,
    encoding: u16,
    lang: u16,
    id: u16,
    bytes: Vec<u8>,
}

fn parse_name_table(table: &[u8]) -> Vec<NameRecord> {
    let mut out = Vec::new();
    let count = rd16(table, 2).unwrap_or(0) as usize;
    let storage = rd16(table, 4).unwrap_or(0) as usize;
    if count > 500 || storage > table.len() {
        return out;
    }
    for i in 0..count {
        let base = 6 + i * 12;
        let (Some(platform), Some(encoding), Some(lang), Some(id), Some(len), Some(off)) = (
            rd16(table, base),
            rd16(table, base + 2),
            rd16(table, base + 4),
            rd16(table, base + 6),
            rd16(table, base + 8),
            rd16(table, base + 10),
        ) else {
            break;
        };
        let (len, off) = (len as usize, off as usize);
        if len > 4096 {
            continue;
        }
        let (Some(start), Some(end)) = (storage.checked_add(off), storage.checked_add(off).and_then(|s| s.checked_add(len))) else {
            continue;
        };
        if end > table.len() {
            continue;
        }
        out.push(NameRecord { platform, encoding, lang, id, bytes: table[start..end].to_vec() });
    }
    out
}

/// Best string for a name ID: Windows Unicode US English, then Mac Roman,
/// then Unicode platform, then anything that decodes.
fn pick_name(records: &[NameRecord], id: u16) -> String {
    let cands: Vec<&NameRecord> = records.iter().filter(|r| r.id == id).collect();
    if cands.is_empty() {
        return String::new();
    }
    let pick = cands
        .iter()
        .find(|r| r.platform == 3 && r.encoding == 1 && r.lang == 0x409)
        .or_else(|| cands.iter().find(|r| r.platform == 3 && r.encoding == 1))
        .or_else(|| cands.iter().find(|r| r.platform == 1 && r.encoding == 0))
        .or_else(|| cands.iter().find(|r| r.platform == 0))
        .or_else(|| cands.first());
    pick.map(|r| {
        decode_name(&r.bytes, r.platform).trim().chars().take(300).collect()
    })
    .unwrap_or_default()
}

/// Locate a table by tag. Per the OpenType spec, table offsets in a face
/// directory are absolute from the start of the file (this is what lets TTC
/// faces share tables); only the directory itself sits at `face_off`.
fn table_range(data: &[u8], face_off: usize, count: usize, want: &[u8; 4]) -> Option<(usize, usize)> {
    for i in 0..count {
        let at = face_off + 12 + i * 16;
        if data.get(at..at + 4)? == *want {
            let off = rd32(data, at + 8)? as usize;
            let len = rd32(data, at + 12)? as usize;
            if len > 32 * 1024 * 1024 {
                return None;
            }
            off.checked_add(len).and_then(|end| if end <= data.len() { Some(()) } else { None })?;
            return Some((off, len));
        }
    }
    None
}

/// Parse one sfnt face at `offset` (shared by ttf/otf/ttc faces).
fn parse_sfnt_face(data: &[u8], offset: usize) -> Option<FontFaceInfo> {
    let magic = rd32(data, offset)?;
    if !matches!(magic, 0x0001_0000 | 0x7472_7565 | 0x7479_7031 | 0x4F54_544F) {
        return None;
    }
    let count = rd16(data, offset + 4)? as usize;
    if count == 0 || count > 100 {
        return None;
    }
    let (name_off, name_len) = table_range(data, offset, count, b"name")?;
    let records = parse_name_table(&data[name_off..name_off + name_len]);
    let glyphs = table_range(data, offset, count, b"maxp")
        .and_then(|(o, l)| if l >= 6 { rd16(data, o + 4) } else { None })
        .unwrap_or(0) as u32;
    Some(FontFaceInfo {
        family: pick_name(&records, 1),
        style: pick_name(&records, 2),
        full: pick_name(&records, 4),
        version: pick_name(&records, 5),
        glyphs,
        postscript: pick_name(&records, 6),
    })
}

fn parse_ttc(data: &[u8]) -> Option<Vec<FontFaceInfo>> {
    let fonts = rd32(data, 8)? as usize;
    if fonts == 0 || fonts > FACE_LIMIT {
        return None;
    }
    let mut out = Vec::new();
    for i in 0..fonts {
        let off = rd32(data, 12 + i * 4)? as usize;
        if off >= data.len() {
            return None;
        }
        out.push(parse_sfnt_face(data, off)?);
    }
    Some(out)
}

fn inflate(data: &[u8]) -> Option<Vec<u8>> {
    use flate2::read::ZlibDecoder;
    let dec = ZlibDecoder::new(data);
    let mut out = Vec::new();
    dec.take(32 * 1024 * 1024).read_to_end(&mut out).ok()?;
    Some(out)
}

fn parse_woff(data: &[u8]) -> Option<Vec<FontFaceInfo>> {
    let count = rd16(data, 12)? as usize;
    if count == 0 || count > 100 {
        return None;
    }
    // Rebuild an sfnt directory in memory: name/maxp inflated as needed.
    let mut name_table: Option<Vec<u8>> = None;
    let mut maxp_table: Option<Vec<u8>> = None;
    for i in 0..count {
        let at = 44 + i * 20;
        let tag = data.get(at..at + 4)?;
        let off = rd32(data, at + 4)? as usize;
        let comp_len = rd32(data, at + 8)? as usize;
        let orig_len = rd32(data, at + 12)? as usize;
        if comp_len > 32 * 1024 * 1024 || orig_len > 32 * 1024 * 1024 {
            return None;
        }
        let end = off.checked_add(comp_len)?;
        if end > data.len() || (tag != b"name" && tag != b"maxp") {
            continue;
        }
        let raw = &data[off..end];
        let table = if comp_len < orig_len { inflate(raw)? } else { raw.to_vec() };
        if tag == b"name" {
            name_table = Some(table);
        } else {
            maxp_table = Some(table);
        }
    }
    let name_table = name_table?;
    let records = parse_name_table(&name_table);
    let glyphs = maxp_table
        .as_deref()
        .and_then(|t| if t.len() >= 6 { rd16(t, 4) } else { None })
        .unwrap_or(0) as u32;
    Some(vec![FontFaceInfo {
        family: pick_name(&records, 1),
        style: pick_name(&records, 2),
        full: pick_name(&records, 4),
        version: pick_name(&records, 5),
        glyphs,
        postscript: pick_name(&records, 6),
    }])
}

pub fn preview_font(path: &Path) -> Result<FontPreview, String> {
    let meta = fs::symlink_metadata(path).map_err(|e| format!("Could not read '{}': {}", path.display(), e))?;
    if !meta.is_file() {
        return Err(format!("'{}' is not a file.", path.display()));
    }
    let mut f = fs::File::open(path).map_err(|e| format!("Could not read '{}': {}", path.display(), e))?;
    let mut data = Vec::new();
    f.by_ref()
        .take(FONT_BYTE_LIMIT + 1)
        .read_to_end(&mut data)
        .map_err(|e| format!("Could not read '{}': {}", path.display(), e))?;
    if data.len() as u64 > FONT_BYTE_LIMIT {
        return Err("This font file is too large to preview.".to_string());
    }
    if data.len() < 12 {
        return Err("This file is not a font.".to_string());
    }
    let magic = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
    let (format, faces) = match magic {
        0x774F_4632 => return Err("WOFF2 fonts can’t be previewed here (Brotli support isn’t included).".to_string()),
        0x774F_4646 => ("WOFF", parse_woff(&data)),
        0x7474_6366 => ("TrueType Collection", parse_ttc(&data)),
        0x0001_0000 | 0x7472_7565 | 0x7479_7031 => ("TrueType", parse_sfnt_face(&data, 0).map(|f| vec![f])),
        0x4F54544F => ("OpenType", parse_sfnt_face(&data, 0).map(|f| vec![f])),
        _ => return Err("This file is not a font.".to_string()),
    };
    let faces = faces.filter(|f| !f.is_empty()).ok_or_else(|| "This font has no readable faces.".to_string())?;
    Ok(FontPreview { format: format.into(), faces })
}

/// Extract one standalone sfnt (`.ttf`/`.otf`) from a `.ttc` collection as
/// a self-contained buffer with rewritten table offsets so WebView `FontFace`
/// can render any chosen face index instead of always face 0.
pub fn extract_ttc_face_bytes(data: &[u8], index: usize) -> Result<Vec<u8>, String> {
    if data.len() < 12 || rd32(data, 0) != Some(0x7474_6366) {
        return Err("This font is not a TrueType Collection.".to_string());
    }
    let fonts = rd32(data, 8).ok_or_else(|| "This font collection is damaged.".to_string())? as usize;
    if fonts == 0 || fonts > FACE_LIMIT || index >= fonts {
        return Err("That font face index isn’t available.".to_string());
    }
    let face_off = rd32(data, 12 + index * 4)
        .ok_or_else(|| "This font collection is damaged.".to_string())? as usize;
    let magic = rd32(data, face_off).ok_or_else(|| "This font face is damaged.".to_string())?;
    if !matches!(magic, 0x0001_0000 | 0x7472_7565 | 0x7479_7031 | 0x4F54_544F) {
        return Err("This font face has an unsupported format.".to_string());
    }
    let count = rd16(data, face_off + 4).ok_or_else(|| "This font face is damaged.".to_string())? as usize;
    if count == 0 || count > 100 {
        return Err("This font face is damaged.".to_string());
    }
    let dir_len = 12usize.checked_add(count * 16).ok_or_else(|| "This font face is damaged.".to_string())?;
    let dir_end = face_off.checked_add(dir_len).ok_or_else(|| "This font face is damaged.".to_string())?;
    if dir_end > data.len() {
        return Err("This font face is damaged.".to_string());
    }
    let mut out = Vec::with_capacity(dir_len + 4096);
    out.extend_from_slice(&data[face_off..dir_end]);
    for i in 0..count {
        let entry_in = face_off + 12 + i * 16;
        let orig_off = rd32(data, entry_in + 8).ok_or_else(|| "This font face is damaged.".to_string())? as usize;
        let len = rd32(data, entry_in + 12).ok_or_else(|| "This font face is damaged.".to_string())? as usize;
        let end = orig_off.checked_add(len).ok_or_else(|| "This font face is damaged.".to_string())?;
        if len > 32 * 1024 * 1024 || end > data.len() || (out.len() + len) as u64 > FONT_BYTE_LIMIT {
            return Err("This font face is damaged.".to_string());
        }
        let new_off = u32::try_from(out.len()).map_err(|_| "This font face is too large.".to_string())?;
        let entry_out = 12 + i * 16;
        out[entry_out + 8..entry_out + 12].copy_from_slice(&new_off.to_be_bytes());
        out.extend_from_slice(&data[orig_off..end]);
        while out.len() % 4 != 0 {
            out.push(0);
        }
    }
    Ok(out)
}

/// Extract face `index` from a `.ttc` file on disk and return it base64-encoded.
pub fn preview_font_face(path: &Path, index: usize) -> Result<String, String> {
    let meta = fs::symlink_metadata(path).map_err(|e| format!("Could not read '{}': {}", path.display(), e))?;
    if !meta.is_file() {
        return Err(format!("'{}' is not a file.", path.display()));
    }
    let mut f = fs::File::open(path).map_err(|e| format!("Could not read '{}': {}", path.display(), e))?;
    let mut data = Vec::new();
    f.by_ref()
        .take(FONT_BYTE_LIMIT + 1)
        .read_to_end(&mut data)
        .map_err(|e| format!("Could not read '{}': {}", path.display(), e))?;
    if data.len() as u64 > FONT_BYTE_LIMIT {
        return Err("This font file is too large to preview.".to_string());
    }
    let face_bytes = extract_ttc_face_bytes(&data, index)?;
    Ok(crate::book_preview::base64_encode(&face_bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;
    use std::path::PathBuf;

    fn utf16be(s: &str) -> Vec<u8> {
        let mut out = Vec::new();
        for u in s.encode_utf16() {
            out.extend_from_slice(&u.to_be_bytes());
        }
        out
    }

    /// Minimal sfnt: name table with Windows family/style/full/version/ps +
    /// MacRoman family fallback, maxp with N glyphs.
    fn make_sfnt(family: &str, style: &str, glyphs: u16) -> Vec<u8> {
        let strings: Vec<(u16, u16, u16, u16, Vec<u8>)> = vec![
            (3, 1, 0x409, 1, utf16be(family)),
            (3, 1, 0x409, 2, utf16be(style)),
            (3, 1, 0x409, 4, utf16be(&format!("{} {}", family, style))),
            (3, 1, 0x409, 5, utf16be("Version 1.0")),
            (3, 1, 0x409, 6, utf16be(&format!("{}-{}", family.replace(' ', ""), style.replace(' ', "")))),
            (1, 0, 0, 1, family.bytes().collect()),
        ];
        let mut storage = Vec::new();
        let mut records = Vec::new();
        for (plat, enc, lang, id, bytes) in &strings {
            records.push((*plat, *enc, *lang, *id, storage.len(), bytes.len()));
            storage.extend_from_slice(bytes);
        }
        let mut name = Vec::new();
        name.extend_from_slice(&0u16.to_be_bytes());
        name.extend_from_slice(&(records.len() as u16).to_be_bytes());
        name.extend_from_slice(&((6 + records.len() * 12) as u16).to_be_bytes());
        for (plat, enc, lang, id, off, len) in &records {
            name.extend_from_slice(&plat.to_be_bytes());
            name.extend_from_slice(&enc.to_be_bytes());
            name.extend_from_slice(&lang.to_be_bytes());
            name.extend_from_slice(&id.to_be_bytes());
            name.extend_from_slice(&(*len as u16).to_be_bytes());
            name.extend_from_slice(&(*off as u16).to_be_bytes());
        }
        name.extend_from_slice(&storage);
        let mut maxp = vec![0u8; 6];
        maxp[0..4].copy_from_slice(&0x00005000u32.to_be_bytes());
        maxp[4..6].copy_from_slice(&glyphs.to_be_bytes());
        // sfnt: magic, numTables=2, searchRange/entrySelector/rangeShift, dir.
        let mut out = Vec::new();
        out.extend_from_slice(&0x00010000u32.to_be_bytes());
        out.extend_from_slice(&2u16.to_be_bytes());
        out.extend_from_slice(&[0u8; 6]);
        let name_off = 12 + 32;
        let maxp_off = name_off + name.len();
        out.extend_from_slice(b"name");
        out.extend_from_slice(&0u32.to_be_bytes());
        out.extend_from_slice(&(name_off as u32).to_be_bytes());
        out.extend_from_slice(&(name.len() as u32).to_be_bytes());
        out.extend_from_slice(b"maxp");
        out.extend_from_slice(&0u32.to_be_bytes());
        out.extend_from_slice(&(maxp_off as u32).to_be_bytes());
        out.extend_from_slice(&(maxp.len() as u32).to_be_bytes());
        out.extend_from_slice(&name);
        out.extend_from_slice(&maxp);
        out
    }

    /// Assemble a spec-compliant TTC: face blobs concatenated after the
    /// header with each directory's table offsets patched to file-absolute.
    fn make_ttc(faces: &[Vec<u8>]) -> Vec<u8> {
        let n = faces.len();
        let mut ttc = Vec::new();
        ttc.extend_from_slice(b"ttcf");
        ttc.extend_from_slice(&0x0001_0000u32.to_be_bytes());
        ttc.extend_from_slice(&(n as u32).to_be_bytes());
        let mut face_off = 12 + 4 * n;
        for f in faces {
            ttc.extend_from_slice(&(face_off as u32).to_be_bytes());
            face_off += f.len();
        }
        let mut base = 12 + 4 * n;
        for f in faces {
            let mut patched = f.clone();
            let count = u16::from_be_bytes([patched[4], patched[5]]) as usize;
            for t in 0..count {
                let at = 12 + t * 16 + 8;
                let rel = u32::from_be_bytes([patched[at], patched[at + 1], patched[at + 2], patched[at + 3]]) as usize;
                patched[at..at + 4].copy_from_slice(&((base + rel) as u32).to_be_bytes());
            }
            ttc.extend_from_slice(&patched);
            base += f.len();
        }
        ttc
    }

    fn write_font(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
        let p = dir.join(name);
        fs::write(&p, bytes).unwrap();
        p
    }

    #[test]
    fn ttf_names_and_glyphs() {
        let root = std::env::temp_dir().join(format!("superfiles-font-ttf-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let p = write_font(&root, "a.ttf", &make_sfnt("Testface", "Bold", 123));
        let pv = preview_font(&p).unwrap();
        assert_eq!(pv.format, "TrueType");
        assert_eq!(pv.faces.len(), 1);
        let f = &pv.faces[0];
        assert_eq!(f.family, "Testface");
        assert_eq!(f.style, "Bold");
        assert_eq!(f.full, "Testface Bold");
        assert_eq!(f.version, "Version 1.0");
        assert_eq!(f.glyphs, 123);
        assert_eq!(f.postscript, "Testface-Bold");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn ttc_two_faces_and_garbage() {
        let root = std::env::temp_dir().join(format!("superfiles-font-ttc-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let a = make_sfnt("Alpha", "Regular", 10);
        let b = make_sfnt("Beta", "Italic", 20);
        let ttc = make_ttc(&[a, b]);
        let p = write_font(&root, "c.ttc", &ttc);
        let pv = preview_font(&p).unwrap();
        assert_eq!(pv.format, "TrueType Collection");
        assert_eq!(pv.faces.iter().map(|f| f.family.clone()).collect::<Vec<_>>(), vec!["Alpha", "Beta"]);
        assert_eq!(pv.faces[1].glyphs, 20);
        let g = write_font(&root, "g.ttf", b"definitely not a font file!!!");
        assert!(preview_font(&g).unwrap_err().contains("not a font"));
        let w2 = write_font(&root, "w.woff2", b"wOF2junkjunkjunk");
        assert!(preview_font(&w2).unwrap_err().contains("WOFF2"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn woff_stored_and_deflated() {
        use flate2::write::ZlibEncoder;
        let root = std::env::temp_dir().join(format!("superfiles-font-woff-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        // Reuse the sfnt builder's tables by re-parsing: build raw tables.
        let sfnt = make_sfnt("Woffy", "Regular", 42);
        // name table lives at dir entry 0, maxp at entry 1 of our fixture.
        let name_off = u32::from_be_bytes([sfnt[20], sfnt[21], sfnt[22], sfnt[23]]) as usize;
        let name_len = u32::from_be_bytes([sfnt[24], sfnt[25], sfnt[26], sfnt[27]]) as usize;
        let maxp_off = u32::from_be_bytes([sfnt[36], sfnt[37], sfnt[38], sfnt[39]]) as usize;
        let maxp_len = u32::from_be_bytes([sfnt[40], sfnt[41], sfnt[42], sfnt[43]]) as usize;
        let name_raw = sfnt[name_off..name_off + name_len].to_vec();
        let maxp_raw = sfnt[maxp_off..maxp_off + maxp_len].to_vec();
        // Real writers only deflate when it shrinks: name table compresses,
        // the tiny maxp stays stored.
        let mut enc = ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        enc.write_all(&name_raw).unwrap();
        let name_deflated = enc.finish().unwrap();
        assert!(name_deflated.len() < name_raw.len());
        let dir_end = 44 + 2 * 20;
        let name_at = dir_end;
        let maxp_at = name_at + name_deflated.len();
        let total = maxp_at + maxp_raw.len();
        let mut woff = Vec::new();
        woff.extend_from_slice(b"wOFF");
        woff.extend_from_slice(&0x00010000u32.to_be_bytes());
        woff.extend_from_slice(&(total as u32).to_be_bytes());
        woff.extend_from_slice(&2u16.to_be_bytes());
        woff.extend_from_slice(&0u16.to_be_bytes());
        woff.extend_from_slice(&0u32.to_be_bytes());
        woff.extend_from_slice(&1u16.to_be_bytes());
        woff.extend_from_slice(&0u16.to_be_bytes());
        woff.extend_from_slice(&0u32.to_be_bytes()); // metaOffset
        woff.extend_from_slice(&0u32.to_be_bytes()); // metaLength
        woff.extend_from_slice(&0u32.to_be_bytes()); // metaOrigLength
        woff.extend_from_slice(&0u32.to_be_bytes()); // privOffset
        woff.extend_from_slice(&0u32.to_be_bytes()); // privLength
        woff.extend_from_slice(b"name");
        woff.extend_from_slice(&(name_at as u32).to_be_bytes());
        woff.extend_from_slice(&(name_deflated.len() as u32).to_be_bytes());
        woff.extend_from_slice(&(name_raw.len() as u32).to_be_bytes());
        woff.extend_from_slice(&0u32.to_be_bytes());
        woff.extend_from_slice(b"maxp");
        woff.extend_from_slice(&(maxp_at as u32).to_be_bytes());
        woff.extend_from_slice(&(maxp_raw.len() as u32).to_be_bytes());
        woff.extend_from_slice(&(maxp_raw.len() as u32).to_be_bytes());
        woff.extend_from_slice(&0u32.to_be_bytes());
        woff.extend_from_slice(&name_deflated);
        woff.extend_from_slice(&maxp_raw);
        let p = write_font(&root, "w.woff", &woff);
        let pv = preview_font(&p).unwrap();
        assert_eq!(pv.format, "WOFF");
        assert_eq!(pv.faces[0].family, "Woffy");
        assert_eq!(pv.faces[0].glyphs, 42);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn ttc_extracts_individual_face_and_rejects_bad_index() {
        let a = make_sfnt("Alpha", "Regular", 10);
        let b = make_sfnt("Beta", "Italic", 25);
        let ttc = make_ttc(&[a.clone(), b]);

        let f0 = extract_ttc_face_bytes(&ttc, 0).unwrap();
        let p0 = parse_sfnt_face(&f0, 0).unwrap();
        assert_eq!(p0.family, "Alpha");
        assert_eq!(p0.glyphs, 10);

        let f1 = extract_ttc_face_bytes(&ttc, 1).unwrap();
        let p1 = parse_sfnt_face(&f1, 0).unwrap();
        assert_eq!(p1.family, "Beta");
        assert_eq!(p1.style, "Italic");
        assert_eq!(p1.glyphs, 25);

        assert!(extract_ttc_face_bytes(&ttc, 2).is_err());
        assert!(extract_ttc_face_bytes(&a, 0).is_err());
    }
}
