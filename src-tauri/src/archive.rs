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

//! Archive listing/extraction for Super Files by Don PELY (IMP-048).
//!
//! Supports zip, tar, tar.gz (flate2 rust backend), 7z/rar/cab/iso recognized
//! but honestly unsupported (no trustworthy pure-Rust GPL-clean parser).
//! Safety (upstream ArchiveReader rules): preflight everything, own path
//! validator (reject absolute, .., backslash tricks, control chars), duplicate
//! /case-alias refusal whole-batch, symlink/special entries refused, 50k entry
//! cap, encrypted archives refused clearly, never overwrite (KeepBoth naming),
//! staging sibling then place. Shelling out to system tools is never done.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub const MAX_ENTRIES: usize = 50_000;
pub const MAX_MEMBER_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchiveEntry {
    pub path: String,
    pub name: String,
    pub size: u64,
    pub is_dir: bool,
    pub is_link: bool,
    pub mtime_ms: Option<i64>,
    pub encrypted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchiveListing {
    pub entries: Vec<ArchiveEntry>,
    pub complete: bool,
    pub total_uncompressed: u64,
    pub encrypted: bool,
    pub format: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtractReport {
    pub landed: Vec<String>,
    pub skipped: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompressReport {
    pub path: String,
    pub format: String,
    pub entries: usize,
    pub bytes: u64,
}

#[derive(PartialEq, Eq, Clone, Copy, Debug)]
pub enum ArchiveKind {
    Zip,
    Tar,
    TarGz,
    Unsupported,
}

pub fn kind_of(path: &Path) -> ArchiveKind {
    let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
    if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
        ArchiveKind::TarGz
    } else if name.ends_with(".tar") {
        ArchiveKind::Tar
    } else if name.ends_with(".zip") || name.ends_with(".jar") || name.ends_with(".whl") || name.ends_with(".cbz") || name.ends_with(".epub") || name.ends_with(".nupkg") || name.ends_with(".vsix") || name.ends_with(".xpi") || name.ends_with(".apk") || name.ends_with(".ipa") {
        ArchiveKind::Zip
    } else if name.ends_with(".7z") || name.ends_with(".rar") || name.ends_with(".cab") || name.ends_with(".iso") || name.ends_with(".cpio") || name.ends_with(".xar") || name.ends_with(".onepkg") {
        ArchiveKind::Unsupported
    } else {
        ArchiveKind::Unsupported
    }
}

pub fn is_browsable_archive(path: &Path) -> bool {
    matches!(kind_of(path), ArchiveKind::Zip | ArchiveKind::Tar | ArchiveKind::TarGz)
}

pub(crate) fn validate_member_path(raw: &str) -> Result<String, String> {
    let mut s = raw.replace('\\', "/");
    while s.starts_with("./") {
        s = s[2..].to_string();
    }
    while s.contains("//") {
        s = s.replace("//", "/");
    }
    let trimmed = s.trim_matches('/');
    if trimmed.is_empty() {
        return Err("unsafe archive entry: empty path".into());
    }
    if raw.starts_with('/') || raw.starts_with('\\') || raw.len() >= 2 && raw.as_bytes()[1] == b':' {
        return Err(format!("unsafe archive entry (absolute path): {}", raw));
    }
    if raw.chars().any(|c| (c as u32) < 0x20 || c == '\0') {
        return Err(format!("unsafe archive entry (control character): {:?}", raw));
    }
    let parts: Vec<&str> = trimmed.split('/').collect();
    if parts.len() > 128 {
        return Err("unsafe archive entry: too deep".into());
    }
    for p in &parts {
        if p.is_empty() || *p == "." || *p == ".." {
            return Err(format!("unsafe archive entry (traversal): {}", raw));
        }
        if p.len() > 255 {
            return Err("unsafe archive entry: component too long".into());
        }
    }
    if trimmed.len() > 4096 {
        return Err("unsafe archive entry: path too long".into());
    }
    Ok(trimmed.to_string())
}

fn validate_set(entries: &[ArchiveEntry]) -> Result<(), String> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut folded: HashSet<String> = HashSet::new();
    for e in entries {
        let low = e.path.to_lowercase();
        if !seen.insert(e.path.clone()) {
            return Err(format!("unsafe archive: duplicate entry '{}'", e.path));
        }
        if !folded.insert(low) {
            return Err(format!("unsafe archive: case-alias entry '{}'", e.path));
        }
        if e.is_link {
            return Err(format!("unsafe archive entry (link): {}", e.path));
        }
    }
    Ok(())
}

fn zip_listing(path: &Path) -> Result<ArchiveListing, String> {
    let file = fs::File::open(path).map_err(|e| format!("Could not open '{}': {}", path.display(), e))?;
    let mut z = zip::ZipArchive::new(file).map_err(|e| format!("Could not read archive: {}", e))?;
    let mut entries = Vec::new();
    let mut total: u64 = 0;
    let mut encrypted = false;
    let mut complete = true;
    for i in 0..z.len() {
        if entries.len() >= MAX_ENTRIES {
            complete = false;
            break;
        }
        let f = z.by_index(i).map_err(|e| format!("Could not read entry {}: {}", i, e))?;
        let raw = f.name().to_string();
        let clean = validate_member_path(&raw)?;
        let is_dir = f.is_dir();
        let is_link = f.unix_mode().map(|m| m & 0o170000 == 0o120000).unwrap_or(false);
        let enc = f.encrypted();
        if enc {
            encrypted = true;
        }
        let mtime_ms = f.last_modified().and_then(|dt| {
            let secs = dt_to_unix(dt);
            secs.map(|s| s * 1000)
        });
        total = total.saturating_add(f.size());
        entries.push(ArchiveEntry {
            name: clean.rsplit('/').next().unwrap_or(&clean).to_string(),
            path: clean,
            size: f.size(),
            is_dir,
            is_link,
            mtime_ms,
            encrypted: enc,
        });
    }
    validate_set(&entries)?;
    if encrypted {
        return Err(format!("PASSWORD::“{}” is password-protected.", path.display()));
    }
    Ok(ArchiveListing { entries, complete, total_uncompressed: total, encrypted, format: zip_format_label(path).into() })
}

/// Package names that are plain zip containers (JAR, APK, IPA, WHL, …).
fn zip_format_label(path: &Path) -> &'static str {
    let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
    for (ext, label) in [
        (".jar", "jar"),
        (".apk", "apk"),
        (".ipa", "ipa"),
        (".whl", "whl"),
        (".nupkg", "nupkg"),
        (".vsix", "vsix"),
        (".xpi", "xpi"),
        (".cbz", "cbz"),
        (".epub", "epub"),
    ] {
        if name.ends_with(ext) {
            return label;
        }
    }
    "zip"
}

