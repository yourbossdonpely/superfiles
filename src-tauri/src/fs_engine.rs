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

//! Pure-Rust filesystem operations for Super Files by Don PELY.
//!
//! Everything here is standard-library only (plus serde derives for the
//! data structs). Symlinks are never followed: metadata always comes from
//! `symlink_metadata`, so a symlink to a folder is reported as a symlink,
//! not as a folder, and walks never descend through one.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// Format a byte count the way the UI does (also used for search filter chips).
pub fn format_bytes_pub(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{} bytes", bytes);
    }
    let units = ["KB", "MB", "GB", "TB", "PB"];
    let mut v = bytes as f64;
    let mut i = 0usize;
    while v >= 1024.0 && i < units.len() {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{} bytes", bytes)
    } else {
        let s = format!("{:.1}", v);
        let s = s.trim_end_matches(".0");
        format!("{} {}", s, units[i - 1])
    }
}

/// One filesystem entry, as shown in a folder listing or search result.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub is_symlink: bool,
    pub size: Option<u64>,
    pub modified_ms: Option<i128>,
    pub extension: Option<String>,
    #[serde(default)]
    pub created_ms: Option<i128>,
    #[serde(default)]
    pub child_count: Option<u64>,
    #[serde(default)]
    pub width: Option<u32>,
    #[serde(default)]
    pub height: Option<u32>,
}

/// Build an [`Entry`] for `path` without following symlinks.
pub fn entry_for(path: &Path) -> Result<Entry, String> {
    let metadata = fs::symlink_metadata(path)
        .map_err(|e| format!("Could not read '{}': {}", path.display(), e))?;

    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| path.to_string_lossy().into_owned());

    let is_dir = metadata.is_dir();

    let to_ms = |t: std::time::SystemTime| match t.duration_since(UNIX_EPOCH) {
        Ok(d) => Some(d.as_millis() as i128),
        Err(e) => Some(-(e.duration().as_millis() as i128)),
    };
    let modified_ms = metadata.modified().ok().and_then(to_ms);
    let created_ms = metadata.created().ok().and_then(to_ms);

    let child_count = if is_dir {
        fs::read_dir(path).ok().map(|mut rd| rd.by_ref().count() as u64)
    } else {
        None
    };

    let (width, height) = if !is_dir { image_dimensions(path) } else { (None, None) };

    Ok(Entry {
        name,
        path: path.to_string_lossy().into_owned(),
        is_dir,
        is_symlink: metadata.file_type().is_symlink(),
        size: if is_dir { None } else { Some(metadata.len()) },
        modified_ms,
        extension: path.extension().map(|e| e.to_string_lossy().into_owned()),
        created_ms,
        child_count,
        width,
        height,
    })
}

/// Read pixel dimensions for common image formats without decoding them.
/// Returns (None, None) for anything unrecognized (e.g. HEIC, TIFF).
fn image_dimensions(path: &Path) -> (Option<u32>, Option<u32>) {
    use std::io::Read;
    let mut buf = [0u8; 32];
    let mut f = match fs::File::open(path) {
        Ok(f) => f,
        Err(_) => return (None, None),
    };
    if f.read_exact(&mut buf).is_err() {
        return (None, None);
    }
    let be32 = |b: &[u8]| u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
    let le32 = |b: &[u8]| u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    if buf.starts_with(b"\x89PNG\r\n\x1a\n") {
        return (Some(be32(&buf[16..20])), Some(be32(&buf[20..24])));
    }
    if buf.starts_with(b"GIF8") {
        let w = u16::from_le_bytes([buf[6], buf[7]]) as u32;
        let h = u16::from_le_bytes([buf[8], buf[9]]) as u32;
        return (Some(w), Some(h));
    }
    if buf.starts_with(b"\xff\xd8") {
        // JPEG: walk segments looking for a Start-Of-Frame marker.
        let mut data = Vec::new();
        let _ = f.read_to_end(&mut data);
        {
            let mut i = 2usize;
            while i + 9 < data.len() {
                if data[i] != 0xFF {
                    break;
                }
                let marker = data[i + 1];
                let len = u16::from_be_bytes([data[i + 2], data[i + 3]]) as usize;
                if matches!(marker, 0xC0 | 0xC1 | 0xC2 | 0xC3 | 0xC5 | 0xC6 | 0xC7 | 0xC9 | 0xCA | 0xCB | 0xCD | 0xCE | 0xCF) {
                    let h = u16::from_be_bytes([data[i + 5], data[i + 6]]) as u32;
                    let w = u16::from_be_bytes([data[i + 7], data[i + 8]]) as u32;
                    return (Some(w), Some(h));
                }
                if len < 2 {
                    break;
                }
                i += 2 + len;
            }
            let _ = &mut data;
        }
        return (None, None);
    }
    if &buf[0..4] == b"RIFF" && &buf[8..12] == b"WEBP" {
        // VP8X carries canvas size; plain lossy/lossless need bit parsing (skipped).
        if &buf[12..16] == b"VP8X" && buf.len() >= 30 {
            let w = 1 + (buf[24] as u32 | (buf[25] as u32) << 8 | (buf[26] as u32) << 16);
            let h = 1 + (buf[27] as u32 | (buf[28] as u32) << 8 | (buf[29] as u32) << 16);
            return (Some(w), Some(h));
        }
        return (None, None);
    }
    let _ = le32;
    (None, None)
}

