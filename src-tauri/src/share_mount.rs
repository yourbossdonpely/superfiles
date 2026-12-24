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

//! Network-share mounting for Super Files by Don PELY (IMP-054 remainder).
//!
//! SMB shares are mounted through the OS itself so browsing uses the normal
//! local filesystem engine (no custom protocol client):
//! - Windows: `net use <drive> \\host\share /user:<user> <password> /persistent:no`
//! - macOS:   `mount_smbfs` via `open smb://...` is interactive; use
//!   `mkdir` + `mount_smbfs -N //user@host/share mountpoint` style is
//!   password-prompt based, so we use `open` with a smb:// URL and locate
//!   the mount under /Volumes.
//! - Linux:   `gio mount smb-share://host/share` (gvfs), mount appears under
//!   /run/user/<uid>/gvfs/smb-share:server=...,share=...
//!
//! Passwords come from the existing OS vault (remote.rs vault_get keyed by
//! server id) and are never stored in profile JSON or URLs displayed in UI.

use std::path::{Path, PathBuf};
use std::process::Command;
#[cfg(not(windows))]
use std::time::{Duration, Instant};

pub fn is_share_profile(kind: &str) -> bool {
    kind == "smb"
}

/// Validate `host` and `share` for a mount target. Returns UNC-ish display.
pub fn validate_share(host: &str, share: &str) -> Result<String, String> {
    let host = host.trim();
    let share = share.trim().trim_matches('/');
    if host.is_empty() {
        return Err("Server host is required.".into());
    }
    if host.chars().any(|c| c.is_whitespace() || c == '/' || c == '\\') {
        return Err("Server name looks invalid.".into());
    }
    if share.is_empty() {
        return Err("Share name is required (e.g. \"Public\" or \"Media\").".into());
    }
    if share.contains('/') || share.contains('\\') || share.contains("..") {
        return Err("Share name looks invalid.".into());
    }
    Ok(format!(r"\\{}\{}", host, share))
}

fn run(cmd: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(cmd)
        .args(args)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .output()
        .map_err(|e| format!("Could not run {}: {}", cmd, e))?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    if out.status.success() {
        Ok(text)
    } else {
        Err(text.trim().to_string())
    }
}

#[cfg(not(windows))]
fn wait_for<F: FnMut() -> Option<PathBuf>>(mut probe: F, timeout: Duration) -> Option<PathBuf> {
    let start = Instant::now();
    loop {
        if let Some(p) = probe() {
            return Some(p);
        }
        if start.elapsed() > timeout {
            return None;
        }
        std::thread::sleep(Duration::from_millis(400));
    }
}

#[cfg(windows)]
fn mount_windows(host: &str, share: &str, user: Option<&str>, password: Option<&str>) -> Result<PathBuf, String> {
    let unc = validate_share(host, share)?;
    // Pick a free drive letter in Z..C order.
    let mut letter = None;
    for c in ('Z'..='D').rev() {
        let drive = format!("{}:\\", c);
        if !Path::new(&drive).exists() {
            letter = Some(c);
            break;
        }
    }
    let letter = letter.ok_or("No free drive letter available to mount the share.".to_string())?;
    let drive = format!("{}:", letter);
    let mut args: Vec<String> = vec!["use".into(), drive.clone(), unc.clone()];
    if let Some(u) = user.filter(|u| !u.is_empty()) {
        args.push(format!("/user:{}", u));
    }
    if let Some(p) = password.filter(|p| !p.is_empty()) {
        args.push(p.to_string());
    }
    args.push("/persistent:no".into());
    let arg_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    run("net.exe", &arg_refs).map_err(|e| format!("Windows could not mount {}: {}", unc, e))?;
    let mount = format!("{}\\", drive);
    Ok(PathBuf::from(mount))
}

#[cfg(target_os = "macos")]
fn find_volume_mount(share: &str) -> Option<PathBuf> {
    let vols = Path::new("/Volumes");
    let rd = std::fs::read_dir(vols).ok()?;
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.eq_ignore_ascii_case(share) {
            return Some(e.path());
        }
    }
    None
}

#[cfg(target_os = "macos")]
fn mount_macos(host: &str, share: &str, user: Option<&str>) -> Result<PathBuf, String> {
    let _ = validate_share(host, share)?;
    let user_part = match user.filter(|u| !u.trim().is_empty()) {
        Some(u) => format!("{}@", u.trim()),
        None => String::new(),
    };
    let url = format!("smb://{}{}/{}", user_part, host, share);
    run("open", &[&url]).map_err(|e| format!("macOS could not open {}: {}", url, e))?;
    wait_for(|| find_volume_mount(share), Duration::from_secs(20))
        .ok_or_else(|| format!("Share {} did not appear under /Volumes. Check the password prompt in Finder.", share))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn mount_linux(host: &str, share: &str) -> Result<PathBuf, String> {
    let _ = validate_share(host, share)?;
    let uri = format!("smb-share://{}/{}", host, share);
    run("gio", &["mount", &uri]).map_err(|e| format!("Linux could not mount {}: {}", uri, e))?;
    let uid_dir = std::env::var("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(format!("/run/user/{}", unsafe { libc_getuid() })));
    let gvfs = uid_dir.join("gvfs");
    wait_for(
        || {
            let rd = std::fs::read_dir(&gvfs).ok()?;
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().into_owned().to_lowercase();
                if name.contains(&format!("share={}", share.to_lowercase())) || name.contains(&share.to_lowercase()) {
                    return Some(e.path());
                }
            }
            None
        },
        Duration::from_secs(20),
    )
    .ok_or_else(|| format!("Share {} did not appear under {}.", share, gvfs.display()))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn libc_getuid() -> u32 {
    // Avoid a libc dep: read UID from id via `id -u` is overkill; parse
    // /proc/self/loginuid, fallback 1000.
    std::fs::read_to_string("/proc/self/loginuid")
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(1000)
}

/// Mount an SMB share and return a LOCAL path the normal engine can browse.
/// `password` must come from the vault by the caller (never stored here).
pub fn mount_share(host: &str, share: &str, user: Option<&str>, password: Option<&str>) -> Result<PathBuf, String> {
    let _ = validate_share(host, share)?;
    #[cfg(windows)]
    {
        return mount_windows(host, share, user, password);
    }
    #[cfg(target_os = "macos")]
    {
        let _ = password; // Finder prompts interactively (documented divergence)
        return mount_macos(host, share, user);
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = (user, password); // gvfs uses stored/OS credentials
        return mount_linux(host, share);
    }
    #[allow(unreachable_code)]
    Err("Network-share mounting is not supported on this platform.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_share_rejects_traversal() {
        assert!(validate_share("nas.local", "Media").is_ok());
        assert!(validate_share("", "Media").is_err());
        assert!(validate_share("nas.local", "").is_err());
        assert!(validate_share("nas.local", "../etc").is_err());
        assert!(validate_share("nas local", "Media").is_err());
        assert_eq!(validate_share("nas.local", "Media").unwrap(), r"\\nas.local\Media");
    }

    #[test]
    fn kind_gate() {
        assert!(is_share_profile("smb"));
        assert!(!is_share_profile("sftp"));
    }
}
