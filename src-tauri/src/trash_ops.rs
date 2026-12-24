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

//! Permanent delete and Empty Trash (Delete Immediately ⌥⌘⌫, Empty Trash ⇧⌘⌫).
//!
//! Delete Immediately removes items without the Trash after the UI confirmation.
//! Guards: never a filesystem root, never the user's home folder, never a folder
//! that contains the home folder. Symlinks are removed as links, not followed.
//! Empty Trash asks Windows to clear the Recycle Bin (SHEmptyRecycleBinW); on
//! macOS/Linux it removes only plain children of the user's Trash folders.

use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};

pub const MAX_DELETE_ITEMS: usize = 500;

#[derive(Debug, Clone, Serialize)]
pub struct TrashStats {
    pub count: u64,
    pub bytes: u64,
    pub location: String,
}

fn cleaned(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    let trimmed = s.trim_end_matches(['/', '\\']);
    if trimmed.is_empty() || trimmed.ends_with(':') {
        path.to_path_buf()
    } else {
        PathBuf::from(trimmed)
    }
}

/// Why a path must not be permanently deleted (`None` = allowed).
pub fn delete_guard(path: &Path, home: Option<&Path>) -> Option<String> {
    let p = cleaned(path);
    if p.parent().is_none() {
        return Some(format!("Refusing to delete the filesystem root “{}”.", p.display()));
    }
    if let Some(h) = home {
        let home_clean = cleaned(h);
        if p == home_clean {
            return Some(format!("Refusing to delete your home folder “{}”.", p.display()));
        }
        if home_clean.starts_with(&p) {
            return Some(format!("Refusing to delete “{}”: it contains your home folder.", p.display()));
        }
    }
    None
}

fn remove_item(p: &Path) -> std::io::Result<()> {
    let md = fs::symlink_metadata(p)?;
    let ft = md.file_type();
    if ft.is_symlink() {
        let is_dir_link = fs::metadata(p).map(|m| m.is_dir()).unwrap_or(false);
        if is_dir_link && cfg!(windows) {
            fs::remove_dir(p)
        } else {
            fs::remove_file(p)
        }
    } else if ft.is_dir() {
        fs::remove_dir_all(p)
    } else {
        fs::remove_file(p)
    }
}

/// Delete files and folders for good. Preflights every item first (all-or-nothing
/// for missing items and guards); IO errors are reported after the rest run.
pub fn delete_permanent(paths: Vec<String>) -> Result<usize, String> {
    if paths.is_empty() {
        return Err("Select at least one item to delete.".into());
    }
    if paths.len() > MAX_DELETE_ITEMS {
        return Err(format!("Permanent delete is limited to {MAX_DELETE_ITEMS} items at a time."));
    }
    let home = dirs::home_dir();
    let mut targets = Vec::new();
    for raw in &paths {
        let p = cleaned(Path::new(raw));
        if let Some(reason) = delete_guard(&p, home.as_deref()) {
            return Err(reason);
        }
        if fs::symlink_metadata(&p).is_err() {
            return Err(format!("“{}” is not there any more.", p.display()));
        }
        targets.push(p);
    }
    let mut ok = 0usize;
    let mut failed: Vec<String> = Vec::new();
    for p in &targets {
        match remove_item(p) {
            Ok(()) => ok += 1,
            Err(e) => failed.push(format!("{}: {e}", p.display())),
        }
    }
    if failed.is_empty() {
        Ok(ok)
    } else {
        Err(format!(
            "Deleted {ok} item(s). {} item(s) failed — {}",
            failed.len(),
            failed.join("; ")
        ))
    }
}

/// User Trash base folder on macOS/Linux (None on Windows: the Recycle Bin is shell-owned).
pub fn user_trash_dir() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        dirs::home_dir().map(|h| h.join(".Trash"))
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let data = match std::env::var("XDG_DATA_HOME") {
            Ok(v) if !v.is_empty() => Some(PathBuf::from(v)),
            _ => dirs::home_dir().map(|h| h.join(".local/share")),
        };
        data.map(|d| d.join("Trash"))
    }
    #[cfg(windows)]
    {
        None
    }
}

#[cfg_attr(windows, allow(dead_code))] // Windows counts via SHQueryRecycleBinW; tests use this directly.
fn count_children(dir: &Path) -> (u64, u64) {
    let mut count = 0u64;
    let mut bytes = 0u64;
    if let Ok(rd) = fs::read_dir(dir) {
        for e in rd.flatten() {
            count += 1;
            if let Ok(md) = e.metadata() {
                if md.is_file() {
                    bytes += md.len();
                }
            }
        }
    }
    (count, bytes)
}

#[cfg(not(windows))]
fn trash_count_target() -> Option<PathBuf> {
    let base = user_trash_dir()?;
    if cfg!(target_os = "macos") {
        Some(base)
    } else {
        Some(base.join("files"))
    }
}

#[cfg(windows)]
mod win {
    use std::ffi::c_void;

    #[repr(C)]
    pub struct ShQueryRbInfo {
        pub cb_size: u32,
        pub size: i64,
        pub num_items: i64,
    }

    #[link(name = "shell32")]
    extern "system" {
        pub fn SHQueryRecycleBinW(psz_root_path: *const u16, info: *mut ShQueryRbInfo) -> i32;
        pub fn SHEmptyRecycleBinW(hwnd: *mut c_void, psz_root_path: *const u16, flags: u32) -> i32;
    }