/// List the contents of the folder at `path`.
///
/// Folders come first, then entries are ordered by name ignoring case.
/// Entries whose name starts with `.` are skipped unless `include_hidden`
/// is true. Returns an error if `path` is not a folder.
pub fn list_dir(path: &Path, include_hidden: bool) -> Result<Vec<Entry>, String> {
    let metadata = fs::symlink_metadata(path)
        .map_err(|e| format!("Could not read folder '{}': {}", path.display(), e))?;
    if !metadata.is_dir() {
        return Err(format!("'{}' is not a folder.", path.display()));
    }

    let reader = fs::read_dir(path)
        .map_err(|e| format!("Could not read folder '{}': {}", path.display(), e))?;

    let mut entries = Vec::new();
    for item in reader {
        let dir_entry = match item {
            Ok(e) => e,
            Err(_) => continue,
        };
        let entry = match entry_for(&dir_entry.path()) {
            Ok(e) => e,
            Err(_) => continue,
        };
        if !include_hidden && entry.name.starts_with('.') {
            continue;
        }
        entries.push(entry);
    }

    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.name.cmp(&b.name))
    });

    Ok(entries)
}

/// Totals for a folder tree. `complete` is false when the walk stopped
/// early (entry cap reached) or part of the tree could not be read.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DirSize {
    pub size: u64,
    pub files: u64,
    pub entries: u64,
    pub complete: bool,
}

/// Sum the sizes of all regular files under `path`, without following
/// symlinks. Stops with `complete == false` once `max_entries` entries
/// have been visited; unreadable subfolders are skipped and also make
/// the result incomplete.
pub fn dir_size(path: &Path, max_entries: u64) -> DirSize {
    let mut result = DirSize {
        size: 0,
        files: 0,
        entries: 0,
        complete: true,
    };

    let root_meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(_) => {
            result.complete = false;
            return result;
        }
    };

    if !root_meta.is_dir() {
        if max_entries == 0 {
            result.complete = false;
            return result;
        }
        result.entries = 1;
        if root_meta.file_type().is_file() {
            result.files = 1;
            result.size = root_meta.len();
        }
        return result;
    }

    let mut stack: Vec<PathBuf> = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let reader = match fs::read_dir(&dir) {
            Ok(r) => r,
            Err(_) => {
                result.complete = false;
                continue;
            }
        };
        for item in reader {
            if result.entries >= max_entries {
                result.complete = false;
                return result;
            }
            let dir_entry = match item {
                Ok(e) => e,
                Err(_) => {
                    result.complete = false;
                    continue;
                }
            };
            result.entries += 1;
            let entry_path = dir_entry.path();
            let metadata = match fs::symlink_metadata(&entry_path) {
                Ok(m) => m,
                Err(_) => {
                    result.complete = false;
                    continue;
                }
            };
            if metadata.file_type().is_symlink() {
                continue;
            } else if metadata.is_dir() {
                stack.push(entry_path);
            } else if metadata.file_type().is_file() {
                result.files += 1;
                result.size = result.size.saturating_add(metadata.len());
            }
        }
    }

    result
}

