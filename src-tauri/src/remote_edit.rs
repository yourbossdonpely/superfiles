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

//! Edit remote files with save-back (IMP-054, slice 6).
//!
//! Staging a remote file downloads it into a per-process staging dir and
//! starts a watcher thread; every debounced change uploads the file back over
//! the original (same name, same folder) and emits a `remote-saved-back`
//! event. Works for FTP and SFTP through the existing transfer dispatch.
//! Plain FTP stays read-only, so staging it is refused upfront. Uploads that
//! change no bytes are skipped by content hash. Stale staging dirs from dead
//! processes are left for the OS temp cleaner: they may hold unsaved work.

use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Quiet period before a burst of editor writes counts as one save.
const SAVE_DEBOUNCE: Duration = Duration::from_millis(750);
const WATCH_POLL: Duration = Duration::from_millis(400);

#[derive(Debug, Clone, Serialize)]
pub struct EditSession {
    pub staging_id: String,
    pub server_id: String,
    pub remote_path: String,
    pub local_path: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SaveBackEvent {
    pub staging_id: String,
    pub name: String,
    pub ok: bool,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SaveOutcome {
    Saved,
    Skipped,
    Gone,
    Failed(String),
}

struct LiveSession {
    meta: EditSession,
    hash: String,
    stop: Arc<AtomicBool>,
}

fn sessions() -> &'static Mutex<HashMap<String, LiveSession>> {
    use std::sync::OnceLock;
    static MAP: OnceLock<Mutex<HashMap<String, LiveSession>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

fn staging_root() -> PathBuf {
    std::env::temp_dir().join(format!("superfiles-edit-{}", std::process::id()))
}

pub(crate) fn next_staging_id() -> String {
    use std::sync::atomic::AtomicU64;
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    format!("e{}-{}", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed))
}

fn sha256_file(path: &std::path::Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|_| format!("'{}' could not be read.", path.display()))?;
    Ok(format!("{:x}", Sha256::digest(&bytes)))
}

fn emit_saved_back(emit: &Option<tauri::AppHandle>, event: &SaveBackEvent) {
    use tauri::Emitter as _;
    if let Some(handle) = emit {
        let _ = handle.emit("remote-saved-back", event);
    }
}

/// Download a remote file into staging and start watching it. Staging the
/// same file twice returns the live session instead of duplicating it.
pub fn stage_remote_edit(
    server_id: &str,
    remote_path: &str,
    emit: Option<tauri::AppHandle>,
) -> Result<EditSession, String> {
    crate::remote::check_remote_path(remote_path)?;
    if remote_path == "/" || remote_path.ends_with('/') {
        return Err("Folders can’t be edited.".to_string());
    }
    let profile = crate::remote::find_server(server_id)?;
    if profile.kind == "ftp" && profile.protection == "plain" {
        return Err("Plain FTP is read-only here (browse/download only).".to_string());
    }
    {
        let sessions = sessions().lock().unwrap();
        if let Some(live) = sessions.values().find(|s| s.meta.server_id == server_id && s.meta.remote_path == remote_path) {
            return Ok(live.meta.clone());
        }
    }
    let name = remote_path
        .rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "That path isn’t valid.".to_string())?;
    let password = crate::remote::vault_get(server_id).unwrap_or_default();
    let downloaded = crate::remote::download_temp(server_id, remote_path, &password)?;
    let staging_id = next_staging_id();
    let dir = staging_root().join(&staging_id);
    std::fs::create_dir_all(&dir).map_err(|e| format!("Could not stage the download: {}", e))?;
    let staged = dir.join(crate::remote::sanitize_local_name(name));
    if std::fs::rename(&downloaded, &staged).is_err() {
        std::fs::copy(&downloaded, &staged).map_err(|e| format!("Could not stage the download: {}", e))?;
        let _ = std::fs::remove_file(&downloaded);
    }
    if let Some(parent) = std::path::Path::new(&downloaded).parent() {
        let _ = std::fs::remove_dir(parent);
    }
    let hash = sha256_file(&staged)?;
    let meta = EditSession {
        staging_id: staging_id.clone(),
        server_id: server_id.to_string(),
        remote_path: remote_path.to_string(),
        local_path: staged.to_string_lossy().into_owned(),
        name: name.to_string(),
    };
    let stop = Arc::new(AtomicBool::new(false));
    sessions().lock().unwrap().insert(staging_id.clone(), LiveSession { meta: meta.clone(), hash, stop: Arc::clone(&stop) });
    // Establish the watch here (not in the thread) so no write after stage
    // returns can slip through before the watcher is listening.
    use notify::{RecursiveMode, Watcher as _};
    let (tx, rx) = std::sync::mpsc::channel::<notify::Result<notify::Event>>();
    let mut watcher = notify::recommended_watcher(tx).map_err(|e| format!("watcher unavailable: {}", e))?;
    watcher.watch(&dir, RecursiveMode::NonRecursive).map_err(|e| format!("watch failed: {}", e))?;
    spawn_watcher(staging_id, rx, watcher, emit);
    Ok(meta)
}

