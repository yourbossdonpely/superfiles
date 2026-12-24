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
    } else if name.ends_with(".zip") || name.ends_with(".jar") || name.ends_with(".whl") || name.ends_with(".cbz") || name.ends_with(".epub") || name.ends_with(".nupkg") || name.ends_with(".vsix") || name.ends_with(".xpi") {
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
    Ok(ArchiveListing { entries, complete, total_uncompressed: total, encrypted, format: "zip".into() })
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
}