/// Folder names whose contents are never searched.
const SEARCH_SKIP_DIRS: [&str; 4] = [".git", "node_modules", "target", ".cache"];

/// Find entries under `root` whose name contains `query`, ignoring case.
/// Symlinks are not followed, and folders named `.git`, `node_modules`,
/// `target`, or `.cache` are skipped entirely. Errors reading subfolders
/// are skipped; an error reading `root` itself is returned. Results are
/// sorted by depth (nearest `root` first), then by lowercase name, and
/// capped at `limit` entries.
pub fn search_names(root: &Path, query: &str, limit: usize) -> Result<Vec<Entry>, String> {
    let metadata = fs::symlink_metadata(root)
        .map_err(|e| format!("Could not read folder '{}': {}", root.display(), e))?;
    if !metadata.is_dir() {
        return Err(format!("'{}' is not a folder.", root.display()));
    }
    if limit == 0 || query.is_empty() {
        return Ok(Vec::new());
    }

    let needle = query.to_lowercase();
    let mut matches: Vec<(usize, Entry)> = Vec::new();
    // Each stack item is (folder, depth of that folder below root).
    let mut stack: Vec<(PathBuf, usize)> = vec![(root.to_path_buf(), 0)];

    while let Some((dir, depth)) = stack.pop() {
        let reader = match fs::read_dir(&dir) {
            Ok(r) => r,
            Err(e) => {
                if depth == 0 {
                    return Err(format!("Could not read folder '{}': {}", dir.display(), e));
                }
                continue;
            }
        };
        for item in reader {
            let dir_entry = match item {
                Ok(e) => e,
                Err(_) => continue,
            };
            let entry_path = dir_entry.path();
            let entry = match entry_for(&entry_path) {
                Ok(e) => e,
                Err(_) => continue,
            };
            if entry.is_dir && SEARCH_SKIP_DIRS.contains(&entry.name.to_lowercase().as_str()) {
                continue;
            }
            let child_depth = depth + 1;
            if entry.name.to_lowercase().contains(&needle) {
                matches.push((child_depth, entry.clone()));
            }
            if entry.is_dir {
                stack.push((entry_path, child_depth));
            }
        }
    }

    matches.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| a.1.name.to_lowercase().cmp(&b.1.name.to_lowercase()))
            .then_with(|| a.1.name.cmp(&b.1.name))
    });
    matches.truncate(limit);
    Ok(matches.into_iter().map(|(_, entry)| entry).collect())
}

/// Error if anything (including a broken symlink) already exists at `path`.
fn ensure_not_exists(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(_) => Err(format!("'{}' already exists.", path.display())),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("Could not check '{}': {}", path.display(), e)),
    }
}

/// Error if `path` has no parent folder, a missing parent, or a parent
/// that is not a folder. An empty parent (a bare relative name) means the
/// current folder, which always exists.
fn ensure_parent_exists(path: &Path) -> Result<(), String> {
    let parent = match path.parent() {
        Some(p) => p,
        None => {
            return Err(format!(
                "'{}' does not have a parent folder.",
                path.display()
            ))
        }
    };
    if parent.as_os_str().is_empty() {
        return Ok(());
    }
    match fs::metadata(parent) {
        Ok(m) if m.is_dir() => Ok(()),
        Ok(_) => Err(format!("Parent '{}' is not a folder.", parent.display())),
        Err(e) if e.kind() == ErrorKind::NotFound => Err(format!(
            "Parent folder '{}' does not exist.",
            parent.display()
        )),
        Err(e) => Err(format!(
            "Could not access parent folder '{}': {}",
            parent.display(),
            e
        )),
    }
}

/// Validate the final component of `path` as a usable single file name.
fn validate_path_file_name(path: &Path) -> Result<(), String> {
    match path.file_name().and_then(|s| s.to_str()) {
        Some(name) => validate_new_name(name),
        None => Err(format!(
            "'{}' does not end with a usable file name.",
            path.display()
        )),
    }
}