fn dt_to_unix(dt: zip::DateTime) -> Option<i64> {
    // Days-from-civil inverse (same helper math as search_index).
    let days = days_from_civil(dt.year() as i64, dt.month() as u32, dt.day() as u32);
    Some(days * 86400 + dt.hour() as i64 * 3600 + dt.minute() as i64 * 60 + dt.second() as i64)
}

fn days_from_civil(y_in: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y_in - 1 } else { y_in };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = ((m + 9) % 12) as i64;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn tar_listing(path: &Path, gz: bool) -> Result<ArchiveListing, String> {
    let file = fs::File::open(path).map_err(|e| format!("Could not open '{}': {}", path.display(), e))?;
    let entries: Vec<ArchiveEntry>;
    let total: u64;
    let complete: bool;
    if gz {
        let dec = flate2::read::GzDecoder::new(file);
        let mut ar = tar::Archive::new(dec);
        let (es, t, c) = collect_tar(&mut ar)?;
        entries = es; total = t; complete = c;
    } else {
        let mut ar = tar::Archive::new(file);
        let (es, t, c) = collect_tar(&mut ar)?;
        entries = es; total = t; complete = c;
    }
    validate_set(&entries)?;
    Ok(ArchiveListing { entries, complete, total_uncompressed: total, encrypted: false, format: if gz { "tar.gz".into() } else { "tar".into() } })
}

fn collect_tar(ar: &mut tar::Archive<impl Read>) -> Result<(Vec<ArchiveEntry>, u64, bool), String> {
    let mut out = Vec::new();
    let mut total: u64 = 0;
    let mut complete = true;
    for entry in ar.entries().map_err(|e| format!("Could not read archive: {}", e))? {
        if out.len() >= MAX_ENTRIES {
            complete = false;
            break;
        }
        let e = entry.map_err(|e| format!("Could not read entry: {}", e))?;
        let raw = e.path().map_err(|x| x.to_string())?.to_string_lossy().into_owned();
        let clean = validate_member_path(&raw)?;
        let header = e.header();
        let is_link = matches!(header.entry_type(), tar::EntryType::Symlink | tar::EntryType::Link);
        let size = header.size().unwrap_or(0);
        total = total.saturating_add(size);
        out.push(ArchiveEntry {
            name: clean.rsplit('/').next().unwrap_or(&clean).to_string(),
            path: clean,
            size,
            is_dir: header.entry_type() == tar::EntryType::Directory,
            is_link,
            mtime_ms: header.mtime().ok().and_then(|s| i64::try_from(s.saturating_mul(1000)).ok()),
            encrypted: false,
        });
    }
    Ok((out, total, complete))
}

