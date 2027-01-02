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

// Super Files by Don PELY — Tauri command layer over the Rust filesystem engine.
// Every command that can walk a large tree runs in spawn_blocking so the UI never waits on disk.
pub mod agent;
pub mod archive;
pub mod exif;
pub mod book_preview;
pub mod bplist;
pub mod cert_preview;
pub mod compare;
pub mod markup;
pub mod ml_preview;
pub mod project_cleanup;
pub mod design_preview;
pub mod download_source;
pub mod font_preview;
pub mod fs_engine;
pub mod git;
pub mod grid_preview;
pub mod quickaccess;
pub mod remote;
pub mod share;
pub mod summarizer;
pub mod open_terminal;
pub mod azure;
pub mod gcs;
pub mod upload_journal;
pub mod lazy_copies;
pub mod system_preview;
pub mod s3;
pub mod share_mount;
pub mod remote_edit;
pub mod sftp;
pub mod terminal;
pub mod search_index;
pub mod ssh_config;
pub mod onenote_preview;
pub mod parquet_preview;
pub mod track_preview;
pub mod trash_ops;
pub mod volumes;
pub mod transfer;

use fs_engine::Entry;
use serde::Serialize;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Serialize)]
pub struct Place {
    pub name: String,
    pub path: String,
    pub kind: String, // "place" | "drive" | "trash"
}

fn place(name: &str, path: PathBuf, kind: &str) -> Option<Place> {
    if path.exists() {
        Some(Place {
            name: name.to_string(),
            path: path.to_string_lossy().into_owned(),
            kind: kind.to_string(),
        })
    } else {
        None
    }
}

#[tauri::command]
fn get_places() -> Vec<Place> {
    let mut places = Vec::new();
    let mut add = |name: &str, p: Option<PathBuf>| {
        if let Some(path) = p {
            if let Some(pl) = place(name, path, "place") {
                places.push(pl);
            }
        }
    };
    add("Home", dirs::home_dir());
    add("Desktop", dirs::desktop_dir());
    add("Documents", dirs::document_dir());
    add("Downloads", dirs::download_dir());
    add("Pictures", dirs::picture_dir());
    add("Music", dirs::audio_dir());
    add("Movies", dirs::video_dir());

    // Windows drives are enumerated separately (get_drives, off the UI thread):
    // probing every letter with exists() can stall on a dead network drive.
    #[cfg(target_os = "macos")]
    {
        if let Some(pl) = place("Macintosh HD", PathBuf::from("/"), "drive") {
            places.push(pl);
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(pl) = place("Root", PathBuf::from("/"), "drive") {
            places.push(pl);
        }
    }

    // Trash (browsable folder per OS).
    let trash_dir: Option<PathBuf> = {
        #[cfg(windows)]
        {
            let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".to_string());
            Some(PathBuf::from(format!("{}\\$Recycle.Bin", drive)))
        }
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
            data.map(|d| d.join("Trash/files"))
        }
    };
    if let Some(td) = trash_dir {
        if let Some(pl) = place("Trash", td, "trash") {
            places.push(pl);
        }
    }
    places
}

fn parse_workspace_arg<I: AsRef<str>>(args: &[I]) -> Option<String> {
    let mut iter = args.iter().map(|a| a.as_ref());
    while let Some(a) = iter.next() {
        if a == "-w" || a == "--workspace" {
            if let Some(name) = iter.next() {
                let name = name.trim();
                if !name.is_empty() {
                    return Some(name.to_string());
                }
            }
            return None;
        }
        if let Some(rest) = a.strip_prefix("--workspace=") {
            let name = rest.trim();
            if !name.is_empty() {
                return Some(name.to_string());
            }
        }
        if let Some(rest) = a.strip_prefix("-w=") {
            let name = rest.trim();
            if !name.is_empty() {
                return Some(name.to_string());
            }
        }
        if let Some(rest) = a.strip_prefix("workspace:") {
            let name = rest.trim();
            if !name.is_empty() {
                return Some(name.to_string());
            }
        }
    }
    None
}