/// Create a single new folder at `path`. Refuses if anything already
/// exists there; the parent folder must already exist.
pub fn create_dir(path: &Path) -> Result<Entry, String> {
    validate_path_file_name(path)?;
    ensure_not_exists(path)?;
    ensure_parent_exists(path)?;
    fs::create_dir(path).map_err(|e| {
        if e.kind() == ErrorKind::AlreadyExists {
            format!("'{}' already exists.", path.display())
        } else {
            format!("Could not create folder '{}': {}", path.display(), e)
        }
    })?;
    entry_for(path)
}

/// Create a new empty file at `path`, exclusively. Refuses if anything
/// already exists there.
pub fn create_file(path: &Path) -> Result<Entry, String> {
    validate_path_file_name(path)?;
    ensure_not_exists(path)?;
    ensure_parent_exists(path)?;
    let file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| {
            if e.kind() == ErrorKind::AlreadyExists {
                format!("'{}' already exists.", path.display())
            } else {
                format!("Could not create file '{}': {}", path.display(), e)
            }
        })?;
    drop(file);
    entry_for(path)
}

/// Create a folder named `name` inside `dir`. `name` must be a single
/// valid file name (no separators) — the UI passes the raw user-typed name.
pub fn create_dir_in(dir: &Path, name: &str) -> Result<Entry, String> {
    validate_new_name(name)?;
    create_dir(&dir.join(name))
}

/// Create an empty file named `name` inside `dir`, exclusively.
pub fn create_file_in(dir: &Path, name: &str) -> Result<Entry, String> {
    validate_new_name(name)?;
    create_file(&dir.join(name))
}

/// Check that `new_name` is a single, usable file name.
pub fn validate_new_name(new_name: &str) -> Result<(), String> {
    if new_name.is_empty() {
        return Err("New name cannot be empty.".to_string());
    }
    if new_name == "." || new_name == ".." {
        return Err("New name cannot be '.' or '..'.".to_string());
    }
    if new_name.ends_with('.') || new_name.ends_with(' ') {
        return Err("New name cannot end with a period or a space.".to_string());
    }
    const BAD_CHARS: [char; 10] = ['/', '\\', '\0', '<', '>', ':', '"', '|', '?', '*'];
    if new_name.chars().any(|c| BAD_CHARS.contains(&c)) {
        return Err(
            "New name contains a character that is not allowed in a file name.".to_string(),
        );
    }
    let stem = new_name.split('.').next().unwrap_or("");
    let upper = stem.to_uppercase();
    let reserved = matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    );
    if reserved {
        return Err(format!(
            "'{}' is a reserved name and cannot be used.",
            new_name
        ));
    }
    Ok(())
}

pub(crate) fn unique_temp_sibling(dir: &Path) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    loop {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let candidate = dir.join(format!(
            ".superfiles-rename-tmp-{}-{}-{}",
            std::process::id(),
            nanos,
            n
        ));
        if fs::symlink_metadata(&candidate).is_err() {
            return candidate;
        }
    }
}