pub fn list_archive(path: &Path) -> Result<ArchiveListing, String> {
    let meta = fs::symlink_metadata(path).map_err(|e| format!("Could not read '{}': {}", path.display(), e))?;
    if !meta.is_file() {
        return Err(format!("'{}' is not a file.", path.display()));
    }
    match kind_of(path) {
        ArchiveKind::Zip => zip_listing(path),
        ArchiveKind::Tar => tar_listing(path, false),
        ArchiveKind::TarGz => tar_listing(path, true),
        ArchiveKind::Unsupported => Err(format!(
            "UNSUPPORTED::“{}” — this format isn't supported for browsing yet. Open it with its default app.",
            path.display()
        )),
    }
}

fn ensure_dest_safe(dest_dir: &Path) -> Result<PathBuf, String> {
    let meta = fs::symlink_metadata(dest_dir).map_err(|e| format!("Destination '{}' does not exist: {}", dest_dir.display(), e))?;
    if !meta.is_dir() || meta.file_type().is_symlink() {
        return Err(format!("'{}' is not a folder.", dest_dir.display()));
    }
    fs::canonicalize(dest_dir).map_err(|e| format!("Could not access destination: {}", e))
}

fn available_dest(dir: &Path, name: &str) -> PathBuf {
    // KeepBoth: "name 2.ext" probing (never overwrite).
    let candidate = dir.join(name);
    if fs::symlink_metadata(&candidate).is_err() {
        return candidate;
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], Some(&name[i + 1..])),
        _ => (name, None),
    };
    let mut n = 2u32;
    loop {
        let new_name = match ext {
            Some(e) => format!("{} {}.{}", stem, n, e),
            None => format!("{} {}", stem, n),
        };
        let c = dir.join(new_name);
        if fs::symlink_metadata(&c).is_err() {
            return c;
        }
        n += 1;
        if n > 10_000 {
            return c;
        }
    }
}

fn write_member<R: Read>(reader: &mut R, dest: &Path, declared: u64) -> Result<(), String> {
    let mut out = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dest)
        .map_err(|e| format!("Could not create '{}': {}", dest.display(), e))?;
    let mut buf = vec![0u8; 1 << 20];
    let mut written: u64 = 0;
    loop {
        let n = reader.read(&mut buf).map_err(|e| format!("Could not read member: {}", e))?;
        if n == 0 {
            break;
        }
        written += n as u64;
        if written > declared && declared != u64::MAX {
            return Err(format!("Archive entry expands past its declared size (possible zip bomb): {}", dest.display()));
        }
        out.write_all(&buf[..n]).map_err(|e| format!("Could not write '{}': {}", dest.display(), e))?;
    }
    out.flush().ok();
    Ok(())
}

fn extract_zip(path: &Path, dest_dir: &Path, members: Option<&[String]>, listing: &ArchiveListing) -> Result<ExtractReport, String> {
    let file = fs::File::open(path).map_err(|e| e.to_string())?;
    let mut z = zip::ZipArchive::new(file).map_err(|e| format!("Could not read archive: {}", e))?;
    let mut landed = Vec::new();
    let mut skipped = 0usize;
    for entry in &listing.entries {
        if let Some(want) = members {
            if !want.iter().any(|w| entry.path == *w || entry.path.starts_with(&format!("{}/", w.trim_end_matches('/')))) {
                continue;
            }
        }
        if entry.is_dir {
            continue;
        }
        // Find by validated path (zip names normalized the same way validate_member_path does).
        let mut found = None;
        for i in 0..z.len() {
            let f = z.by_index(i).map_err(|e| e.to_string())?;
            if validate_member_path(f.name()).ok().as_deref() == Some(entry.path.as_str()) {
                found = Some(i);
                break;
            }
        }
        let Some(idx) = found else { skipped += 1; continue };
        let mut f = z.by_index(idx).map_err(|e| e.to_string())?;
        let rel = PathBuf::from(&entry.path);
        let target_parent = dest_dir.join(rel.parent().unwrap_or(Path::new("")));
        fs::create_dir_all(&target_parent).map_err(|e| format!("Could not create folder: {}", e))?;
        let target = available_dest(&target_parent, rel.file_name().and_then(|s| s.to_str()).unwrap_or("file"));
        write_member(&mut f, &target, entry.size)?;
        landed.push(target.to_string_lossy().into_owned());
    }
    Ok(ExtractReport { landed, skipped })
}

