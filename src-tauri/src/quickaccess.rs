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

//! Windows Quick Access pinned-folder import (IMP-055).
//!
//! Best-effort startup helper: enumerates deliberate Quick Access pins on Windows
//! via PowerShell + Shell COM (`shell:::{679f85cb-0220-4080-b29b-5540cc05aab6}`),
//! skips auto-frequent items and virtual shell items, and returns existing local
//! directories. Any failure returns an empty Vec so startup never breaks.

use std::collections::HashSet;
use std::path::Path;

#[cfg(windows)]
const QUICK_ACCESS_SCRIPT: &str = concat!(
    "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; ",
    "$qa = (New-Object -ComObject Shell.Application).Namespace('shell:::{679f85cb-0220-4080-b29b-5540cc05aab6}'); ",
    "if ($qa) { foreach ($item in $qa.Items()) { ",
    "$pinned = 0; ",
    "foreach ($v in $item.Verbs()) { ",
    "$n = ($v.Name -replace '&', '').Trim(); ",
    "if ($n -ieq 'Unpin from Quick access' -or $n -like '*Unpin from Quick*') { $pinned = 1; break } ",
    "} ",
    "\"$pinned`t$($item.Path)\" ",
    "} }"
);

fn normalize_key(path: &str) -> String {
    let mut s = path.trim().replace('/', "\\");
    while s.len() > 3 && s.ends_with('\\') {
        s.pop();
    }
    if s.len() > 1 && s.ends_with('/') {
        s.pop();
    }
    s.to_lowercase()
}

/// Parse lines emitted as `<0|1>\t<path>`, keeping pinned filesystem paths only.
pub fn parse_quick_access_output(stdout: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let text = stdout.strip_prefix('\u{feff}').unwrap_or(stdout);
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let Some((flag, raw_path)) = line.split_once('\t') else {
            continue;
        };
        if flag.trim() != "1" {
            continue;
        }
        let path = raw_path.trim();
        if path.is_empty() || path.starts_with("::") || path.starts_with("shell:") {
            continue;
        }
        let key = normalize_key(path);
        if seen.insert(key) {
            out.push(path.to_string());
        }
    }
    out
}

/// Keep only paths that exist as directories according to `is_dir`.
pub fn filter_existing_dirs<F>(paths: Vec<String>, is_dir: F) -> Vec<String>
where
    F: Fn(&Path) -> bool,
{
    paths.into_iter().filter(|p| is_dir(Path::new(p))).collect()
}

/// Return pinned Windows Quick Access directories (best-effort; never errors).
pub fn quick_access_pins() -> Vec<String> {
    #[cfg(windows)]
    {
        quick_access_pins_windows()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

#[cfg(windows)]
fn quick_access_pins_windows() -> Vec<String> {
    use std::io::Read;
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const TIMEOUT: Duration = Duration::from_secs(8);

    let mut child = match Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            QUICK_ACCESS_SCRIPT,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
    {
        Ok(c) => c,
        Err(_) => return Vec::new(),
    };

    let reader = child.stdout.take().map(|mut out| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = out.read_to_end(&mut buf);
            String::from_utf8_lossy(&buf).into_owned()
        })
    });

    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) if start.elapsed() < TIMEOUT => std::thread::sleep(Duration::from_millis(25)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };

    let stdout = reader.and_then(|h| h.join().ok()).unwrap_or_default();
    if !status.is_some_and(|s| s.success()) {
        return Vec::new();
    }
    filter_existing_dirs(parse_quick_access_output(&stdout), |p| p.is_dir())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parser_keeps_pins_skips_frequent_virtual_and_garbage() {
        let sample = concat!(
            "\u{feff}",
            "1\t::{645FF040-5081-101B-9F08-00AA002F954E}\r\n",
            "1\tshell:Desktop\r\n",
            "0\tC:\\Users\\donpely\\FrequentOnly\r\n",
            "1\tC:\\Users\\donpely\\Projects\r\n",
            "1\tc:/users/donpely/projects/\r\n",
            "garbage without tab\r\n",
            "2\tC:\\Users\\donpely\\BadFlag\r\n",
            "1\t   \r\n",
            "\r\n",
            "1\t\\\\nas\\share\\Media\r\n"
        );
        let parsed = parse_quick_access_output(sample);
        assert_eq!(
            parsed,
            vec![
                r"C:\Users\donpely\Projects".to_string(),
                r"\\nas\share\Media".to_string(),
            ]
        );
    }

    #[test]
    fn parser_handles_empty_and_garbage() {
        assert!(parse_quick_access_output("").is_empty());
        assert!(parse_quick_access_output("   \r\nnot-valid\n0\tC:\\Nope").is_empty());
    }

    #[test]
    fn filter_existing_dirs_skips_missing_and_files() {
        let root = std::env::temp_dir().join(format!("superfiles-qa-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let sub = root.join("pinned-folder");
        std::fs::create_dir_all(&sub).unwrap();
        let file = root.join("pinned-file.txt");
        std::fs::write(&file, b"hi").unwrap();
        let missing = root.join("does-not-exist");

        let kept = filter_existing_dirs(
            vec![
                sub.to_string_lossy().into_owned(),
                file.to_string_lossy().into_owned(),
                missing.to_string_lossy().into_owned(),
            ],
            |p| p.is_dir(),
        );
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(kept, vec![sub.to_string_lossy().into_owned()]);
    }

    #[test]
    fn import_command_smoke_never_errors() {
        let pins = quick_access_pins();
        for p in &pins {
            assert!(!p.is_empty());
            assert!(Path::new(p).is_dir(), "expected dir: {p}");
        }
    }
}