/// Rename `old` to `new_name` within the same folder. `new_name` must be
/// a single valid file name, and the target must not already exist
/// (a case-only rename of the same file is allowed): renaming never
/// overwrites anything else.
pub fn rename_path(old: &Path, new_name: &str) -> Result<Entry, String> {
    validate_new_name(new_name)?;

    fs::symlink_metadata(old).map_err(|e| {
        if e.kind() == ErrorKind::NotFound {
            format!("'{}' does not exist.", old.display())
        } else {
            format!("Could not access '{}': {}", old.display(), e)
        }
    })?;

    let parent = match old.parent() {
        Some(p) => p,
        None => {
            return Err(format!(
                "Cannot rename '{}' because it has no parent folder.",
                old.display()
            ))
        }
    };
    let new_path = parent.join(new_name);

    // Exact same name: nothing to do.
    if old.file_name().and_then(|s| s.to_str()) == Some(new_name) {
        return entry_for(old);
    }

    match fs::symlink_metadata(&new_path) {
        Ok(_) => {
            // Something is at the target. On a case-insensitive filesystem that
            // "something" may be the file itself (case-only rename) — detect that
            // by canonical identity and go via a temporary name. Anything else
            // is a genuine conflict and is refused.
            let same_file = matches!(
                (fs::canonicalize(old), fs::canonicalize(&new_path)),
                (Ok(a), Ok(b)) if a == b
            );
            if !same_file {
                return Err(format!("'{}' already exists.", new_path.display()));
            }
            let tmp = unique_temp_sibling(parent);
            fs::rename(old, &tmp).map_err(|e| {
                format!(
                    "Could not rename '{}' to '{}': {}",
                    old.display(),
                    new_path.display(),
                    e
                )
            })?;
            if let Err(e) = fs::rename(&tmp, &new_path) {
                let _ = fs::rename(&tmp, old); // best-effort rollback
                return Err(format!(
                    "Could not rename '{}' to '{}': {}",
                    old.display(),
                    new_path.display(),
                    e
                ));
            }
        }
        Err(e) if e.kind() == ErrorKind::NotFound => {
            fs::rename(old, &new_path).map_err(|e| {
                format!(
                    "Could not rename '{}' to '{}': {}",
                    old.display(),
                    new_path.display(),
                    e
                )
            })?;
        }
        Err(e) => {
            return Err(format!(
                "Could not access '{}': {}",
                new_path.display(),
                e
            ))
        }
    }
    entry_for(&new_path)
}

/// Plan moving `paths` to the trash, returning the set to actually move.
///
/// Exact duplicates are removed, and any path nested under another
/// selected path is dropped (its ancestor handles it). The result is
/// sorted deepest-first. Refuses an empty list, a filesystem root, or a
/// path that does not exist.
pub fn plan_trash(paths: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
    if paths.is_empty() {
        return Err("No paths were selected.".to_string());
    }

    for path in paths {
        if path.as_os_str().is_empty() {
            return Err("A selected path is empty.".to_string());
        }
        if path.parent().is_none() {
            return Err(format!(
                "Cannot move the root path '{}' to the trash.",
                path.display()
            ));
        }
        match fs::symlink_metadata(path) {
            Ok(_) => {}
            Err(e) if e.kind() == ErrorKind::NotFound => {
                return Err(format!("Path does not exist: '{}'.", path.display()))
            }
            Err(e) => return Err(format!("Could not access '{}': {}", path.display(), e)),
        }
    }

    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut deduped: Vec<PathBuf> = Vec::new();
    for path in paths {
        if seen.insert(path.clone()) {
            deduped.push(path.clone());
        }
    }

    let mut selected: Vec<PathBuf> = Vec::new();
    for candidate in &deduped {
        let nested = deduped
            .iter()
            .any(|other| other != candidate && candidate.starts_with(other));
        if !nested {
            selected.push(candidate.clone());
        }
    }

    selected.sort_by(|a, b| b.components().count().cmp(&a.components().count()));
    Ok(selected)
}

/// Whether `a` and `b` live on the same volume (drag-and-drop default: move
/// within a volume, copy across). Never fails: anything unreadable reports
/// "different volume" so the caller falls back to copying (safe default).
pub fn same_volume(a: &Path, b: &Path) -> bool {
    volume_id(a).zip(volume_id(b)).map(|(x, y)| x == y).unwrap_or(false)
}

#[cfg(unix)]
fn volume_id(p: &Path) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    // Follow links: the volume that holds the target is what a move needs.
    fs::metadata(p).map(|m| m.dev()).ok()
}