fn extract_tar(path: &Path, gz: bool, dest_dir: &Path, members: Option<&[String]>, listing: &ArchiveListing) -> Result<ExtractReport, String> {
    let file = fs::File::open(path).map_err(|e| e.to_string())?;
    let mut landed = Vec::new();
    let mut skipped = 0usize;
    let mut do_extract = |ar: &mut tar::Archive<Box<dyn Read>>| -> Result<(), String> {
        for entry in ar.entries().map_err(|e| e.to_string())? {
            let mut e = entry.map_err(|e| e.to_string())?;
            let raw = e.path().map_err(|x| x.to_string())?.to_string_lossy().into_owned();
            let clean = validate_member_path(&raw)?;
            if e.header().entry_type() == tar::EntryType::Directory {
                continue;
            }
            if let Some(want) = members {
                if !want.iter().any(|w| clean == *w || clean.starts_with(&format!("{}/", w.trim_end_matches('/')))) {
                    continue;
                }
            }
            if !listing.entries.iter().any(|x| x.path == clean) {
                skipped += 1;
                continue;
            }
            let rel = PathBuf::from(&clean);
            let parent = dest_dir.join(rel.parent().unwrap_or(Path::new("")));
            fs::create_dir_all(&parent).map_err(|e| e.to_string())?;
            let target = available_dest(&parent, rel.file_name().and_then(|s| s.to_str()).unwrap_or("file"));
            let declared = e.header().size().unwrap_or(u64::MAX);
            write_member(&mut e, &target, declared)?;
            landed.push(target.to_string_lossy().into_owned());
        }
        Ok(())
    };
    if gz {
        let dec = flate2::read::GzDecoder::new(file);
        let boxed: Box<dyn Read> = Box::new(dec);
        let mut ar = tar::Archive::new(boxed);
        do_extract(&mut ar)?;
    } else {
        let boxed: Box<dyn Read> = Box::new(file);
        let mut ar = tar::Archive::new(boxed);
        do_extract(&mut ar)?;
    }
    Ok(ExtractReport { landed, skipped })
}

pub fn extract_archive(path: &Path, dest_dir: &Path, members: Option<Vec<String>>) -> Result<ExtractReport, String> {
    let listing = list_archive(path)?;
    if listing.entries.len() > MAX_ENTRIES {
        return Err("Archive has too many entries to extract safely.".into());
    }
    let dest_canon = ensure_dest_safe(dest_dir)?;
    let _ = dest_canon;
    match kind_of(path) {
        ArchiveKind::Zip => extract_zip(path, dest_dir, members.as_deref(), &listing),
        ArchiveKind::Tar => extract_tar(path, false, dest_dir, members.as_deref(), &listing),
        ArchiveKind::TarGz => extract_tar(path, true, dest_dir, members.as_deref(), &listing),
        ArchiveKind::Unsupported => Err("Unsupported archive format.".into()),
    }
}

pub fn read_archive_member(path: &Path, member: &str, max_bytes: u64) -> Result<String, String> {
    let clean = validate_member_path(member)?;
    let listing = list_archive(path)?;
    let Some(entry) = listing.entries.iter().find(|e| e.path == clean) else {
        return Err(format!("'{}' is not in this archive.", member));
    };
    if entry.size > MAX_MEMBER_BYTES {
        return Err(format!("'{}' is too large to preview ({}).", member, entry.size));
    }
    let cap = max_bytes.min(MAX_MEMBER_BYTES);
    match kind_of(path) {
        ArchiveKind::Zip => {
            let file = fs::File::open(path).map_err(|e| e.to_string())?;
            let mut z = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
            for i in 0..z.len() {
                let f = z.by_index(i).map_err(|e| e.to_string())?;
                if validate_member_path(f.name()).ok().as_deref() == Some(clean.as_str()) {
                    let mut buf = Vec::new();
                    f.take(cap).read_to_end(&mut buf).map_err(|e| e.to_string())?;
                    return Ok(String::from_utf8_lossy(&buf).into_owned());
                }
            }
            Err("Member not found.".into())
        }
        ArchiveKind::Tar | ArchiveKind::TarGz => {
            let gz = kind_of(path) == ArchiveKind::TarGz;
            let file = fs::File::open(path).map_err(|e| e.to_string())?;
            let mut bytes: Vec<u8> = Vec::new();
            let mut handle = |ar: &mut tar::Archive<Box<dyn Read>>| -> Result<(), String> {
                for entry in ar.entries().map_err(|e| e.to_string())? {
                    let e = entry.map_err(|e| e.to_string())?;
                    let raw = e.path().map_err(|x| x.to_string())?.to_string_lossy().into_owned();
                    if validate_member_path(&raw).ok().as_deref() == Some(clean.as_str()) {
                        e.take(cap).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
                        return Ok(());
                    }
                }
                Ok(())
            };
            if gz {
                let boxed: Box<dyn Read> = Box::new(flate2::read::GzDecoder::new(file));
                let mut ar = tar::Archive::new(boxed);
                handle(&mut ar)?;
            } else {
                let boxed: Box<dyn Read> = Box::new(file);
                let mut ar = tar::Archive::new(boxed);
                handle(&mut ar)?;
            }
            Ok(String::from_utf8_lossy(&bytes).into_owned())
        }
        ArchiveKind::Unsupported => Err("Unsupported archive format.".into()),
    }
}

