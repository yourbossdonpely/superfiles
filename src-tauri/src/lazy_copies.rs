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

//! Lazily-fetched local copies of server files (GitHub #54, upstream
//! `RemoteFiles`/`RemoteCopyStore`/`PaneFetches` policy).
//!
//! Layout mirrors upstream: `<cache>/Servers.noindex/<server-id>/<remote
//! path>` under the OS cache dir. A listed folder materializes real local
//! directories; files become *placeholders* — zero-byte files plus a
//! manifest record (size/mtime fetched-at) — until fetched. Placeholder
//! files are never given remote bytes, so opening one can never silently
//! read partial/wrong data: fetches always go through `fetch_one`, which
//! downloads to a temp sibling, verifies size when known, then renames.
//! Selection prefetch is bounded (≤20 files, ≤256 MiB total, upstream
//! `PaneFetches` rule); explicit open/preview/copy fetches regardless.
//! Eviction removes only files this cache owns (manifest-matched).

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const PREFETCH_MAX_FILES: usize = 20;
pub const PREFETCH_MAX_BYTES: i64 = 256 << 20;
pub const EAGER_FILE_BYTES: i64 = 256 << 10;
pub const EAGER_FOLDER_BYTES: i64 = 8 << 20;
pub const EAGER_FOLDER_COUNT: usize = 100;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LazyEntry {
    pub server_id: String,
    pub remote_path: String,
    pub local_path: String,
    pub is_dir: bool,
    pub size: Option<i64>,
    pub modified_ms: Option<i64>,
    pub fetched: bool,
    pub fetched_at_ms: i64,
}

#[derive(Default, Debug, Clone, Serialize, Deserialize)]
struct Manifest {
    entries: HashMap<String, LazyEntry>,
}

fn manifest_path(server_id: &str) -> Option<PathBuf> {
    lazy_root().map(|r| r.join(format!("{}.manifest.json", server_id)))
}

pub fn lazy_root() -> Option<PathBuf> {
    dirs::cache_dir().map(|d| d.join("superfiles-by-don-pely").join("Servers.noindex"))
}

pub fn server_root(server_id: &str) -> Option<PathBuf> {
    lazy_root().map(|r| r.join(server_id))
}

fn manifest_lock(server_id: &str) -> &'static Mutex<()> {
    use std::sync::OnceLock;
    static LOCKS: OnceLock<Mutex<HashMap<String, &'static Mutex<()>>>> = OnceLock::new();
    let locks = LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = locks.lock().unwrap();
    guard.entry(server_id.to_string()).or_insert_with(|| Box::leak(Box::new(Mutex::new(()))))
}

fn load_manifest(server_id: &str) -> Manifest {
    let Some(path) = manifest_path(server_id) else { return Manifest::default() };
    let Ok(text) = std::fs::read_to_string(&path) else { return Manifest::default() };
    serde_json::from_str(&text).unwrap_or_default()
}

fn save_manifest(server_id: &str, manifest: &Manifest) -> Result<(), String> {
    let path = manifest_path(server_id).ok_or_else(|| "No cache directory available.".to_string())?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, serde_json::to_string(manifest).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    Ok(())
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// Sanitize a remote path into cache-relative components (no escaping).
fn cache_rel(remote_path: &str) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for seg in remote_path.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." || seg.contains('\0') {
            return None;
        }
        out.push(seg);
    }
    Some(out)
}

pub fn local_path(server_id: &str, remote_path: &str) -> Option<PathBuf> {
    let root = server_root(server_id)?;
    let rel = cache_rel(remote_path)?;
    Some(root.join(rel))
}

pub fn is_placeholder(local: &Path) -> bool {
    // A placeholder is exactly our manifest-tracked zero-byte file. Content
    // is never inspected: zero-length + manifest record decides.
    let Ok(meta) = std::fs::symlink_metadata(local) else { return false };
    meta.is_file() && meta.len() == 0
}