#[cfg(windows)]
fn volume_id(p: &Path) -> Option<u64> {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    // Drive letter (or UNC host+share) identifies the volume for everyday
    // layouts. Mounted volumes under an NTFS folder share their drive letter
    // and will read as same-volume: the transfer engine moves by
    // copy-then-remove-original, so the worst case is a slower move, never a
    // lost file.
    let canon = fs::canonicalize(p).ok()?;
    let s = canon.to_string_lossy().to_uppercase();
    let s = s.strip_prefix(r"\\?\").unwrap_or(&s);
    let key = if let Some(rest) = s.strip_prefix(r"UNC\") {
        // \\?\UNC\host\share\... -> host\share
        let mut parts = rest.split('\\');
        format!("UNC\\{}\\{}", parts.next().unwrap_or(""), parts.next().unwrap_or(""))
    } else {
        // C:\... -> C:
        s.chars().take(2).collect()
    };
    let mut h = DefaultHasher::new();
    key.hash(&mut h);
    Some(h.finish())
}

#[cfg(not(any(unix, windows)))]
fn volume_id(_p: &Path) -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_root(test_name: &str) -> PathBuf {
        let n = TEST_COUNTER.fetch_add(1, Ordering::SeqCst);
        let mut root = std::env::temp_dir();
        root.push(format!(
            "superfiles-fs-engine-{}-{}-{}",
            test_name,
            std::process::id(),
            n
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("create temp test dir");
        root
    }

    fn cleanup(root: &Path) {
        let _ = fs::remove_dir_all(root);
    }

    fn write_file(path: &Path, contents: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent dirs");
        }
        fs::write(path, contents).expect("write test file");
    }

    fn names(entries: &[Entry]) -> Vec<&str> {
        entries.iter().map(|e| e.name.as_str()).collect()
    }

    #[test]
    fn list_dir_folders_first_and_hidden_handling() {
        let root = temp_root("list_dir");
        fs::create_dir(root.join("zebra")).unwrap();
        fs::create_dir(root.join("alpha_dir")).unwrap();
        fs::create_dir(root.join(".hidden_dir")).unwrap();
        write_file(&root.join("beta.txt"), "b");
        write_file(&root.join("Cherry.txt"), "c");
        write_file(&root.join(".hidden_file"), "h");

        let visible = list_dir(&root, false).unwrap();
        assert_eq!(
            names(&visible),
            vec!["alpha_dir", "zebra", "beta.txt", "Cherry.txt"]
        );
        assert!(visible[0].is_dir);
        assert!(visible[1].is_dir);
        assert!(!visible[2].is_dir);
        assert_eq!(visible[2].size, Some(1));
        assert_eq!(visible[2].extension.as_deref(), Some("txt"));

        let with_hidden = list_dir(&root, true).unwrap();
        assert_eq!(
            names(&with_hidden),
            vec![
                ".hidden_dir",
                "alpha_dir",
                "zebra",
                ".hidden_file",
                "beta.txt",
                "Cherry.txt",
            ]
        );

        assert!(list_dir(&root.join("beta.txt"), false).is_err());
        assert!(list_dir(&root.join("missing"), false).is_err());

        cleanup(&root);
    }

    #[test]
    fn dir_size_sums_nested_files_and_does_not_follow_symlink_to_dir() {
        let root = temp_root("dir_size");
        write_file(&root.join("a.txt"), "12345");
        write_file(&root.join("sub").join("b.txt"), "123");
        write_file(&root.join("sub").join("deeper").join("c.bin"), "1234567890");

        let size = dir_size(&root, 1000);
        assert!(size.complete);
        assert_eq!(size.size, 18);
        assert_eq!(size.files, 3);
        assert_eq!(size.entries, 5);

        let limited = dir_size(&root, 2);
        assert!(!limited.complete);
        assert!(limited.entries <= 2);

        let missing = dir_size(&root.join("missing"), 1000);
        assert!(!missing.complete);
        assert_eq!(missing.files, 0);
        assert_eq!(missing.size, 0);

        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("sub"), root.join("link_to_sub"))
                .expect("create symlink to dir");
            let with_link = dir_size(&root, 1000);
            assert!(with_link.complete);
            assert_eq!(with_link.size, 18);
            assert_eq!(with_link.files, 3);
            assert_eq!(with_link.entries, 6);
        }

        cleanup(&root);
    }

    #[test]
    fn search_names_finds_matches_skips_node_modules_and_respects_limit() {
        let root = temp_root("search_names");
        write_file(&root.join("report_alpha.txt"), "a");
        write_file(&root.join("sub").join("report_beta.txt"), "b");
        write_file(&root.join("sub").join("deep").join("report_gamma.txt"), "g");
        write_file(&root.join("node_modules").join("report_secret.txt"), "s");
        write_file(&root.join(".git").join("report_git.txt"), "g");
        write_file(&root.join("other.txt"), "o");

        let found = search_names(&root, "REPORT", 100).unwrap();
        assert_eq!(
            names(&found),
            vec!["report_alpha.txt", "report_beta.txt", "report_gamma.txt"]
        );

        let limited = search_names(&root, "report", 2).unwrap();
        assert_eq!(limited.len(), 2);
        assert_eq!(names(&limited), vec!["report_alpha.txt", "report_beta.txt"]);

        assert!(search_names(&root, "", 10).unwrap().is_empty());
        assert!(search_names(&root.join("missing"), "report", 10).is_err());

        cleanup(&root);
    }

    #[test]
    fn rename_refuses_to_overwrite_and_leaves_lookalikes_untouched() {
        let root = temp_root("rename_overwrite");
        let a = root.join("a");
        let ab = root.join("ab");
        let a_txt = root.join("a.txt");
        let existing = root.join("existing.txt");
        write_file(&a, "A");
        write_file(&ab, "AB");
        write_file(&a_txt, "ATXT");
        write_file(&existing, "EXISTING");

        let result = rename_path(&a, "existing.txt");
        assert!(result.is_err());
        assert_eq!(fs::read_to_string(&a).unwrap(), "A");
        assert_eq!(fs::read_to_string(&existing).unwrap(), "EXISTING");
        assert_eq!(fs::read_to_string(&ab).unwrap(), "AB");
        assert_eq!(fs::read_to_string(&a_txt).unwrap(), "ATXT");

        for bad in [
            "",
            ".",
            "..",
            "bad/name",
            "bad\\name",
            "CON.txt",
            "trailing.",
            "trailing ",
        ] {
            assert!(rename_path(&ab, bad).is_err(), "should refuse {:?}", bad);
        }
        assert_eq!(fs::read_to_string(&ab).unwrap(), "AB");

        let renamed = rename_path(&a, "renamed.txt").unwrap();
        assert_eq!(renamed.name, "renamed.txt");
        assert_eq!(fs::read_to_string(root.join("renamed.txt")).unwrap(), "A");
        assert!(!a.exists());
        assert_eq!(fs::read_to_string(&ab).unwrap(), "AB");
        assert_eq!(fs::read_to_string(&a_txt).unwrap(), "ATXT");

        cleanup(&root);
    }

    #[test]
    fn create_file_second_call_fails_and_preserves_content() {
        let root = temp_root("create_file");
        let path = root.join("new.txt");

        let entry = create_file(&path).unwrap();
        assert_eq!(entry.name, "new.txt");
        assert_eq!(entry.size, Some(0));
        assert!(!entry.is_dir);

        fs::write(&path, "hello").unwrap();
        assert!(create_file(&path).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "hello");

        assert!(create_file(&root.join("missing").join("nope.txt")).is_err());

        cleanup(&root);
    }

    #[test]
    fn create_dir_refuses_existing_path_and_missing_parent() {
        let root = temp_root("create_dir");
        let dir = root.join("fresh");

        let entry = create_dir(&dir).unwrap();
        assert!(entry.is_dir);
        assert_eq!(entry.size, None);

        assert!(create_dir(&dir).is_err());
        write_file(&root.join("afile.txt"), "x");
        assert!(create_dir(&root.join("afile.txt")).is_err());
        assert!(create_dir(&root.join("missing").join("nested")).is_err());

        cleanup(&root);
    }

    #[test]
    fn create_refuses_invalid_names_and_slashes() {
        let root = temp_root("create_invalid_names");
        for bad in ["CON.txt", "NUL", "trailing.", "trailing ", "bad/name", "bad\\name", ".", ".."] {
            assert!(create_file_in(&root, bad).is_err(), "file_in should refuse {:?}", bad);
            assert!(create_dir_in(&root, bad).is_err(), "dir_in should refuse {:?}", bad);
            assert!(create_file(&root.join(bad)).is_err(), "create_file should refuse {:?}", bad);
        }
        // Nothing bogus was created.
        assert!(list_dir(&root, true).unwrap().is_empty());

        let f = create_file_in(&root, "ok.txt").unwrap();
        assert_eq!(f.name, "ok.txt");
        let d = create_dir_in(&root, "sub folder").unwrap();
        assert!(d.is_dir);

        cleanup(&root);
    }

    #[test]
    fn rename_case_only_preserves_content() {
        let root = temp_root("rename_case_only");
        write_file(&root.join("Notes.txt"), "KEEP");
        let renamed = rename_path(&root.join("Notes.txt"), "notes.txt").unwrap();
        assert_eq!(renamed.name, "notes.txt");
        assert_eq!(fs::read_to_string(root.join("notes.txt")).unwrap(), "KEEP");
        // Directory listing shows exactly one entry, under the new name.
        assert_eq!(names(&list_dir(&root, false).unwrap()), vec!["notes.txt"]);

        cleanup(&root);
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn rename_refuses_case_variant_of_a_different_file() {
        // Linux ext4 is case-sensitive: a.txt and A.txt are different files, so
        // renaming a.txt -> A.txt must refuse (would overwrite a different file).
        // macOS runners default to case-insensitive APFS where the two names are
        // the same file — see rename_case_only_preserves_content instead.
        let root = temp_root("rename_case_variant");
        write_file(&root.join("a.txt"), "lower");
        write_file(&root.join("A.txt"), "upper");
        assert!(rename_path(&root.join("a.txt"), "A.txt").is_err());
        assert_eq!(fs::read_to_string(root.join("a.txt")).unwrap(), "lower");
        assert_eq!(fs::read_to_string(root.join("A.txt")).unwrap(), "upper");

        cleanup(&root);
    }

    #[test]
    fn plan_trash_dedupes_nested_refuses_root_and_nonexistent() {
        let root = temp_root("plan_trash");
        let selected = root.join("selected");
        let nested_dir = selected.join("inner");
        let nested_file = nested_dir.join("file.txt");
        let deep = root.join("x").join("y").join("deep.txt");
        let shallow = root.join("shallow.txt");
        write_file(&nested_file, "n");
        write_file(&deep, "d");
        write_file(&shallow, "s");

        let input = vec![
            selected.clone(),
            nested_file.clone(),
            selected.clone(),
            nested_dir.clone(),
            deep.clone(),
            shallow.clone(),
        ];
        let plan = plan_trash(&input).unwrap();
        assert_eq!(plan, vec![deep, selected, shallow]);

        let fs_root = root
            .ancestors()
            .last()
            .expect("filesystem root")
            .to_path_buf();
        assert!(plan_trash(&[fs_root]).is_err());
        assert!(plan_trash(&[root.join("does-not-exist")]).is_err());
        assert!(plan_trash(&[]).is_err());

        cleanup(&root);
    }

    #[test]
    fn same_volume_true_within_one_tree_missing_is_false() {
        let root = temp_root("samevol");
        let a = root.join("a");
        let b = root.join("b");
        fs::create_dir_all(&a).unwrap();
        fs::create_dir_all(&b).unwrap();
        assert!(same_volume(&a, &b));
        assert!(same_volume(&a, &a));
        assert!(!same_volume(&root.join("ghost-a"), &root.join("ghost-b")));
        cleanup(&root);
    }

    #[test]
    fn same_volume_false_across_drives_when_present() {
        // Only meaningful where a second readable root exists; elsewhere the
        // test passes vacuously (documented, not skipped silently).
        #[cfg(windows)]
        {
            let here = std::env::temp_dir();
            let candidates = ["D:\\", "E:\\", "F:\\"];
            let other = candidates.iter().map(PathBuf::from).find(|p| p.is_dir());
            match other {
                Some(o) => assert!(!same_volume(&here, &o), "volumes must differ"),
                None => eprintln!("same_volume cross-drive case: no second drive, vacuous pass"),
            }
        }
        #[cfg(not(windows))]
        {
            eprintln!("same_volume cross-device case needs a second mount; vacuous pass");
        }
    }
}