fn spawn_watcher(
    staging_id: String,
    rx: std::sync::mpsc::Receiver<notify::Result<notify::Event>>,
    watcher: notify::RecommendedWatcher,
    emit: Option<tauri::AppHandle>,
) {
    std::thread::spawn(move || {
        let _keep_alive = watcher;
        let mut dirty_at: Option<Instant> = None;
        loop {
            let stopped = sessions()
                .lock()
                .unwrap()
                .get(&staging_id)
                .map(|s| s.stop.load(Ordering::Relaxed))
                .unwrap_or(true);
            if stopped {
                break;
            }
            match rx.recv_timeout(WATCH_POLL) {
                // Any event in the staging dir marks the session dirty (editors
                // often save via temp-file swaps); the content hash decides.
                Ok(Ok(_)) => dirty_at = Some(Instant::now()),
                Ok(Err(_)) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            }
            if dirty_at.is_some_and(|t| t.elapsed() >= SAVE_DEBOUNCE) {
                dirty_at = None;
                save_back_once(&staging_id, &emit);
            }
        }
    });
}

/// Upload the staged file back over the original when its bytes changed.
pub(crate) fn save_back_once(staging_id: &str, emit: &Option<tauri::AppHandle>) -> SaveOutcome {
    let (meta, old_hash) = match sessions().lock().unwrap().get(staging_id) {
        Some(live) => (live.meta.clone(), live.hash.clone()),
        None => return SaveOutcome::Gone,
    };
    let staged = PathBuf::from(&meta.local_path);
    let new_hash = match sha256_file(&staged) {
        Ok(h) => h,
        Err(_) => return SaveOutcome::Gone,
    };
    if new_hash == old_hash {
        return SaveOutcome::Skipped;
    }
    let parent = meta.remote_path.rsplit_once('/').map(|(p, _)| if p.is_empty() { "/" } else { p }).unwrap_or("/");
    let password = crate::remote::vault_get(&meta.server_id).unwrap_or_default();
    match crate::remote::upload_into_force(&meta.server_id, &[staged], parent, &password) {
        Ok(_) => {
            if let Some(live) = sessions().lock().unwrap().get_mut(staging_id) {
                live.hash = new_hash;
            }
            emit_saved_back(emit, &SaveBackEvent {
                staging_id: staging_id.to_string(),
                name: meta.name.clone(),
                ok: true,
                detail: format!("Saved “{}” back to the server.", meta.name),
            });
            SaveOutcome::Saved
        }
        Err(e) => {
            emit_saved_back(emit, &SaveBackEvent {
                staging_id: staging_id.to_string(),
                name: meta.name.clone(),
                ok: false,
                detail: e.clone(),
            });
            SaveOutcome::Failed(e)
        }
    }
}

/// Stop watching and delete the staged copy. Unknown ids are fine (idempotent).
pub fn close_remote_edit(staging_id: &str) -> Result<(), String> {
    let live = sessions().lock().unwrap().remove(staging_id);
    if let Some(live) = live {
        live.stop.store(true, Ordering::Relaxed);
        let staged = PathBuf::from(&live.meta.local_path);
        let _ = std::fs::remove_file(&staged);
        if let Some(dir) = staged.parent() {
            let _ = std::fs::remove_dir(dir);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn staging_ids_unique() {
        assert_ne!(next_staging_id(), next_staging_id());
    }

    #[test]
    fn close_unknown_ok() {
        assert!(close_remote_edit("no-such-session").is_ok());
    }

    #[test]
    fn save_back_unknown_gone() {
        assert_eq!(save_back_once("no-such-session", &None), SaveOutcome::Gone);
    }
}