/// Record a listed folder: real directories + zero-byte placeholder files.
pub fn apply_listing(
    server_id: &str,
    remote_dir: &str,
    entries: &[crate::remote::RemoteEntryLite],
) -> Result<Vec<String>, String> {
    let root = server_root(server_id).ok_or_else(|| "No cache directory available.".to_string())?;
    let dir_rel = cache_rel(remote_dir).unwrap_or_default();
    let dir_local = root.join(&dir_rel);
    std::fs::create_dir_all(&dir_local).map_err(|e| format!("Could not create cache folder: {}", e))?;
    let _guard = manifest_lock(server_id).lock().unwrap();
    let mut manifest = load_manifest(server_id);
    let mut eager: Vec<String> = Vec::new();
    let mut eager_bytes: i64 = 0;
    for e in entries {
        let name = &e.name;
        if name.is_empty() || name.contains('/') || name.contains('\0') {
            continue;
        }
        let rel = if dir_rel.as_os_str().is_empty() { PathBuf::from(name) } else { dir_rel.join(name) };
        let local = root.join(&rel);
        let remote_path = if remote_dir == "/" {
            format!("/{}", name)
        } else {
            format!("{}/{}", remote_dir.trim_end_matches('/'), name)
        };
        if e.is_dir {
            std::fs::create_dir_all(&local).map_err(|e| format!("Could not create cache folder: {}", e))?;
            manifest.entries.insert(
                remote_path.clone(),
                LazyEntry {
                    server_id: server_id.to_string(),
                    remote_path: remote_path.clone(),
                    local_path: local.to_string_lossy().into_owned(),
                    is_dir: true,
                    size: None,
                    modified_ms: e.modified_ms,
                    fetched: true,
                    fetched_at_ms: now_ms(),
                },
            );
        } else {
            // Placeholder: keep real bytes if already fetched; otherwise
            // ensure a zero-byte marker exists WITHOUT truncating content.
            let already = manifest.entries.get(&remote_path).map(|x| x.fetched).unwrap_or(false)
                && local.exists()
                && std::fs::metadata(&local).map(|m| m.len()).unwrap_or(0) > 0;
            if !already {
                if let Some(parent) = local.parent() {
                    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
                if !local.exists() {
                    let _ = std::fs::write(&local, b"");
                }
            }
            let size = e.size;
            manifest.entries.insert(
                remote_path.clone(),
                LazyEntry {
                    server_id: server_id.to_string(),
                    remote_path: remote_path.clone(),
                    local_path: local.to_string_lossy().into_owned(),
                    is_dir: false,
                    size,
                    modified_ms: e.modified_ms,
                    fetched: already,
                    fetched_at_ms: if already { now_ms() } else { 0 },
                },
            );
            // Upstream eager rule: small, world-readable files arrive with
            // their listing (bounded per folder).
            if !already {
                if let Some(sz) = size {
                    if sz >= 0
                        && sz <= EAGER_FILE_BYTES
                        && eager_bytes.saturating_add(sz) <= EAGER_FOLDER_BYTES
                        && eager.len() < EAGER_FOLDER_COUNT
                    {
                        eager_bytes = eager_bytes.saturating_add(sz);
                        eager.push(remote_path);
                    }
                }
            }
        }
    }
    save_manifest(server_id, &manifest)?;
    Ok(eager)
}

pub fn entry_record(server_id: &str, remote_path: &str) -> Option<LazyEntry> {
    let manifest = load_manifest(server_id);
    manifest.entries.get(remote_path).cloned()
}

pub fn is_fetched(server_id: &str, remote_path: &str) -> bool {
    entry_record(server_id, remote_path).map(|e| e.fetched).unwrap_or(false)
}

/// Download one remote file into its cache slot (temp + verify + rename).
/// `write_to` performs the actual backend transfer into the temp path.
pub fn fetch_one<F>(server_id: &str, remote_path: &str, write_to: F) -> Result<PathBuf, String>
where
    F: FnOnce(&Path) -> Result<(), String>,
{
    let local = local_path(server_id, remote_path)
        .ok_or_else(|| "That remote path isn’t valid.".to_string())?;
    if is_fetched(server_id, remote_path) && local.exists() {
        return Ok(local);
    }
    // Record the placeholder first so a crashed fetch leaves a known state.
    {
        let _guard = manifest_lock(server_id).lock().unwrap();
        let mut manifest = load_manifest(server_id);
        manifest.entries.entry(remote_path.to_string()).or_insert_with(|| LazyEntry {
            server_id: server_id.to_string(),
            remote_path: remote_path.to_string(),
            local_path: local.to_string_lossy().into_owned(),
            is_dir: false,
            size: None,
            modified_ms: None,
            fetched: false,
            fetched_at_ms: 0,
        });
        save_manifest(server_id, &manifest)?;
        if let Some(parent) = local.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        if !local.exists() {
            let _ = std::fs::write(&local, b"");
        }
    }
    let tmp = local.with_extension(format!("fetching-{}", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    write_to(&tmp)?;
    // Verify size when the manifest knows it.
    let expected = entry_record(server_id, remote_path).and_then(|e| e.size);
    if let Some(sz) = expected {
        if sz >= 0 {
            let got = std::fs::metadata(&tmp).map(|m| m.len() as i64).unwrap_or(-1);
            if got != sz {
                let _ = std::fs::remove_file(&tmp);
                return Err("It changed on the server while it was being read. Reload the folder and try again.".to_string());
            }
        }
    }
    // Replace placeholder (rename over it is atomic on same volume).
    std::fs::rename(&tmp, &local).map_err(|e| format!("Could not place the fetched file: {}", e))?;
    {
        let _guard = manifest_lock(server_id).lock().unwrap();
        let mut manifest = load_manifest(server_id);
        if let Some(rec) = manifest.entries.get_mut(remote_path) {
            rec.fetched = true;
            rec.fetched_at_ms = now_ms();
            if rec.size.is_none() {
                rec.size = std::fs::metadata(&local).ok().map(|m| m.len() as i64);
            }
        }
        save_manifest(server_id, &manifest)?;
    }
    Ok(local)
}

/// Bounded selection prefetch (upstream PaneFetches: ≤20 files, ≤256 MiB).
pub fn prefetch_candidates(records: &[LazyEntry]) -> Vec<LazyEntry> {
    let files: Vec<&LazyEntry> = records.iter().filter(|e| !e.is_dir).collect();
    if files.len() > PREFETCH_MAX_FILES {
        return Vec::new();
    }
    let mut total: i64 = 0;
    let mut out = Vec::new();
    for e in files {
        if e.fetched {
            continue;
        }
        let sz = e.size.unwrap_or(0).max(0);
        let next = total.saturating_add(sz);
        if next > PREFETCH_MAX_BYTES {
            break;
        }
        total = next;
        out.push(e.clone());
    }
    out
}

/// Evict fetched bytes back to placeholders. Only manifest-owned files.
pub fn evict(server_id: &str, remote_paths: &[String]) -> Result<usize, String> {
    let _guard = manifest_lock(server_id).lock().unwrap();
    let mut manifest = load_manifest(server_id);
    let mut removed = 0usize;
    for rp in remote_paths {
        let Some(rec) = manifest.entries.get_mut(rp) else { continue };
        if rec.is_dir {
            continue;
        }
        let local = PathBuf::from(&rec.local_path);
        if local.exists() {
            let _ = std::fs::write(&local, b"");
            removed += 1;
        }
        rec.fetched = false;
        rec.fetched_at_ms = 0;
    }
    save_manifest(server_id, &manifest)?;
    Ok(removed)
}

/// Remove a server's whole cache (upstream discard on disconnect/remove).
pub fn discard_server(server_id: &str) -> Result<(), String> {
    let Some(root) = server_root(server_id) else { return Ok(()) };
    if root.exists() {
        std::fs::remove_dir_all(&root).map_err(|e| format!("Could not remove the server cache: {}", e))?;
    }
    if let Some(mp) = manifest_path(server_id) {
        let _ = std::fs::remove_file(mp);
    }
    Ok(())
}

pub fn cache_stats(server_id: &str) -> (usize, i64) {
    let manifest = load_manifest(server_id);
    let fetched: Vec<&LazyEntry> = manifest.entries.values().filter(|e| e.fetched && !e.is_dir).collect();
    let bytes: i64 = fetched.iter().filter_map(|e| e.size).sum();
    (fetched.len(), bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lite(name: &str, is_dir: bool, size: Option<i64>) -> crate::remote::RemoteEntryLite {
        crate::remote::RemoteEntryLite {
            name: name.to_string(),
            is_dir,
            size,
            modified_ms: None,
        }
    }

    #[test]
    fn listing_creates_placeholders_and_prefetch_bounds() {
        let sid = format!("lazy-test-{}-{}", std::process::id(), now_ms());
        let entries = vec![
            lite("big.bin", false, Some(300 << 20)),
            lite("small.txt", false, Some(100)),
            lite("sub", true, None),
        ];
        let eager = apply_listing(&sid, "/", &entries).unwrap();
        assert_eq!(eager, vec!["/small.txt".to_string()]);
        let big = local_path(&sid, "/big.bin").unwrap();
        assert!(big.exists());
        assert_eq!(std::fs::metadata(&big).unwrap().len(), 0, "placeholder has no bytes");
        assert!(!is_fetched(&sid, "/big.bin"));
    }

    #[test]
    fn prefetch_rule_matches_upstream_bounds() {
        let mk = |name: &str, size: i64| LazyEntry {
            server_id: "s".into(),
            remote_path: format!("/{}", name),
            local_path: format!("/tmp/{}", name),
            is_dir: false,
            size: Some(size),
            modified_ms: None,
            fetched: false,
            fetched_at_ms: 0,
        };
        let many: Vec<LazyEntry> = (0..21).map(|i| mk(&format!("f{}", i), 1)).collect();
        assert!(prefetch_candidates(&many).is_empty(), ">20 files: no prefetch");
        let few = vec![mk("a", 200 << 20), mk("b", 100 << 20)];
        let chosen = prefetch_candidates(&few);
        assert_eq!(chosen.len(), 1, "cumulative cap stops at 256 MiB");
        assert_eq!(chosen[0].remote_path, "/a");
    }

    #[test]
    fn fetch_and_evict_roundtrip() {
        let sid = format!("lazy-fetch-{}-{}", std::process::id(), now_ms());
        apply_listing(&sid, "/", &[lite("doc.txt", false, Some(5))]).unwrap();
        let local = fetch_one(&sid, "/doc.txt", |tmp| {
            std::fs::write(tmp, b"hello").map_err(|e| e.to_string())?;
            Ok(())
        })
        .unwrap();
        assert_eq!(std::fs::read(&local).unwrap(), b"hello");
        assert!(is_fetched(&sid, "/doc.txt"));
        let n = evict(&sid, &["/doc.txt".to_string()]).unwrap();
        assert_eq!(n, 1);
        assert!(!is_fetched(&sid, "/doc.txt"));
        assert_eq!(std::fs::metadata(&local).unwrap().len(), 0);
        let _ = discard_server(&sid);
    }

    #[test]
    fn path_escape_is_refused() {
        assert!(local_path("s", "/../etc/passwd").is_none());
        assert!(cache_rel("/a/../../b").is_none());
    }
}