fn clean_start_path(a: &str) -> Option<String> {
    if a.starts_with("--")
        || a.starts_with("-w")
        || a.starts_with("view:")
        || a.starts_with("folder:")
        || a.starts_with("workspace:")
    {
        return None;
    }
    if !Path::new(a).exists() {
        return None;
    }
    std::fs::canonicalize(a).ok().map(|p| {
        let s = p.to_string_lossy().into_owned();
        s.strip_prefix(r"\\?\UNC\\")
            .map(|rest| format!(r"\\{}", rest))
            .or_else(|| s.strip_prefix(r"\\?\").map(|rest| rest.to_string()))
            .unwrap_or(s)
    })
}

#[tauri::command]
fn initial_path() -> Option<String> {
    std::env::args().skip(1).find_map(|a| clean_start_path(&a))
}

#[tauri::command]
fn initial_view() -> Option<String> {
    std::env::args()
        .skip(1)
        .find_map(|a| a.strip_prefix("view:").map(|s| s.to_string()))
}

#[tauri::command]
fn initial_folder() -> Option<String> {
    std::env::args()
        .skip(1)
        .find_map(|a| a.strip_prefix("folder:").and_then(clean_start_path))
}

#[tauri::command]
fn initial_workspace() -> Option<String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    parse_workspace_arg(&args)
}

#[cfg(test)]
mod workspace_arg_tests {
    use super::parse_workspace_arg;

    fn v<'a>(xs: &'a [&'a str]) -> Vec<&'a str> {
        xs.to_vec()
    }

    #[test]
    fn parses_all_workspace_forms() {
        assert_eq!(parse_workspace_arg(&v(&["-w", "My Work"])).as_deref(), Some("My Work"));
        assert_eq!(parse_workspace_arg(&v(&["--workspace", "Dev"])).as_deref(), Some("Dev"));
        assert_eq!(parse_workspace_arg(&v(&["--workspace=Dev"])).as_deref(), Some("Dev"));
        assert_eq!(parse_workspace_arg(&v(&["workspace:Dev"])).as_deref(), Some("Dev"));
        assert_eq!(parse_workspace_arg(&v(&["-w=Dev"])).as_deref(), Some("Dev"));
        assert_eq!(parse_workspace_arg(&v(&["C:\\some\\path"])), None);
        assert_eq!(parse_workspace_arg(&v(&["-w"])), None);
        assert_eq!(parse_workspace_arg(&v(&["-w", "  "])), None);
        assert_eq!(parse_workspace_arg(&v(&[])), None);
    }
}

/// Windows drive letters, probed off the UI thread. Returns empty elsewhere
/// (macOS/Linux volumes come back inside get_places).
#[tauri::command]
async fn get_drives() -> Vec<Place> {
    tauri::async_runtime::spawn_blocking(|| {
        let mut drives = Vec::new();
        #[cfg(windows)]
        {
            for c in b'C'..=b'Z' {
                let root = format!("{}:\\", c as char);
                if let Some(pl) = place(&format!("{}:", c as char), PathBuf::from(&root), "drive") {
                    drives.push(pl);
                }
            }
        }
        drives
    })
    .await
    .unwrap_or_default()
}

/// Eject the removable volume or optical disc that holds `path` (⌘E).
/// Returns the volume root that was ejected.
#[tauri::command]
async fn eject_volume(path: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || volumes::eject_volume(Path::new(&path)))
        .await
        .map_err(|e| e.to_string())?
}

/// Read-only Git info for the inspector and file badges (IMP-053).
#[tauri::command]
async fn git_info(path: String) -> Option<git::GitInfo> {
    tauri::async_runtime::spawn_blocking(move || git::git_info(Path::new(&path)))
        .await
        .ok()
        .flatten()
}

/// Unified text diff for one file inside its repository (IMP-053).
#[tauri::command]
async fn git_diff(path: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || git::git_diff(Path::new(&path)))
        .await
        .map_err(|e| e.to_string())?
}

/// Best-effort import of pinned Windows Quick Access folders on startup.
#[tauri::command]
async fn import_quick_access() -> Vec<String> {
    tauri::async_runtime::spawn_blocking(quickaccess::quick_access_pins)
        .await
        .unwrap_or_default()
}