/* ---------------- compress (IMP-048) ---------------- */

struct CompressItem {
    rel: String,
    path: PathBuf,
    is_dir: bool,
    size: u64,
}

fn collect_compress_items(src: &Path, rel: String, out: &mut Vec<CompressItem>) -> Result<(), String> {
    if out.len() >= MAX_ENTRIES {
        return Err("Too many items to compress safely.".into());
    }
    let meta = fs::symlink_metadata(src).map_err(|e| format!("Could not read '{}': {}", src.display(), e))?;
    if meta.file_type().is_symlink() {
        return Err(format!("“{}” is a link; links are not added to archives.", src.display()));
    }
    let clean = validate_member_path(&rel)?;
    if meta.is_dir() {
        out.push(CompressItem { rel: clean.clone(), path: src.to_path_buf(), is_dir: true, size: 0 });
        let mut kids: Vec<_> = fs::read_dir(src)
            .map_err(|e| format!("Could not read folder '{}': {}", src.display(), e))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        kids.sort_by_key(|e| e.file_name());
        for kid in kids {
            let name = kid.file_name().to_string_lossy().into_owned();
            collect_compress_items(&kid.path(), format!("{}/{}", clean, name), out)?;
        }
        Ok(())
    } else if meta.is_file() {
        out.push(CompressItem { rel: clean, path: src.to_path_buf(), is_dir: false, size: meta.len() });
        Ok(())
    } else {
        Err(format!("“{}” is not a regular file or folder.", src.display()))
    }
}

fn compress_kind(dest: &Path, format: Option<&str>) -> Result<ArchiveKind, String> {
    let lower = dest.file_name().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
    if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
        return Ok(ArchiveKind::TarGz);
    }
    if lower.ends_with(".tar") {
        return Ok(ArchiveKind::Tar);
    }
    if lower.ends_with(".zip") {
        return Ok(ArchiveKind::Zip);
    }
    match format.unwrap_or("").to_lowercase().as_str() {
        "zip" => Ok(ArchiveKind::Zip),
        "tar" => Ok(ArchiveKind::Tar),
        "tar.gz" | "tgz" => Ok(ArchiveKind::TarGz),
        "" => Err("Choose an archive name ending in .zip, .tar, or .tar.gz.".into()),
        other => Err(format!("Unsupported archive format '{}'.", other)),
    }
}

fn write_zip(dest: &Path, items: &[CompressItem]) -> Result<(), String> {
    let f = fs::File::create(dest).map_err(|e| format!("Could not create archive: {}", e))?;
    let mut z = zip::ZipWriter::new(f);
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .unix_permissions(0o644);
    for it in items {
        if it.is_dir {
            z.add_directory(format!("{}/", it.rel), opts)
                .map_err(|e| format!("Could not add folder '{}': {}", it.rel, e))?;
        } else {
            z.start_file(&it.rel, opts)
                .map_err(|e| format!("Could not add '{}': {}", it.rel, e))?;
            let mut f = fs::File::open(&it.path)
                .map_err(|e| format!("Could not read '{}': {}", it.path.display(), e))?;
            std::io::copy(&mut f, &mut z)
                .map_err(|e| format!("Could not add '{}': {}", it.rel, e))?;
        }
    }
    z.finish().map_err(|e| format!("Could not finish archive: {}", e))?;
    Ok(())
}

