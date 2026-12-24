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

//! Minimal JPEG EXIF camera extraction for batch-rename `{camera}` tokens.
//! Reads Make/Model from the first EXIF IFD (no image decoding). Returns
//! "Unknown camera" when absent/unparseable — never errors.

use std::fs::File;
use std::io::Read;
use std::path::Path;

pub fn camera_name(path: &Path) -> String {
    match camera_name_inner(path) {
        Some(s) if !s.trim().is_empty() => s.trim().to_string(),
        _ => "Unknown camera".to_string(),
    }
}

fn camera_name_inner(path: &Path) -> Option<String> {
    let mut f = File::open(path).ok()?;
    let mut buf = vec![0u8; 256 * 1024];
    let n = f.read(&mut buf).ok()?;
    buf.truncate(n);
    if buf.len() < 4 || buf[0] != 0xFF || buf[1] != 0xD8 {
        return None;
    }
    // Find APP1 Exif segment.
    let mut i = 2usize;
    while i + 4 <= buf.len() {
        if buf[i] != 0xFF {
            break;
        }
        let marker = buf[i + 1];
        if marker == 0xDA || marker == 0xD9 {
            break;
        }
        let len = u16::from_be_bytes([buf[i + 2], buf[i + 3]]) as usize;
        if len < 2 || i + 2 + len > buf.len() {
            break;
        }
        let seg = &buf[i + 4..i + 2 + len];
        if marker == 0xE1 && seg.len() >= 6 && &seg[0..6] == b"Exif\0\0" {
            return parse_tiff(&seg[6..]);
        }
        i += 2 + len;
    }
    None
}

fn u16le(b: &[u8], off: usize, le: bool) -> Option<u16> {
    let s = b.get(off..off + 2)?;
    Some(if le { u16::from_le_bytes([s[0], s[1]]) } else { u16::from_be_bytes([s[0], s[1]]) })
}
fn u32le(b: &[u8], off: usize, le: bool) -> Option<u32> {
    let s = b.get(off..off + 4)?;
    Some(if le { u32::from_le_bytes([s[0], s[1], s[2], s[3]]) } else { u32::from_be_bytes([s[0], s[1], s[2], s[3]]) })
}

fn parse_ascii(tiff: &[u8], _entry_off: usize, value_off_field: usize, le: bool, count: u32) -> Option<String> {
    let is_offset = count > 4;
    let off = if is_offset {
        u32le(tiff, value_off_field, le)? as usize
    } else {
        value_off_field
    };
    let end = off.checked_add(count as usize)?;
    let bytes = tiff.get(off..end)?;
    let s = String::from_utf8_lossy(bytes);
    Some(s.trim_matches('\0').trim().to_string())
}

fn parse_tiff(tiff: &[u8]) -> Option<String> {
    if tiff.len() < 8 {
        return None;
    }
    let le = match &tiff[0..2] {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    if u16le(tiff, 2, le)? != 42 {
        return None;
    }
    let ifd0 = u32le(tiff, 4, le)? as usize;
    let count = u16le(tiff, ifd0, le)? as usize;
    let mut make: Option<String> = None;
    let mut model: Option<String> = None;
    for n in 0..count {
        let eoff = ifd0 + 2 + n * 12;
        let Some(tag) = u16le(tiff, eoff, le) else { continue };
        let Some(ty) = u16le(tiff, eoff + 2, le) else { continue };
        let Some(cnt) = u32le(tiff, eoff + 4, le) else { continue };
        if ty != 2 {
            continue; // ASCII only
        }
        let val = parse_ascii(tiff, eoff, eoff + 8, le, cnt);
        match tag {
            0x010F => make = val,
            0x0110 => model = val,
            _ => {}
        }
    }
    match (make, model) {
        (Some(m), Some(mo)) => {
            let m = m.trim();
            let mo = mo.trim();
            if mo.to_lowercase().starts_with(&m.to_lowercase()) && !m.is_empty() {
                Some(mo.to_string())
            } else if m.is_empty() {
                Some(mo.to_string())
            } else {
                Some(format!("{} {}", m, mo).trim().to_string())
            }
        }
        (Some(m), None) => Some(m),
        (None, Some(mo)) => Some(mo),
        (None, None) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    #[test]
    fn parses_make_model_little_endian() {
        // Build a minimal TIFF: II, 42, IFD0 at 8, 2 entries (Make, Model) ASCII offsets.
        let mut tiff: Vec<u8> = Vec::new();
        tiff.extend_from_slice(b"II");
        tiff.extend_from_slice(&42u16.to_le_bytes());
        tiff.extend_from_slice(&8u32.to_le_bytes());
        tiff.extend_from_slice(&2u16.to_le_bytes());
        let make = b"Canon\0";
        let model = b"Canon EOS R5\0";
        let ifd_size = 2 + 24 + 4;
        let make_off = (8 + ifd_size) as u32;
        let model_off = make_off + make.len() as u32;
        // entry Make (0x010F, ASCII=2, count, offset)
        tiff.extend_from_slice(&0x010Fu16.to_le_bytes());
        tiff.extend_from_slice(&2u16.to_le_bytes());
        tiff.extend_from_slice(&(make.len() as u32).to_le_bytes());
        tiff.extend_from_slice(&make_off.to_le_bytes());
        // entry Model (0x0110)
        tiff.extend_from_slice(&0x0110u16.to_le_bytes());
        tiff.extend_from_slice(&2u16.to_le_bytes());
        tiff.extend_from_slice(&(model.len() as u32).to_le_bytes());
        tiff.extend_from_slice(&model_off.to_le_bytes());
        tiff.extend_from_slice(&0u32.to_le_bytes()); // next IFD
        tiff.extend_from_slice(make);
        tiff.extend_from_slice(model);
        assert_eq!(parse_tiff(&tiff).as_deref(), Some("Canon EOS R5"));
    }

    #[test]
    fn missing_file_is_unknown_camera() {
        assert_eq!(camera_name(Path::new("/definitely/not/here.jpg")), "Unknown camera");
    }

    #[test]
    fn jpeg_without_exif_is_unknown() {
        let dir = std::env::temp_dir().join(format!("sf-exif-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("plain.jpg");
        let mut f = std::fs::File::create(&p).unwrap();
        f.write_all(&[0xFF, 0xD8, 0xFF, 0xD9]).unwrap();
        drop(f);
        assert_eq!(camera_name(&p), "Unknown camera");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