#[tauri::command]
async fn list_dir(path: String, include_hidden: bool) -> Result<Vec<Entry>, String> {
    tauri::async_runtime::spawn_blocking(move || fs_engine::list_dir(Path::new(&path), include_hidden))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn entry_info(path: String) -> Result<Entry, String> {
    fs_engine::entry_for(Path::new(&path))
}

#[tauri::command]
fn same_volume(a: String, b: String) -> bool {
    fs_engine::same_volume(Path::new(&a), Path::new(&b))
}

#[tauri::command]
async fn dir_size(path: String, max_entries: u64) -> Result<fs_engine::DirSize, String> {
    let size = tauri::async_runtime::spawn_blocking(move || fs_engine::dir_size(Path::new(&path), max_entries))
        .await
        .map_err(|e| e.to_string())?;
    Ok(size)
}

#[tauri::command]
async fn search_names(root: String, query: String, limit: usize) -> Result<Vec<Entry>, String> {
    tauri::async_runtime::spawn_blocking(move || fs_engine::search_names(Path::new(&root), &query, limit))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn create_dir(dir: String, name: String) -> Result<Entry, String> {
    tauri::async_runtime::spawn_blocking(move || fs_engine::create_dir_in(Path::new(&dir), &name))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn create_file(dir: String, name: String) -> Result<Entry, String> {
    tauri::async_runtime::spawn_blocking(move || fs_engine::create_file_in(Path::new(&dir), &name))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn rename_path(old_path: String, new_name: String) -> Result<Entry, String> {
    tauri::async_runtime::spawn_blocking(move || fs_engine::rename_path(Path::new(&old_path), &new_name))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn batch_rename(items: Vec<(String, String)>) -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let parsed: Vec<(PathBuf, String)> =
            items.into_iter().map(|(p, n)| (PathBuf::from(p), n)).collect();
        transfer::batch_rename(&parsed)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn preview_delimited(path: String, offset: usize) -> Result<grid_preview::DelimPage, String> {
    tauri::async_runtime::spawn_blocking(move || grid_preview::preview_delimited(Path::new(&path), offset))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn preview_sqlite_tables(path: String) -> Result<Vec<grid_preview::SqliteTableInfo>, String> {
    tauri::async_runtime::spawn_blocking(move || grid_preview::preview_sqlite_tables(Path::new(&path)))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn preview_sqlite_rows(
    path: String,
    table: String,
    offset: usize,
    sort_col: Option<String>,
    ascending: bool,
) -> Result<grid_preview::SqlitePage, String> {
    tauri::async_runtime::spawn_blocking(move || {
        grid_preview::preview_sqlite_rows(Path::new(&path), &table, offset, sort_col.as_deref(), ascending)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn preview_workbook_sheets(path: String) -> Result<grid_preview::WorkbookInfo, String> {
    tauri::async_runtime::spawn_blocking(move || grid_preview::preview_workbook_sheets(Path::new(&path)))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn preview_workbook_page(path: String, sheet: usize, page: usize) -> Result<grid_preview::WorkbookPage, String> {
    tauri::async_runtime::spawn_blocking(move || grid_preview::preview_workbook_page(Path::new(&path), sheet, page))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn preview_epub(path: String) -> Result<book_preview::EpubPreview, String> {
    tauri::async_runtime::spawn_blocking(move || book_preview::preview_epub(Path::new(&path)))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn preview_comic_info(path: String) -> Result<book_preview::ComicInfo, String> {
    tauri::async_runtime::spawn_blocking(move || book_preview::preview_comic_info(Path::new(&path)))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn preview_comic_page(path: String, index: usize) -> Result<book_preview::ComicPage, String> {
    tauri::async_runtime::spawn_blocking(move || book_preview::preview_comic_page(Path::new(&path), index))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn preview_3mf_parts(path: String) -> Result<book_preview::ManufacturingParts, String> {
    tauri::async_runtime::spawn_blocking(move || book_preview::preview_3mf_parts(Path::new(&path)))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn preview_font(path: String) -> Result<font_preview::FontPreview, String> {
    tauri::async_runtime::spawn_blocking(move || font_preview::preview_font(Path::new(&path)))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn preview_font_face(path: String, index: usize) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || font_preview::preview_font_face(Path::new(&path), index))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn preview_cert(path: String) -> Result<cert_preview::CertPreview, String> {
    tauri::async_runtime::spawn_blocking(move || cert_preview::preview_cert(Path::new(&path)))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn preview_track(path: String) -> Result<track_preview::TrackPreview, String> {
    tauri::async_runtime::spawn_blocking(move || track_preview::preview_track(Path::new(&path)))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn preview_parquet(path: String) -> Result<parquet_preview::ParquetPreview, String> {
    tauri::async_runtime::spawn_blocking(move || parquet_preview::preview_parquet(Path::new(&path)))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn preview_onenote(path: String) -> Result<onenote_preview::OneNotePreview, String> {
    tauri::async_runtime::spawn_blocking(move || onenote_preview::preview_onenote(Path::new(&path)))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn list_servers() -> Vec<remote::ServerProfile> {
    remote::load_servers()
}

#[tauri::command]
fn parse_server_address(text: String, protection: String) -> Result<remote::ParsedAddress, String> {
    remote::parse_server_address(&text, &protection)
}

#[tauri::command]
fn lookup_ssh_config_host(alias: String) -> Result<ssh_config::SshHostHit, String> {
    ssh_config::lookup_ssh_host(&alias)
}

#[tauri::command]
fn list_ssh_config_hosts() -> Vec<String> {
    ssh_config::list_ssh_config_hosts()
}

#[tauri::command]
fn save_server(
    profile: remote::ServerProfile,
    password: Option<String>,
    key_passphrase: Option<String>,
    jump_passwords: Option<Vec<Option<String>>>,
    jump_key_passphrases: Option<Vec<Option<String>>>,
) -> Result<remote::ServerProfile, String> {
    remote::save_server(
        profile,
        password.as_deref(),
        key_passphrase.as_deref(),
        jump_passwords.as_deref(),
        jump_key_passphrases.as_deref(),
    )
}

#[tauri::command]
fn delete_server(id: String) -> Result<(), String> {
    remote::delete_server(&id)
}

#[tauri::command]
async fn test_server_connection(
    profile: remote::ServerProfile,
    password: Option<String>,
    key_passphrase: Option<String>,
    jump_passwords: Option<Vec<Option<String>>>,
    jump_key_passphrases: Option<Vec<Option<String>>>,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        remote::validate_profile(&profile)?;
        let pw = password.or_else(|| remote::vault_get(&profile.id)).unwrap_or_default();
        let kp = key_passphrase.or_else(|| remote::vault_get(&remote::key_vault_id(&profile.id)));
        let hpw = jump_passwords.unwrap_or_default();
        let hkp = jump_key_passphrases.unwrap_or_default();
        remote::test_connection(&profile, &pw, kp.as_deref(), &hpw, &hkp)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn mount_server_share(server_id: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let servers = remote::load_servers();
        let profile = servers
            .iter()
            .find(|s| s.id == server_id)
            .ok_or_else(|| format!("Server '{}' not found.", server_id))?
            .clone();
        if profile.kind != "smb" {
            return Err("Only SMB servers mount as shares.".to_string());
        }
        let share = profile.path.clone().unwrap_or_default();
        let pw = remote::vault_get(&profile.id);
        let mounted = share_mount::mount_share(
            &profile.host,
            share.trim().trim_matches('/'),
            profile.user.as_deref(),
            pw.as_deref(),
        )?;
        Ok(mounted.to_string_lossy().into_owned())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn list_remote(server_id: String, path: String) -> Result<Vec<remote::RemoteEntry>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let pw = remote::vault_get(&server_id).unwrap_or_default();
        remote::list_remote(&server_id, &path, &pw)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn mkdir_remote(server_id: String, path: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let pw = remote::vault_get(&server_id).unwrap_or_default();
        remote::mkdir_remote(&server_id, &path, &pw)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn delete_remote(server_id: String, path: String, is_dir: bool) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let pw = remote::vault_get(&server_id).unwrap_or_default();
        remote::delete_remote(&server_id, &path, is_dir, &pw)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn rename_remote(server_id: String, from: String, to_name: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let pw = remote::vault_get(&server_id).unwrap_or_default();
        remote::rename_remote(&server_id, &from, &to_name, &pw)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn move_remote(server_id: String, from: String, dest_dir: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let pw = remote::vault_get(&server_id).unwrap_or_default();
        remote::move_remote(&server_id, &from, &dest_dir, &pw)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn download_temp(server_id: String, remote_path: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let pw = remote::vault_get(&server_id).unwrap_or_default();
        remote::download_temp(&server_id, &remote_path, &pw)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn download_into(server_id: String, remote_paths: Vec<String>, dest_dir: String) -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let pw = remote::vault_get(&server_id).unwrap_or_default();
        remote::download_into(&server_id, &remote_paths, Path::new(&dest_dir), &pw)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn fetch_remote_cached(server_id: String, remote_path: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let pw = remote::vault_get(&server_id).unwrap_or_default();
        let local = remote::fetch_cached(&server_id, &remote_path, &pw)?;
        Ok(local.to_string_lossy().into_owned())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn prefetch_remote_selection(server_id: String, remote_dir: String) -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let pw = remote::vault_get(&server_id).unwrap_or_default();
        remote::prefetch_selection(&server_id, &remote_dir, &pw)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn evict_remote_cached(server_id: String, remote_paths: Vec<String>) -> Result<usize, String> {
    lazy_copies::evict(&server_id, &remote_paths)
}

#[tauri::command]
async fn object_details(server_id: String, remote_path: String) -> Result<remote::ObjectMetadataView, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let pw = remote::vault_get(&server_id).unwrap_or_default();
        remote::object_details(&server_id, &remote_path, &pw)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn object_versions(server_id: String, remote_path: String) -> Result<Vec<remote::ObjectRevisionView>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let pw = remote::vault_get(&server_id).unwrap_or_default();
        remote::object_versions(&server_id, &remote_path, &pw)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn restore_object_version(
    server_id: String,
    remote_path: String,
    revision_id: String,
    expected_etag: String,
    expected_version: Option<String>,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let pw = remote::vault_get(&server_id).unwrap_or_default();
        remote::restore_object_version(&server_id, &remote_path, &revision_id, &expected_etag, expected_version.as_deref(), &pw)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn object_download_link(server_id: String, remote_path: String, expires_secs: i64) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let pw = remote::vault_get(&server_id).unwrap_or_default();
        remote::object_download_link(&server_id, &remote_path, expires_secs, &pw)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn list_pending_uploads() -> Vec<upload_journal::UploadTicket> {
    upload_journal::pending_tickets()
}

#[tauri::command]
async fn resume_upload(ticket_id: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let ticket = upload_journal::load_ticket(&ticket_id)?;
        upload_journal::validate_ticket(&ticket)?;
        let profile = remote::find_server(&ticket.server_id)?;
        let pw = remote::vault_get(&ticket.server_id).unwrap_or_default();
        let dest_path = format!("{}/{}", ticket.dest_dir.trim_end_matches('/'), Path::new(&ticket.source).file_name().and_then(|n| n.to_str()).unwrap_or("file"));
        remote::upload_object_resumable(&ticket.server_id, &profile, &pw, Path::new(&ticket.source), &dest_path, Some(&ticket.id))?;
        Ok(dest_path)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn discard_upload(ticket_id: String) -> Result<(), String> {
    upload_journal::retire_ticket(&ticket_id)
}

#[tauri::command]
async fn upload_into(server_id: String, local_paths: Vec<String>, dest_dir: String) -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let pw = remote::vault_get(&server_id).unwrap_or_default();
        let bufs: Vec<PathBuf> = local_paths.into_iter().map(PathBuf::from).collect();
        remote::upload_into(&server_id, &bufs, &dest_dir, &pw)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn stage_remote_edit(
    app: tauri::AppHandle,
    server_id: String,
    remote_path: String,
) -> Result<remote_edit::EditSession, String> {
    tauri::async_runtime::spawn_blocking(move || {
        remote_edit::stage_remote_edit(&server_id, &remote_path, Some(app))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn close_remote_edit(staging_id: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || remote_edit::close_remote_edit(&staging_id))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn open_remote_shell(
    server_id: String,
    cols: u32,
    rows: u32,
) -> Result<terminal::ShellSession, String> {
    tauri::async_runtime::spawn_blocking(move || terminal::open_remote_shell(&server_id, cols, rows))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn write_remote_shell(session_id: String, data: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || terminal::write_remote_shell(&session_id, &data))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn poll_remote_shell(session_id: String) -> Result<terminal::ShellPoll, String> {
    tauri::async_runtime::spawn_blocking(move || terminal::poll_remote_shell(&session_id))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn resize_remote_shell(session_id: String, cols: u32, rows: u32) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || terminal::resize_remote_shell(&session_id, cols, rows))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn close_remote_shell(session_id: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || terminal::close_remote_shell(&session_id))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn trash_paths(paths: Vec<String>) -> Result<usize, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let bufs: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
        let plan = fs_engine::plan_trash(&bufs)?;
        let count = plan.len();
        trash::delete_all(plan).map_err(|e| format!("Could not move items to Trash: {e}"))?;
        Ok(count)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Delete items for good after the UI confirmation (Delete Immediately).
#[tauri::command]
async fn delete_permanent(paths: Vec<String>) -> Result<usize, String> {
    tauri::async_runtime::spawn_blocking(move || trash_ops::delete_permanent(paths))
        .await
        .map_err(|e| e.to_string())?
}

/// Item count and bytes in the Trash / Recycle Bin.
#[tauri::command]
async fn trash_stats() -> trash_ops::TrashStats {
    tauri::async_runtime::spawn_blocking(trash_ops::trash_stats)
        .await
        .unwrap_or(trash_ops::TrashStats { count: 0, bytes: 0, location: String::new() })
}

/// Empty the Trash / Recycle Bin and return the new stats.
#[tauri::command]
async fn empty_trash() -> Result<trash_ops::TrashStats, String> {
    tauri::async_runtime::spawn_blocking(trash_ops::empty_trash)
        .await
        .map_err(|e| e.to_string())?
}

fn spawn_detached(program: &str, args: &[&str]) -> Result<(), String> {
    Command::new(program)
        .args(args)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Could not start {program}: {e}"))
}

#[tauri::command]
fn open_path(path: String) -> Result<(), String> {
    if !Path::new(&path).exists() {
        return Err(format!("“{path}” no longer exists."));
    }
    #[cfg(windows)]
    {
        return spawn_detached("rundll32", &["url.dll,FileProtocolHandler", &path]);
    }
    #[cfg(target_os = "macos")]
    {
        return spawn_detached("open", &[&path]);
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        return spawn_detached("xdg-open", &[&path]);
    }
    #[allow(unreachable_code)]
    Err("Opening files is not supported on this platform.".to_string())
}

#[tauri::command]
fn reveal_path(path: String) -> Result<(), String> {
    let p = PathBuf::from(&path);
    if !p.exists() {
        return Err(format!("“{path}” no longer exists."));
    }
    #[cfg(windows)]
    {
        let arg = format!("/select,{}", path);
        return spawn_detached("explorer.exe", &[&arg]);
    }
    #[cfg(target_os = "macos")]
    {
        return spawn_detached("open", &["-R", &path]);
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let parent = p.parent().map(|x| x.to_path_buf()).unwrap_or_else(|| PathBuf::from("/"));
        return spawn_detached("xdg-open", &[&parent.to_string_lossy()]);
    }
    #[allow(unreachable_code)]
    Err("Reveal is not supported on this platform.".to_string())
}

#[tauri::command]
async fn read_text(path: String, max_bytes: u64) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || read_text_inner(&path, max_bytes))
        .await
        .map_err(|e| e.to_string())?
}

fn read_text_inner(path: &str, max_bytes: u64) -> Result<String, String> {
    let meta = std::fs::metadata(&path).map_err(|e| format!("Could not read “{path}”: {e}"))?;
    if !meta.is_file() {
        return Err(format!("“{path}” is not a file."));
    }
    let mut buf = Vec::new();
    std::fs::File::open(&path)
        .map_err(|e| format!("Could not read “{path}”: {e}"))?
        .take(max_bytes)
        .read_to_end(&mut buf)
        .map_err(|e| format!("Could not read “{path}”: {e}"))?;
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

#[tauri::command]
async fn search_index(query: String, limit: usize) -> Result<search_index::SearchResult, String> {
    tauri::async_runtime::spawn_blocking(move || search_index::search_index(&query, limit))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn search_index_status() -> Result<search_index::IndexStatus, String> {
    Ok(search_index::status())
}

#[tauri::command]
async fn build_search_index(exclusions: Vec<String>) -> Result<search_index::IndexStatus, String> {
    tauri::async_runtime::spawn_blocking(move || search_index::build_index(exclusions))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn reconcile_search_index(exclusions: Vec<String>) -> Result<search_index::ReconcileReport, String> {
    tauri::async_runtime::spawn_blocking(move || search_index::reconcile_index(exclusions))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn copy_paths(sources: Vec<String>, dest_dir: String, mode: String, verify: bool) -> Result<transfer::TransferPlan, String> {
    let mode_enum = if mode == "move" { transfer::CopyMode::Move } else { transfer::CopyMode::Copy };
    tauri::async_runtime::spawn_blocking(move || {
        let bufs: Vec<PathBuf> = sources.iter().map(PathBuf::from).collect();
        let plan = transfer::plan_copy(&bufs, Path::new(&dest_dir), &mode_enum)?;
        let (landed, created) = transfer::execute_plan_tracked(&plan, verify)?;
        let _ = landed;
        let (created_folders, created_folder_ids) = created.folder_paths_ids();
        let kind = if mode_enum == transfer::CopyMode::Move { "move" } else { "copy" };
        let froms: Vec<String> = plan.items.iter().map(|i| i.source.clone()).collect();
        let tos: Vec<String> = plan.items.iter().map(|i| i.dest.clone()).collect();
        let to_ids = transfer::capture_identities(&tos);
        let from_ids = if mode_enum == transfer::CopyMode::Move { to_ids.clone() } else { transfer::capture_identities(&froms) };
        let entry = transfer::JournalEntry {
            id: format!("tf-{}", transfer::now_ms()),
            ts_ms: transfer::now_ms(),
            kind: kind.to_string(),
            from: froms,
            to: tos,
            undone: false,
            recovery_deadline_ms: None,
            from_ids,
            to_ids,
            created_folders,
            created_folder_ids,
        };
        let _ = transfer::append_journal(&entry);
        Ok(plan)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn compare_folders(left: String, right: String, contents: bool, include_hidden: bool) -> Result<compare::CompareResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        compare::compare(Path::new(&left), Path::new(&right), contents, include_hidden)
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
async fn save_markup(
    source: String,
    dest_dir: String,
    is_pdf: bool,
    strokes: Vec<markup::MarkupStroke>,
    png_width: Option<u32>,
    png_height: Option<u32>,
    png_rgba: Option<Vec<u8>>,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let rgba = match (png_width, png_height, png_rgba) {
            (Some(w), Some(h), Some(data)) => Some((w, h, data)),
            _ => None,
        };
        let dest = markup::save_markup_copy(
            Path::new(&source),
            Path::new(&dest_dir),
            is_pdf,
            &strokes,
            rgba,
        )?;
        Ok(dest.to_string_lossy().into_owned())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn detect_project_cleanup(folder: String) -> Result<project_cleanup::ProjectCleanupInfo, String> {
    tauri::async_runtime::spawn_blocking(move || Ok(project_cleanup::detect_cleanup(Path::new(&folder))))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn cleanup_project(folder: String, names: Vec<String>) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (moved, freed) = project_cleanup::cleanup_artifacts(Path::new(&folder), &names)?;
        Ok(format!(
            "Moved {} folder(s) to the Trash, freeing {}.",
            moved,
            crate::fs_engine::format_bytes_pub(freed.max(0) as u64)
        ))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn preview_ml(path: String) -> Result<ml_preview::MlSummary, String> {
    tauri::async_runtime::spawn_blocking(move || ml_preview::read_ml_summary(&path))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn list_terminals() -> Vec<open_terminal::TerminalChoice> {
    open_terminal::terminal_choices()
}

#[tauri::command]
fn list_editors() -> Vec<open_terminal::TerminalChoice> {
    open_terminal::editor_choices()
}

#[tauri::command]
async fn open_in_terminal(folder: String, preferred: Option<String>) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        open_terminal::open_terminal_at(Path::new(&folder), preferred.as_deref())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn open_in_editor(folder: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || open_terminal::open_editor_at(Path::new(&folder)))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn summarize_document(path: String) -> Result<summarizer::DocumentSummary, String> {
    tauri::async_runtime::spawn_blocking(move || summarizer::summarize_path(&path))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn open_system_preview(paths: Vec<String>) -> Result<String, String> {
    system_preview::open_system_preview(paths)
}

#[tauri::command]
fn share_items(window: tauri::Window, paths: Vec<String>) -> Result<String, String> {
    share::share_items(&window, paths)
}

#[tauri::command]
async fn execute_sync(plan: transfer::SyncPlan, verify: Option<bool>) -> Result<String, String> {
    let verify = verify.unwrap_or(true);
    tauri::async_runtime::spawn_blocking(move || transfer::execute_sync_plan(&plan, verify))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn enqueue_transfer(sources: Vec<String>, dest_dir: String, mode: String, verify: Option<bool>) -> Result<transfer::JobInfo, String> {
    // Upstream default: Verify copies OFF (Prefs.verifyCopies absent = false).
    let verify = verify.unwrap_or(false);
    let mode_enum = if mode == "move" { transfer::CopyMode::Move } else { transfer::CopyMode::Copy };
    transfer::enqueue(sources, dest_dir, mode_enum, verify)
}

#[tauri::command]
fn list_transfer_jobs() -> Vec<transfer::JobInfo> {
    transfer::list_jobs()
}

#[tauri::command]
fn decide_transfer_job(id: String, resolutions: Vec<String>) -> Result<(), String> {
    let parsed: Vec<transfer::Resolution> = resolutions
        .iter()
        .map(|r| match r.as_str() {
            "replace" => transfer::Resolution::Replace,
            "skip" => transfer::Resolution::Skip,
            _ => transfer::Resolution::KeepBoth,
        })
        .collect();
    transfer::decide_job(&id, parsed)
}

#[tauri::command]
fn reorder_transfer_job(id: String, action: String) -> Result<(), String> {
    transfer::reorder_job(&id, &action)
}

#[tauri::command]
fn conflict_diff(source: String, dest: String, max_lines: Option<usize>) -> Result<transfer::ConflictDiff, String> {
    transfer::conflict_diff(&source, &dest, max_lines)
}

#[tauri::command]
async fn duplicate_paths(paths: Vec<String>, verify: bool) -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(move || transfer::duplicate_paths(paths, verify))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn retry_transfer_job(id: String) -> Result<(), String> {
    transfer::retry_job(&id)
}

#[tauri::command]
fn pause_transfer_job(id: String) -> Result<(), String> {
    transfer::pause_job(&id)
}

#[tauri::command]
fn resume_transfer_job(id: String) -> Result<(), String> {
    transfer::resume_job(&id)
}

#[tauri::command]
fn cancel_transfer_job(id: String) -> Result<(), String> {
    transfer::cancel_job(&id)
}

#[tauri::command]
fn clear_finished_transfers() -> usize {
    transfer::clear_finished_jobs()
}

#[tauri::command]
fn undo_last_transfer() -> Result<String, String> {
    transfer::undo_last()
}

#[tauri::command]
fn redo_last_transfer() -> Result<String, String> {
    transfer::redo_last()
}

#[tauri::command]
fn list_history(limit: Option<usize>) -> Vec<transfer::JournalEntry> {
    transfer::list_history(limit.unwrap_or(200))
}

/// Saved artwork, canvas size, and layer names of a .kra / .ora design file.
#[tauri::command]
async fn preview_design(path: String) -> Result<design_preview::DesignInfo, String> {
    tauri::async_runtime::spawn_blocking(move || design_preview::preview_design(Path::new(&path)))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn list_archive(path: String) -> Result<archive::ArchiveListing, String> {
    tauri::async_runtime::spawn_blocking(move || archive::list_archive(Path::new(&path)))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn extract_archive(path: String, dest_dir: String, members: Option<Vec<String>>) -> Result<archive::ExtractReport, String> {
    tauri::async_runtime::spawn_blocking(move || archive::extract_archive(Path::new(&path), Path::new(&dest_dir), members))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn compress_archive(sources: Vec<String>, dest_path: String, format: Option<String>) -> Result<archive::CompressReport, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let bufs: Vec<PathBuf> = sources.into_iter().map(PathBuf::from).collect();
        archive::compress_archive(&bufs, Path::new(&dest_path), format.as_deref())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn read_archive_member(path: String, member: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || archive::read_archive_member(Path::new(&path), &member, 262144))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn large_files(min_size: i64, limit: usize) -> Result<Vec<Entry>, String> {
    tauri::async_runtime::spawn_blocking(move || search_index::large_files(min_size, limit))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn find_duplicates(min_size: i64) -> Result<search_index::DuplicatesResult, String> {
    tauri::async_runtime::spawn_blocking(move || search_index::find_duplicates(min_size, 500))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn start_index_watcher() -> Result<String, String> {
    search_index::start_watcher()
}

#[tauri::command]
fn exif_camera(path: String) -> String {
    exif::camera_name(Path::new(&path))
}

#[tauri::command]
fn win_close(window: tauri::Window) -> Result<(), String> {
    window.close().map_err(|e| e.to_string())
}

#[tauri::command]
fn win_minimize(window: tauri::Window) -> Result<(), String> {
    window.minimize().map_err(|e| e.to_string())
}

static NEW_WINDOW_COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(1);

/// Start info for ⌘N windows, keyed by window label. The new window's init
/// claims its entry once via `new_window_start` (caller window injected by
/// Tauri), so no URL encoding is involved and paths with `?`/`#`/spaces/
/// non-ASCII survive intact. The main window simply has no entry.
#[derive(Clone, serde::Serialize)]
struct NewWindowStart {
    path: Option<String>,
    dual: bool,
}

fn new_window_starts() -> &'static std::sync::Mutex<std::collections::HashMap<String, NewWindowStart>> {
    static STARTS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, NewWindowStart>>> =
        std::sync::OnceLock::new();
    STARTS.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

fn register_new_window_start(label: &str, start: NewWindowStart) {
    if let Ok(mut map) = new_window_starts().lock() {
        map.insert(label.to_string(), start);
    }
}

fn take_new_window_start(label: &str) -> Option<NewWindowStart> {
    match new_window_starts().lock() {
        Ok(mut map) => map.remove(label),
        Err(_) => None,
    }
}

/// ⌘N: always a separate window (never joins the current window's tabs),
/// mirroring the main window's chrome. Start path + dual-pane layout are
/// handed to the new window's init via `new_window_start`.
#[tauri::command]
fn open_new_window(app: tauri::AppHandle, path: Option<String>, dual: bool) -> Result<String, String> {
    let n = NEW_WINDOW_COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let label = format!("win-{}", n);
    register_new_window_start(
        &label,
        NewWindowStart {
            path: path.filter(|p| !p.trim().is_empty()),
            dual,
        },
    );
    let window = tauri::WebviewWindowBuilder::new(&app, &label, tauri::WebviewUrl::App("index.html".into()))
        .title("Super Files by Don PELY")
        .inner_size(1500.0, 920.0)
        .min_inner_size(900.0, 560.0)
        .center()
        .resizable(true)
        .decorations(false)
        .transparent(true)
        .shadow(true)
        .build()
        .map_err(|e| e.to_string())?;
    let _ = window.show();
    let _ = window.set_focus();
    Ok(label)
}

#[tauri::command]
fn new_window_start(window: tauri::Window) -> Option<NewWindowStart> {
    take_new_window_start(window.label())
}

#[cfg(test)]
mod new_window_tests {
    use super::{register_new_window_start, take_new_window_start, NewWindowStart};

    #[test]
    fn start_handoff_is_one_shot_per_label() {
        register_new_window_start(
            "win-test-1",
            NewWindowStart {
                path: Some("/Users/don/café?x&y".to_string()),
                dual: true,
            },
        );
        let got = take_new_window_start("win-test-1").expect("registered start");
        assert_eq!(got.path.as_deref(), Some("/Users/don/café?x&y"));
        assert!(got.dual);
        assert!(take_new_window_start("win-test-1").is_none(), "second claim must be empty");
        assert!(take_new_window_start("main").is_none(), "main window has no entry");
    }
}

#[tauri::command]
fn win_toggle_maximize(window: tauri::Window) -> Result<(), String> {
    if window.is_maximized().map_err(|e| e.to_string())? {
        window.unmaximize()
    } else {
        window.maximize()
    }
    .map_err(|e| e.to_string())
}

pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            initial_path,
            initial_view,
            initial_folder,
            initial_workspace,
            get_places,
            get_drives,
            eject_volume,
            import_quick_access,
            git_info,
            git_diff,
            win_close,
            win_minimize,
            win_toggle_maximize,
            open_new_window,
            new_window_start,
            search_index,
            search_index_status,
            build_search_index,
            reconcile_search_index,
            copy_paths,
            enqueue_transfer,
            list_transfer_jobs,
            decide_transfer_job,
            reorder_transfer_job,
            conflict_diff,
            compare_folders,
            execute_sync,
            share_items,
            open_system_preview,
            save_markup,
            summarize_document,
            list_terminals,
            list_editors,
            open_in_terminal,
            open_in_editor,
            preview_ml,
            detect_project_cleanup,
            cleanup_project,
            duplicate_paths,
            retry_transfer_job,
            pause_transfer_job,
            resume_transfer_job,
            cancel_transfer_job,
            clear_finished_transfers,
            undo_last_transfer,
            redo_last_transfer,
            list_history,
            list_archive,
            extract_archive,
            compress_archive,
            read_archive_member,
            large_files,
            find_duplicates,
            start_index_watcher,
            exif_camera,
            list_dir,
            entry_info,
            same_volume,
            dir_size,
            search_names,
            create_dir,
            create_file,
            rename_path,
            batch_rename,
            preview_delimited,
            preview_sqlite_tables,
            preview_sqlite_rows,
            preview_workbook_sheets,
            preview_workbook_page,
            preview_epub,
            preview_comic_info,
            preview_comic_page,
            preview_3mf_parts,
            preview_font,
            preview_font_face,
            preview_track,
            preview_cert,
            preview_parquet,
            preview_onenote,
            preview_design,
            list_servers,
            parse_server_address,
            lookup_ssh_config_host,
            list_ssh_config_hosts,
            save_server,
            delete_server,
            test_server_connection,
            mount_server_share,
            list_remote,
            mkdir_remote,
            delete_remote,
            rename_remote,
            move_remote,
            download_temp,
            stage_remote_edit,
            close_remote_edit,
            open_remote_shell,
            write_remote_shell,
            poll_remote_shell,
            resize_remote_shell,
            close_remote_shell,
            download_into,
            upload_into,
            object_details,
            object_versions,
            restore_object_version,
            object_download_link,
            list_pending_uploads,
            resume_upload,
            discard_upload,
            fetch_remote_cached,
            prefetch_remote_selection,
            evict_remote_cached,
            trash_paths,
            delete_permanent,
            trash_stats,
            empty_trash,
            open_path,
            reveal_path,
            read_text
        ])
        .run(tauri::generate_context!())
        .expect("error while running Super Files by Don PELY");
}
