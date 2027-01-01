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

//! Open in Terminal / Open in editor (GitHub #50, upstream
//! `openInTerminal` + TerminalSettings).
//!
//! Terminal choice mirrors upstream Settings: "Automatic" (first installed
//! of the platform list) or a specific app, else the system default.
//! Local folders spawn the native terminal in that folder; remote SFTP
//! folders route to the in-app remote shell drawer (UI-side, since the
//! drawer owns the session). Containers have no engine yet (#56) — the
//! action refuses honestly there instead of faking a shell.

use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, serde::Serialize)]
pub struct TerminalChoice {
    pub id: String,
    pub name: String,
    pub installed: bool,
}

/// Terminal candidates per OS (upstream macOS list first).
pub fn terminal_choices() -> Vec<TerminalChoice> {
    #[cfg(target_os = "macos")]
    let raw: &[(&str, &str)] = &[
        ("com.mitchellh.ghostty", "Ghostty"),
        ("com.googlecode.iterm2", "iTerm"),
        ("dev.warp.Warp-Stable", "Warp"),
        ("com.apple.Terminal", "Terminal"),
    ];
    #[cfg(windows)]
    let raw: &[(&str, &str)] = &[
        ("windows-terminal", "Windows Terminal"),
        ("powershell", "PowerShell"),
        ("cmd", "Command Prompt"),
    ];
    #[cfg(all(unix, not(target_os = "macos")))]
    let raw: &[(&str, &str)] = &[
        ("x-terminal-emulator", "Terminal (system)"),
        ("gnome-terminal", "GNOME Terminal"),
        ("konsole", "Konsole"),
        ("alacritty", "Alacritty"),
        ("kitty", "Kitty"),
        ("xterm", "XTerm"),
    ];
    #[cfg(not(any(target_os = "macos", windows, unix)))]
    let raw: &[(&str, &str)] = &[];
    raw.iter()
        .map(|(id, name)| TerminalChoice {
            id: id.to_string(),
            name: name.to_string(),
            installed: terminal_installed(id),
        })
        .collect()
}

fn which(prog: &str) -> bool {
    // PATH lookup without a shell (mirrors the spirit of `which`).
    let path_var = std::env::var_os("PATH").unwrap_or_default();
    for dir in std::env::split_paths(&path_var) {
        let mut cand = dir.join(prog);
        if std::fs::metadata(&cand).map(|m| m.is_file()).unwrap_or(false) {
            return true;
        }
        #[cfg(windows)]
        {
            cand.set_extension("exe");
            if std::fs::metadata(&cand).map(|m| m.is_file()).unwrap_or(false) {
                return true;
            }
            let mut cmd = dir.join(prog);
            cmd.set_extension("cmd");
            if std::fs::metadata(&cmd).map(|m| m.is_file()).unwrap_or(false) {
                return true;
            }
        }
    }
    if Path::new(prog).is_absolute() && Path::new(prog).exists() {
        return true;
    }
    false
}