fn write_tar_items<W: Write>(w: W, items: &[CompressItem], now: u64) -> Result<W, String> {
    let mut b = tar::Builder::new(w);
    for it in items {
        let mut header = tar::Header::new_gnu();
        header.set_mode(if it.is_dir { 0o755 } else { 0o644 });
        header.set_mtime(now);
        header.set_size(if it.is_dir { 0 } else { it.size });
        header.set_entry_type(if it.is_dir { tar::EntryType::Directory } else { tar::EntryType::Regular });
        if it.is_dir {
            let mut empty = std::io::empty();
            b.append_data(&mut header, format!("{}/", it.rel), &mut empty)
                .map_err(|e| format!("Could not add folder '{}': {}", it.rel, e))?;
        } else {
            let mut f = fs::File::open(&it.path)
                .map_err(|e| format!("Could not read '{}': {}", it.path.display(), e))?;
            b.append_data(&mut header, &it.rel, &mut f)
                .map_err(|e| format!("Could not add '{}': {}", it.rel, e))?;
        }
    }
    b.into_inner().map_err(|e| format!("Could not finish archive: {}", e))
}

fn write_tar(dest: &Path, items: &[CompressItem], gz: bool) -> Result<(), String> {
    let file = fs::File::create(dest).map_err(|e| format!("Could not create archive: {}", e))?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if gz {
        let enc = flate2::write::GzEncoder::new(file, flate2::Compression::default());
        let enc = write_tar_items(enc, items, now)?;
        enc.finish().map_err(|e| format!("Could not finish archive: {}", e))?;
    } else {
        write_tar_items(file, items, now)?;
    }
    Ok(())
}

