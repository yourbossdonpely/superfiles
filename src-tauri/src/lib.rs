// Super Files by Dom Pelley — Tauri command layer over the Rust filesystem engine.
// Every command that can walk a large tree runs in spawn_blocking so the UI never waits on disk.
pub mod fs_engine;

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

    // Locations: drives / volumes.
    #[cfg(windows)]
    {
        for c in b'C'..=b'Z' {
            let root = format!("{}:\\", c as char);
            if let Some(pl) = place(&format!("{}:", c as char), PathBuf::from(&root), "drive") {
                places.push(pl);
            }
        }
    }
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
            let data = std::env::var("XDG_DATA_HOME")
                .map(PathBuf::from)
                .or_else(|_| dirs::home_dir().map(|h| h.join(".local/share")));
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

#[tauri::command]
fn initial_path() -> Option<String> {
    std::env::args().nth(1).filter(|a| !a.starts_with("--"))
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
fn create_dir(path: String) -> Result<Entry, String> {
    fs_engine::create_dir(Path::new(&path))
}

#[tauri::command]
fn create_file(path: String) -> Result<Entry, String> {
    fs_engine::create_file(Path::new(&path))
}

#[tauri::command]
fn rename_path(old_path: String, new_name: String) -> Result<Entry, String> {
    fs_engine::rename_path(Path::new(&old_path), &new_name)
}

#[tauri::command]
fn trash_paths(paths: Vec<String>) -> Result<usize, String> {
    let bufs: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
    let plan = fs_engine::plan_trash(&bufs)?;
    let count = plan.len();
    trash::delete_all(plan).map_err(|e| format!("Could not move items to Trash: {e}"))?;
    Ok(count)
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
fn read_text(path: String, max_bytes: u64) -> Result<String, String> {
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

pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            initial_path,
            get_places,
            list_dir,
            entry_info,
            dir_size,
            search_names,
            create_dir,
            create_file,
            rename_path,
            trash_paths,
            open_path,
            reveal_path,
            read_text
        ])
        .run(tauri::generate_context!())
        .expect("error while running Super Files by Dom Pelley");
}