    pub const NOCONFIRMATION: u32 = 0x1;
    pub const NOPROGRESSUI: u32 = 0x2;
    pub const NOSOUND: u32 = 0x4;
}

/// Item count and file bytes in the Trash (Recycle Bin on Windows).
pub fn trash_stats() -> TrashStats {
    #[cfg(windows)]
    {
        let mut info = win::ShQueryRbInfo {
            cb_size: std::mem::size_of::<win::ShQueryRbInfo>() as u32,
            size: 0,
            num_items: 0,
        };
        let hr = unsafe { win::SHQueryRecycleBinW(std::ptr::null(), &mut info) };
        if hr == 0 {
            return TrashStats {
                count: info.num_items.max(0) as u64,
                bytes: info.size.max(0) as u64,
                location: "Recycle Bin".to_string(),
            };
        }
        TrashStats { count: 0, bytes: 0, location: "Recycle Bin".to_string() }
    }
    #[cfg(not(windows))]
    {
        let (count, bytes) = trash_count_target().map(|d| count_children(&d)).unwrap_or((0, 0));
        TrashStats { count, bytes, location: "Trash".to_string() }
    }
}

#[cfg(unix)]
fn empty_unix_trash() -> Result<(), String> {
    let base = user_trash_dir().ok_or_else(|| "Could not find the Trash folder.".to_string())?;
    let dirs: Vec<PathBuf> = if cfg!(target_os = "macos") {
        vec![base.clone()]
    } else {
        vec![base.join("files"), base.join("info"), base.join("expunged")]
    };
    let mut failures: Vec<String> = Vec::new();
    for d in dirs {
        let rd = match fs::read_dir(&d) {
            Ok(r) => r,
            Err(_) => continue,
        };
        for e in rd.flatten() {
            let p = e.path();
            // Only plain children of the Trash folder are touched.
            if p.parent() != Some(d.as_path()) {
                continue;
            }
            if let Err(err) = remove_item(&p) {
                failures.push(format!("{}: {err}", p.display()));
            }
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(format!("Some Trash items could not be removed: {}", failures.join("; ")))
    }
}

/// Empty the Trash / Recycle Bin and return the new stats.
pub fn empty_trash() -> Result<TrashStats, String> {
    #[cfg(windows)]
    {
        let before = trash_stats();
        if before.count == 0 {
            return Ok(before);
        }
        let hr = unsafe {
            win::SHEmptyRecycleBinW(
                std::ptr::null_mut(),
                std::ptr::null(),
                win::NOCONFIRMATION | win::NOPROGRESSUI | win::NOSOUND,
            )
        };
        let code = hr as u32;
        // S_OK (0), S_FALSE (1) and E_UNEXPECTED (already empty) are all fine.
        if hr != 0 && code != 1 && code != 0x8000_FFFF {
            return Err(format!("Windows could not empty the Recycle Bin (error 0x{code:08X})."));
        }
        Ok(trash_stats())
    }
    #[cfg(not(windows))]
    {
        let before = trash_stats();
        if before.count == 0 {
            return Ok(before);
        }
        empty_unix_trash()?;
        Ok(trash_stats())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("sf-trash-{}-{}-{}", tag, std::process::id(), nanos));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn guard_refuses_home_and_its_parents() {
        let home = temp_dir("home");
        let parent = home.parent().unwrap().to_path_buf();
        assert!(delete_guard(&home, Some(&home)).unwrap().contains("home folder"));
        assert!(delete_guard(&parent, Some(&home)).unwrap().contains("contains your home folder"));
        assert!(delete_guard(&home.join("child"), Some(&home)).is_none());
        assert!(delete_guard(&temp_dir("ok"), Some(&home)).is_none());
        if cfg!(unix) {
            assert!(delete_guard(Path::new("/"), None).is_some());
        }
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn delete_permanent_removes_files_and_folders() {
        let root = temp_dir("del");
        let file = root.join("a.txt");
        fs::write(&file, "x").unwrap();
        let dir = root.join("sub");
        fs::create_dir_all(dir.join("deep")).unwrap();
        fs::write(dir.join("deep/inner.txt"), "y").unwrap();
        let n = delete_permanent(vec![
            file.to_string_lossy().into_owned(),
            dir.to_string_lossy().into_owned(),
        ])
        .unwrap();
        assert_eq!(n, 2);
        assert!(!file.exists());
        assert!(!dir.exists());
        // Nothing selected and missing paths are refused before any delete.
        assert!(delete_permanent(Vec::new()).is_err());
        assert!(delete_permanent(vec![root.join("gone.txt").to_string_lossy().into_owned()]).is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn count_children_counts_top_level_items() {
        let root = temp_dir("count");
        fs::write(root.join("one.txt"), "12345").unwrap();
        fs::write(root.join("two.txt"), "67").unwrap();
        fs::create_dir_all(root.join("folder")).unwrap();
        let (count, bytes) = count_children(&root);
        assert_eq!(count, 3);
        assert_eq!(bytes, 7);
        let (empty, zero) = count_children(&root.join("missing"));
        assert_eq!((empty, zero), (0, 0));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn trash_dir_is_none_on_windows_and_set_elsewhere() {
        let dir = user_trash_dir();
        if cfg!(windows) {
            assert!(dir.is_none());
        } else {
            assert!(dir.is_some());
        }
        let stats = trash_stats();
        assert!(!stats.location.is_empty());
    }
}