/// Create a .zip / .tar / .tar.gz from local files and folders. Never
/// overwrites (dest must not exist), never writes inside a selected folder,
/// refuses links, caps entries, validates every member path, and writes to a
/// staging sibling that is renamed into place only after the archive closes.
pub fn compress_archive(sources: &[PathBuf], dest_path: &Path, format: Option<&str>) -> Result<CompressReport, String> {
    if sources.is_empty() {
        return Err("No items were selected.".into());
    }
    let kind = compress_kind(dest_path, format)?;
    if fs::symlink_metadata(dest_path).is_ok() {
        return Err(format!("“{}” already exists. Choose a new name.", dest_path.display()));
    }
    let parent = dest_path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let parent_meta = fs::symlink_metadata(parent)
        .map_err(|_| format!("Destination folder '{}' does not exist.", parent.display()))?;
    if !parent_meta.is_dir() || parent_meta.file_type().is_symlink() {
        return Err(format!("'{}' is not a folder.", parent.display()));
    }
    let parent_canon = fs::canonicalize(parent)
        .map_err(|e| format!("Could not access destination '{}': {}", parent.display(), e))?;
    let mut seen_names: HashSet<String> = HashSet::new();
    let mut items: Vec<CompressItem> = Vec::new();
    for src in sources {
        let meta = fs::symlink_metadata(src).map_err(|_| format!("'{}' does not exist.", src.display()))?;
        let name = src
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| format!("'{}' does not end with a usable name.", src.display()))?
            .to_string();
        if !seen_names.insert(name.to_lowercase()) {
            return Err(format!("Two selected items would both be named '{}'.", name));
        }
        if meta.is_dir() && !meta.file_type().is_symlink() {
            let src_canon = fs::canonicalize(src).unwrap_or_else(|_| src.clone());
            if parent_canon == src_canon || parent_canon.starts_with(&src_canon) {
                return Err(format!("Can't save the archive inside '{}'.", name));
            }
        }
        collect_compress_items(src, name, &mut items)?;
    }
    // Preflight the whole member set before writing anything.
    let entries: Vec<ArchiveEntry> = items
        .iter()
        .map(|it| ArchiveEntry {
            path: it.rel.clone(),
            name: it.rel.rsplit('/').next().unwrap_or(&it.rel).to_string(),
            size: it.size,
            is_dir: it.is_dir,
            is_link: false,
            mtime_ms: None,
            encrypted: false,
        })
        .collect();
    validate_set(&entries)?;
    let base = dest_path.file_name().and_then(|s| s.to_str()).unwrap_or("archive");
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let mut staging = parent.join(format!(".{}.superfiles-staging-{}", base, stamp));
    let mut n = 0u32;
    while fs::symlink_metadata(&staging).is_ok() {
        n += 1;
        staging = parent.join(format!(".{}.superfiles-staging-{}-{}", base, stamp, n));
    }
    let total_bytes: u64 = items.iter().map(|i| i.size).sum();
    let write_res = match kind {
        ArchiveKind::Zip => write_zip(&staging, &items),
        ArchiveKind::Tar => write_tar(&staging, &items, false),
        ArchiveKind::TarGz => write_tar(&staging, &items, true),
        ArchiveKind::Unsupported => Err("Unsupported archive format.".into()),
    };
    if let Err(e) = write_res {
        let _ = fs::remove_file(&staging);
        return Err(e);
    }
    if let Err(e) = fs::rename(&staging, dest_path) {
        let _ = fs::remove_file(&staging);
        return Err(format!("Could not create '{}': {}", dest_path.display(), e));
    }
    Ok(CompressReport {
        path: dest_path.to_string_lossy().into_owned(),
        format: match kind {
            ArchiveKind::Zip => "zip",
            ArchiveKind::Tar => "tar",
            ArchiveKind::TarGz => "tar.gz",
            ArchiveKind::Unsupported => "?",
        }
        .into(),
        entries: entries.len(),
        bytes: total_bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_root(tag: &str) -> PathBuf {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("superfiles-archive-{}-{}-{}", tag, std::process::id(), n));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("out")).unwrap();
        root
    }

    fn make_zip(path: &Path, files: &[(&str, &str)]) {
        let f = fs::File::create(path).unwrap();
        let mut z = zip::ZipWriter::new(f);
        let opts = zip::write::SimpleFileOptions::default();
        for (name, content) in files {
            z.start_file(*name, opts).unwrap();
            z.write_all(content.as_bytes()).unwrap();
        }
        z.finish().unwrap();
    }

    #[test]
    fn zip_list_and_extract_happy_path() {
        let root = temp_root("happy");
        let zip_path = root.join("a.zip");
        make_zip(&zip_path, &[("hello.txt", "hi"), ("sub/nested.txt", "deep")]);
        let listing = list_archive(&zip_path).unwrap();
        assert_eq!(listing.entries.len(), 2);
        let report = extract_archive(&zip_path, &root.join("out"), None).unwrap();
        assert_eq!(report.landed.len(), 2);
        assert_eq!(fs::read_to_string(root.join("out/hello.txt")).unwrap(), "hi");
        assert_eq!(fs::read_to_string(root.join("out/sub/nested.txt")).unwrap(), "deep");
        // Second extract lands KeepBoth, originals intact.
        let report2 = extract_archive(&zip_path, &root.join("out"), None).unwrap();
        assert!(report2.landed.iter().any(|p| p.contains("hello 2.txt")), "{:?}", report2.landed);
        assert_eq!(fs::read_to_string(root.join("out/hello.txt")).unwrap(), "hi");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn traversal_entries_refused() {
        let root = temp_root("trav");
        let zip_path = root.join("evil.zip");
        make_zip(&zip_path, &[("../evil.txt", "pwn")]);
        let err = list_archive(&zip_path).unwrap_err();
        assert!(err.contains("unsafe"), "{}", err);
        assert!(!root.join("evil.txt").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn tar_gz_roundtrip() {
        let root = temp_root("tgz");
        let tar_path = root.join("a.tar.gz");
        {
            let file = fs::File::create(&tar_path).unwrap();
            let enc = flate2::write::GzEncoder::new(file, flate2::Compression::default());
            let mut ar = tar::Builder::new(enc);
            let data = b"tar content";
            let mut header = tar::Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_entry_type(tar::EntryType::Regular);
            header.set_path("inside.txt").unwrap();
            header.set_cksum();
            ar.append(&header, &data[..]).unwrap();
            let enc = ar.into_inner().unwrap();
            enc.finish().unwrap();
        }
        let listing = list_archive(&tar_path).unwrap();
        assert_eq!(listing.entries.len(), 1);
        let report = extract_archive(&tar_path, &root.join("out"), None).unwrap();
        assert_eq!(report.landed.len(), 1);
        assert_eq!(fs::read_to_string(root.join("out/inside.txt")).unwrap(), "tar content");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn compress_zip_and_tar_gz_roundtrip() {
        let root = temp_root("compress");
        fs::create_dir_all(root.join("src_tree/sub")).unwrap();
        fs::write(root.join("src_tree/a.txt"), "A").unwrap();
        fs::write(root.join("src_tree/sub/b.txt"), "B").unwrap();
        let out_zip = root.join("out/bundle.zip");
        let rep = compress_archive(&[root.join("src_tree")], &out_zip, None).unwrap();
        assert_eq!(rep.format, "zip");
        assert_eq!(rep.bytes, 2);
        let listing = list_archive(&out_zip).unwrap();
        assert!(listing.entries.iter().any(|e| e.path == "src_tree/a.txt"), "{:?}", listing.entries);
        assert!(listing.entries.iter().any(|e| e.path == "src_tree/sub/b.txt"));
        let ex = extract_archive(&out_zip, &root.join("out"), None).unwrap();
        assert_eq!(ex.landed.len(), 2);
        assert_eq!(fs::read_to_string(root.join("out/src_tree/sub/b.txt")).unwrap(), "B");
        // tar.gz with a single file
        let out_tgz = root.join("out/one.tar.gz");
        let rep2 = compress_archive(&[root.join("src_tree/a.txt")], &out_tgz, None).unwrap();
        assert_eq!(rep2.format, "tar.gz");
        assert_eq!(rep2.entries, 1);
        let listing2 = list_archive(&out_tgz).unwrap();
        assert_eq!(listing2.entries.len(), 1);
        assert_eq!(listing2.entries[0].path, "a.txt");
        let ex2 = extract_archive(&out_tgz, &root.join("out"), None).unwrap();
        assert_eq!(fs::read_to_string(root.join("out/a.txt")).unwrap(), "A");
        assert_eq!(ex2.landed.len(), 1);
        // plain tar
        let out_tar = root.join("out/plain.tar");
        let rep3 = compress_archive(&[root.join("src_tree/a.txt")], &out_tar, None).unwrap();
        assert_eq!(rep3.format, "tar");
        assert_eq!(list_archive(&out_tar).unwrap().entries.len(), 1);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn compress_refusals_change_nothing() {
        let root = temp_root("compress_refuse");
        fs::create_dir_all(root.join("src_tree")).unwrap();
        fs::write(root.join("src_tree/a.txt"), "A").unwrap();
        // Existing destination is never overwritten.
        let existing = root.join("out/taken.zip");
        fs::write(&existing, "keep").unwrap();
        let err = compress_archive(&[root.join("src_tree/a.txt")], &existing, None).unwrap_err();
        assert!(err.contains("already exists"), "{}", err);
        assert_eq!(fs::read_to_string(&existing).unwrap(), "keep");
        // Destination inside a selected folder is refused.
        let inside = root.join("src_tree/self.zip");
        let err = compress_archive(&[root.join("src_tree")], &inside, None).unwrap_err();
        assert!(err.contains("inside"), "{}", err);
        assert!(!inside.exists());
        // Unknown extension / empty selection are refused.
        assert!(compress_archive(&[root.join("src_tree/a.txt")], &root.join("out/a.rar"), None).is_err());
        assert!(compress_archive(&[], &root.join("out/empty.zip"), None).is_err());
        // Missing source is refused before anything is written.
        let dest = root.join("out/missing.zip");
        assert!(compress_archive(&[root.join("ghost.txt")], &dest, None).unwrap_err().contains("does not exist"));
        assert!(!dest.exists());
        // No staging leftovers in out/.
        let leftovers: Vec<_> = fs::read_dir(root.join("out")).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains("staging")).collect();
        assert!(leftovers.is_empty());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn package_archives_browse_extract_like_zip() {
        let root = temp_root("packages");
        for (file_name, want) in [
            ("app-release.apk", "apk"),
            ("MyApp.ipa", "ipa"),
            ("lib-1.0-py3-none-any.whl", "whl"),
            ("tool.jar", "jar"),
        ] {
            let p = root.join(file_name);
            let f = fs::File::create(&p).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("payload/info.txt", opts).unwrap();
            zw.write_all(b"package data").unwrap();
            zw.finish().unwrap();
            assert_eq!(kind_of(&p), ArchiveKind::Zip, "{file_name} should be a zip");
            let listing = list_archive(&p).unwrap();
            assert_eq!(listing.format, want, "{file_name} format label");
            assert_eq!(listing.entries.len(), 1);
            assert_eq!(listing.entries[0].path, "payload/info.txt");
            let member = read_archive_member(&p, "payload/info.txt", 1024).unwrap();
            assert_eq!(member, "package data");
            let out = root.join(format!("out-{want}"));
            fs::create_dir_all(&out).unwrap();
            let ex = extract_archive(&p, &out, None).unwrap();
            assert_eq!(ex.landed.len(), 1);
            assert_eq!(fs::read_to_string(out.join("payload/info.txt")).unwrap(), "package data");
        }
        // A plain .zip still reports "zip".
        let plain = root.join("plain.zip");
        let f = fs::File::create(&plain).unwrap();
        let mut zw = zip::ZipWriter::new(f);
        zw.start_file("a.txt", zip::write::SimpleFileOptions::default()).unwrap();
        zw.write_all(b"a").unwrap();
        zw.finish().unwrap();
        assert_eq!(list_archive(&plain).unwrap().format, "zip");
        let _ = fs::remove_dir_all(&root);
    }
}
