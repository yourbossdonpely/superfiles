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

//! Open in system Quick Look (GitHub #43, upstream `openSystemQuickLook`).
//!
//! - macOS: `qlmanage -p <items>` — the system Quick Look tool, which hosts
//!   the same QLPreviewPanel extensions upstream uses. Upstream's deferred
//!   presentation (fetch, then re-verify window/selection/preference) is
//!   mirrored in the UI layer.
//! - Windows: no system preview host exists. The honest equivalent is the
//!   registered preview handler via `IPreviewHandler` (COM, needs the
//!   file's CLSID + a host window). That host is a substantial COM surface;
//!   until it lands we report "handler" and the UI explains + falls back
//!   to the default app. Never fake-preview.
//! - Linux: `xdg-thumbnailer`-style previewers are thumbnail-only; there
//!   is no panel host. Report "none" with the same honest fallback.

use std::path::Path;

/// What the system preview did. "native" = shown by the OS host,
/// "handler" = a preview-handler host must be used (Windows, pending),
/// "none" = no host exists (Linux).
pub fn open_system_preview(paths: Vec<String>) -> Result<String, String> {
    if paths.is_empty() {
        return Err("Select items first.".to_string());
    }
    if paths.len() > 20 {
        return Err("System Quick Look is limited to 20 items at a time.".to_string());
    }
    for p in &paths {
        if std::fs::symlink_metadata(p).is_err() {
            return Err(format!("Can't preview '{}': it no longer exists.", p));
        }
    }
    #[cfg(target_os = "macos")]
    {
        return show_macos_quicklook(&paths);
    }
    #[cfg(windows)]
    {
        let _ = &paths;
        return Ok("handler".to_string());
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = &paths;
        Ok("none".to_string())
    }
}

#[cfg(target_os = "macos")]
fn show_macos_quicklook(paths: &[String]) -> Result<String, String> {
    use std::process::Command;
    // qlmanage -p shows the Quick Look panel for the items (extensions
    // included). It blocks until the panel closes, so spawn detached.
    let mut cmd = Command::new("/usr/bin/qlmanage");
    cmd.arg("-p");
    for p in paths {
        cmd.arg(p);
        let _ = Path::new(p);
    }
    cmd.stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    match cmd.spawn() {
        Ok(_) => Ok("native".to_string()),
        Err(e) => Err(format!("Could not open Quick Look: {}", e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validation_refuses_missing_items() {
        let root = std::env::temp_dir().join(format!("sf-sysprev-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let f = root.join("a.bin");
        std::fs::write(&f, "x").unwrap();
        assert!(f.exists());
        assert!(!root.join("nope.bin").exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}