fn terminal_installed(id: &str) -> bool {
    #[cfg(target_os = "macos")]
    {
        // Bundle-id lookup via `mdfind` is slow per call; use /Applications scan.
        let apps = ["/Applications", "/System/Applications", "/System/Library/CoreServices"];
        for base in apps {
            let Ok(rd) = std::fs::read_dir(base) else { continue };
            for e in rd.flatten() {
                let p = e.path();
                let plist = p.join("Contents/Info.plist");
                if let Ok(text) = std::fs::read_to_string(&plist) {
                    if text.contains(id) {
                        return true;
                    }
                }
            }
        }
        false
    }
    #[cfg(windows)]
    {
        match id {
            "powershell" | "cmd" => true,
            "windows-terminal" => which("wt"),
            _ => which(id),
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        which(id)
    }
}

fn resolve_terminal(preferred: Option<&str>) -> Option<String> {
    if let Some(p) = preferred.filter(|p| !p.trim().is_empty()) {
        if terminal_installed(p) {
            return Some(p.to_string());
        }
    }
    terminal_choices()
        .into_iter()
        .find(|c| c.installed)
        .map(|c| c.id)
}

/// Open a local folder in the chosen terminal app. Returns the app used.
pub fn open_terminal_at(folder: &Path, preferred: Option<&str>) -> Result<String, String> {
    if !folder.is_dir() {
        return Err(format!("'{}' is not a folder.", folder.display()));
    }
    let choice = resolve_terminal(preferred);
    #[cfg(target_os = "macos")]
    {
        let bundle = choice.unwrap_or_else(|| "com.apple.Terminal".to_string());
        let status = Command::new("/usr/bin/open")
            .args(["-a", &bundle])
            .arg(folder)
            .status()
            .map_err(|e| format!("Could not open the terminal: {}", e))?;
        if !status.success() {
            return Err("The terminal app could not be opened.".to_string());
        }
        return Ok(bundle);
    }
    #[cfg(windows)]
    {
        let dir = folder.to_string_lossy().into_owned();
        let (prog, args): (&str, Vec<String>) = match choice.as_deref() {
            Some("cmd") => ("cmd", vec!["/k".into()]),
            Some("powershell") => ("powershell", vec!["-NoExit".into()]),
            _ => ("wt", vec!["-d".into(), dir.clone()]),
        };
        let mut cmd = Command::new(prog);
        cmd.args(&args).current_dir(folder);
        cmd.spawn().map_err(|e| format!("Could not open the terminal: {}", e))?;
        return Ok(choice.unwrap_or_else(|| "windows-terminal".to_string()));
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let prog = choice.unwrap_or_else(|| "x-terminal-emulator".to_string());
        let mut cmd = Command::new(&prog);
        // Most Unix terminals accept the working directory via cwd.
        cmd.current_dir(folder);
        cmd.spawn()
            .map_err(|e| format!("Could not open '{}': {}. Install a terminal or pick one in Settings.", prog, e))?;
        return Ok(prog);
    }
    #[cfg(not(any(target_os = "macos", windows, unix)))]
    {
        let _ = choice;
        Err("Opening a terminal is not supported on this platform.".to_string())
    }
}

/// Editors probed for "Open in editor" (project folders). Returns the
/// first installed editor command, if any.
pub fn editor_choices() -> Vec<TerminalChoice> {
    let raw: &[(&str, &str)] = &[
        ("code", "Visual Studio Code"),
        ("codium", "VSCodium"),
        ("cursor", "Cursor"),
        ("subl", "Sublime Text"),
        ("gedit", "GNOME Text Editor"),
        ("kate", "Kate"),
        ("notepad++", "Notepad++"),
        ("notepad", "Notepad"),
    ];
    raw.iter()
        .map(|(id, name)| TerminalChoice {
            id: id.to_string(),
            name: name.to_string(),
            installed: which(id),
        })
        .collect()
}

/// Open a folder in the first installed editor. Returns the editor used,
/// or Err when none is installed (caller falls back to the default app).
pub fn open_editor_at(folder: &Path) -> Result<String, String> {
    if !folder.is_dir() {
        return Err(format!("'{}' is not a folder.", folder.display()));
    }
    for c in editor_choices() {
        if c.installed {
            Command::new(&c.id)
                .arg(folder)
                .spawn()
                .map_err(|e| format!("Could not open {}: {}", c.name, e))?;
            return Ok(c.id);
        }
    }
    Err("No editor found (install VS Code or set one).".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_list_is_nonempty_and_shaped() {
        let choices = terminal_choices();
        assert!(!choices.is_empty());
        assert!(choices.iter().all(|c| !c.id.is_empty() && !c.name.is_empty()));
    }

    #[test]
    fn editor_choices_have_expected_shape() {
        let editors = editor_choices();
        assert!(editors.iter().any(|c| c.id == "code"));
    }

    #[test]
    fn open_terminal_refuses_non_folder() {
        assert!(open_terminal_at(Path::new("/definitely/not/here"), None).is_err());
        assert!(open_editor_at(Path::new("/definitely/not/here")).is_err());
    }
}
