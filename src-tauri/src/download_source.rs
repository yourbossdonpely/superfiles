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

//! Download-source capture for `source:`/`from:` search (GitHub #39).
//!
//! Upstream searches macOS `kMDItemWhereFroms` via Spotlight. Per-OS fate
//! (parity matrix): Windows reads the Zone.Identifier alternate data stream
//! (`HostUrl`/`ReferrerUrl`, written by browsers from the mark of the web);
//! macOS reads the `com.apple.quarantine` extended attribute (its URL fields
//! are exactly what Spotlight surfaces as WhereFroms); Linux has no standard
//! download-source metadata, so capture returns empty there — files simply
//! have no source to search, never a fabricated one. Capture is read-only,
//! bounded, and never errors: absent metadata is an empty string.

use std::path::Path;

/// Best-effort download source for a regular file: the URL(s) the OS saved
/// when the file was downloaded, space-joined. Empty string when unknown.
pub fn download_source(path: &Path) -> String {
    #[cfg(windows)]
    {
        return windows_zone_source(path);
    }
    #[cfg(target_os = "macos")]
    {
        return macos_quarantine_source(path);
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = path;
        String::new()
    }
}

/// Parse a Zone.Identifier stream body: the `HostUrl` and `ReferrerUrl`
/// values under `[ZoneTransfer]`, space-joined in that order.
pub fn parse_zone_identifier(text: &str) -> String {
    let mut host: Option<String> = None;
    let mut referrer: Option<String> = None;
    for line in text.lines() {
        let line = line.trim();
        if let Some(v) = line.strip_prefix("HostUrl=") {
            host = Some(v.trim().to_string());
        } else if let Some(v) = line.strip_prefix("ReferrerUrl=") {
            referrer = Some(v.trim().to_string());
        }
    }
    match (host, referrer) {
        (Some(h), Some(r)) => format!("{} {}", h, r),
        (Some(h), None) => h,
        (None, Some(r)) => r,
        (None, None) => String::new(),
    }
}

/// Parse a `com.apple.quarantine` value. Its semicolon-separated fields are
/// flags, timestamp, originating app, then the download URL and referrer
/// URL(s). Only URL-looking fields (containing `://`) are kept.
pub fn parse_quarantine(value: &str) -> String {
    value
        .split(';')
        .map(|f| f.trim())
        .filter(|f| f.contains("://"))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(windows)]
fn windows_zone_source(path: &Path) -> String {
    // NTFS alternate data stream on the same file. Bounds: MOTW streams are
    // a few hundred bytes; refuse anything absurd.
    let ads = format!("{}:Zone.Identifier", path.display());
    match std::fs::read(&ads) {
        Ok(bytes) if bytes.len() <= 65_536 => {
            parse_zone_identifier(&String::from_utf8_lossy(&bytes))
        }
        _ => String::new(),
    }
}

#[cfg(target_os = "macos")]
fn macos_quarantine_source(path: &Path) -> String {
    // libc getxattr via FFI (no extra crate, no per-file process spawn):
    // size query first, then one bounded read.
    use std::ffi::CString;
    extern "C" {
        fn getxattr(
            path: *const std::os::raw::c_char,
            name: *const std::os::raw::c_char,
            value: *mut std::ffi::c_void,
            size: usize,
            position: u32,
            options: std::os::raw::c_int,
        ) -> isize;
    }
    let Ok(cpath) = CString::new(path.as_os_str().to_string_lossy().into_owned()) else {
        return String::new();
    };
    let Ok(cname) = CString::new("com.apple.quarantine") else {
        return String::new();
    };
    let needed = unsafe { getxattr(cpath.as_ptr(), cname.as_ptr(), std::ptr::null_mut(), 0, 0, 0) };
    if needed <= 0 || needed > 8192 {
        return String::new();
    }
    let mut buf = vec![0u8; needed as usize];
    let got = unsafe {
        getxattr(
            cpath.as_ptr(),
            cname.as_ptr(),
            buf.as_mut_ptr() as *mut std::ffi::c_void,
            buf.len(),
            0,
            0,
        )
    };
    if got <= 0 {
        return String::new();
    }
    buf.truncate(got as usize);
    parse_quarantine(&String::from_utf8_lossy(&buf))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zone_identifier_extracts_host_and_referrer() {
        let motw = "[ZoneTransfer]\r\nZoneId=3\r\nReferrerUrl=https://www.google.com/\r\nHostUrl=https://github.com/donpely/releases/file.zip\r\n";
        assert_eq!(
            parse_zone_identifier(motw),
            "https://github.com/donpely/releases/file.zip https://www.google.com/"
        );
        assert_eq!(parse_zone_identifier("[ZoneTransfer]\nZoneId=3\n"), "");
        assert_eq!(parse_zone_identifier(""), "");
        assert_eq!(
            parse_zone_identifier("HostUrl=https://example.com/a.bin\n"),
            "https://example.com/a.bin"
        );
    }

    #[test]
    fn quarantine_keeps_only_url_fields() {
        let q = "0083;5f8c9d2e;Google Chrome;https://github.com/donpely/file.zip;https://www.google.com/";
        assert_eq!(
            parse_quarantine(q),
            "https://github.com/donpely/file.zip https://www.google.com/"
        );
        assert_eq!(parse_quarantine("0081;5f8c9d2e;Safari"), "");
        assert_eq!(parse_quarantine(""), "");
    }

    #[test]
    fn missing_file_has_no_source() {
        assert_eq!(download_source(Path::new("/definitely/not/here.bin")), "");
    }
}
