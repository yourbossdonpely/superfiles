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

//! Eject a removable volume or optical disc (⌘E, sidebar menu, palette).
//!
//! The target path is resolved to its mount root first. Only removable media
//! can be ejected: the system drive, fixed internal disks, the filesystem root
//! and ordinary home folders are refused before any OS call is made.
//!
//! - Windows: `CreateFileW` on `\\.\X:`, then `FSCTL_LOCK_VOLUME`,
//!   `FSCTL_DISMOUNT_VOLUME`, `IOCTL_STORAGE_MEDIA_REMOVAL(0)` and
//!   `IOCTL_STORAGE_EJECT_MEDIA`.
//! - macOS: `diskutil eject <volume root>`.
//! - Linux/other Unix: `umount <mount root>`.

use std::path::{Path, PathBuf};

/// The drive root (`E:\`) that holds `path`, if `path` starts with a drive letter.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn drive_root(path: &Path) -> Option<PathBuf> {
    let s = path.to_string_lossy();
    let b = s.as_bytes();
    if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
        let letter = (b[0] as char).to_ascii_uppercase();
        Some(PathBuf::from(format!("{letter}:\\")))
    } else {
        None
    }
}

#[cfg(windows)]
fn system_drive() -> String {
    let raw = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".to_string());
    let t = raw.trim().trim_end_matches(['\\', '/']);
    if t.len() >= 2 {
        t[..2].to_ascii_uppercase()
    } else {
        "C:".to_string()
    }
}

/// Longest mount point in a `/proc/mounts`-style table that is an ejectable
/// removable volume (under /media, /mnt, /run/media or /Volumes) and holds `path`.
#[cfg_attr(not(all(unix, not(target_os = "macos"))), allow(dead_code))]
pub fn mount_root_from_table(path: &Path, table: &str) -> Option<PathBuf> {
    let p = path.to_string_lossy();
    let mut best: Option<PathBuf> = None;
    for line in table.lines() {
        let mut fields = line.split_whitespace();
        let _dev = fields.next();
        let Some(mp_raw) = fields.next() else { continue };
        let mp = mp_raw.replace("\\040", " ");
        if mp == "/" || mp.is_empty() {
            continue;
        }
        let removable_base = ["/media/", "/mnt/", "/run/media/", "/Volumes/"].iter().any(|b| mp.starts_with(b));
        if !removable_base {
            continue;
        }
        let mp_trim = mp.trim_end_matches('/');
        let holds = p == mp_trim || p.starts_with(&format!("{mp_trim}/")) || p.starts_with(&format!("{mp}/"));
        if holds && best.as_ref().map(|b| mp_trim.len() > b.to_string_lossy().trim_end_matches('/').len()).unwrap_or(true) {
            best = Some(PathBuf::from(mp_trim));
        }
    }
    best
}

#[cfg(target_os = "macos")]
fn mac_mount_root(path: &Path) -> Option<PathBuf> {
    let s = path.to_string_lossy();
    let rest = s.strip_prefix("/Volumes/")?;
    let name = rest.split('/').next().filter(|n| !n.is_empty())?;
    Some(PathBuf::from(format!("/Volumes/{name}")))
}

#[cfg(windows)]
mod win {
    use super::drive_root;
    use std::ffi::c_void;
    use std::path::{Path, PathBuf};

    const GENERIC_READ: u32 = 0x8000_0000;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const FILE_SHARE_READ: u32 = 0x0000_0001;
    const FILE_SHARE_WRITE: u32 = 0x0000_0002;
    const OPEN_EXISTING: u32 = 3;
    const INVALID_HANDLE_VALUE: isize = -1;
    const DRIVE_REMOVABLE: u32 = 2;
    const DRIVE_FIXED: u32 = 3;
    const DRIVE_REMOTE: u32 = 4;
    const DRIVE_CDROM: u32 = 5;
    const FSCTL_LOCK_VOLUME: u32 = 0x0009_0018;
    const FSCTL_DISMOUNT_VOLUME: u32 = 0x0009_001C;
    const IOCTL_STORAGE_MEDIA_REMOVAL: u32 = 0x002D_4804;
    const IOCTL_STORAGE_EJECT_MEDIA: u32 = 0x002D_4808;

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateFileW(
            name: *const u16,
            access: u32,
            share: u32,
            sec: *mut c_void,
            disp: u32,
            flags: u32,
            templ: *mut c_void,
        ) -> *mut c_void;
        fn DeviceIoControl(
            h: *mut c_void,
            code: u32,
            inbuf: *mut c_void,
            insz: u32,
            outbuf: *mut c_void,
            outsz: u32,
            outn: *mut u32,
            over: *mut c_void,
        ) -> i32;
        fn CloseHandle(h: *mut c_void) -> i32;
        fn GetDriveTypeW(root: *const u16) -> u32;
        fn GetLastError() -> u32;
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn eject(path: &Path) -> Result<String, String> {
        let root: PathBuf = drive_root(path)
            .ok_or_else(|| "Only drives with a letter (for example E:\\) can be ejected.".to_string())?;
        let root_s = root.to_string_lossy().into_owned();
        let letter = root_s[..2].to_ascii_uppercase();
        let sys = super::system_drive();
        if letter == sys {
            return Err(format!("Refusing to eject the system drive “{root_s}”."));
        }
        let kind = unsafe { GetDriveTypeW(wide(&root_s).as_ptr()) };
        match kind {
            DRIVE_REMOVABLE | DRIVE_CDROM => {}
            DRIVE_FIXED => return Err(format!("“{root_s}” is a fixed disk, not a removable volume.")),
            DRIVE_REMOTE => return Err(format!("“{root_s}” is a network drive; disconnect it instead.")),
            _ => return Err(format!("“{root_s}” is not a drive that can be ejected.")),
        }
        let device = format!("\\\\.\\{}", &letter);
        let handle = unsafe {
            CreateFileW(
                wide(&device).as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null_mut(),
                OPEN_EXISTING,
                0,
                std::ptr::null_mut(),
            )
        };
        if handle.is_null() || handle as isize == INVALID_HANDLE_VALUE {
            let code = unsafe { GetLastError() };
            return Err(format!("Could not open {root_s} to eject it (Windows error {code})."));
        }
        let mut returned: u32 = 0;
        unsafe {
            // Best effort: lock and dismount so open handles do not block the eject.
            let _ = DeviceIoControl(handle, FSCTL_LOCK_VOLUME, std::ptr::null_mut(), 0, std::ptr::null_mut(), 0, &mut returned, std::ptr::null_mut());
            let _ = DeviceIoControl(handle, FSCTL_DISMOUNT_VOLUME, std::ptr::null_mut(), 0, std::ptr::null_mut(), 0, &mut returned, std::ptr::null_mut());
            let mut allow_removal: u8 = 0;
            let _ = DeviceIoControl(
                handle,
                IOCTL_STORAGE_MEDIA_REMOVAL,
                &mut allow_removal as *mut u8 as *mut c_void,
                1,
                std::ptr::null_mut(),
                0,
                &mut returned,
                std::ptr::null_mut(),
            );
            let ok = DeviceIoControl(handle, IOCTL_STORAGE_EJECT_MEDIA, std::ptr::null_mut(), 0, std::ptr::null_mut(), 0, &mut returned, std::ptr::null_mut());
            if ok == 0 {
                let code = GetLastError();
                CloseHandle(handle);
                return Err(match code {
                    5 | 21 | 32 => format!("{root_s} is in use. Close windows, terminals and files on it, then try again."),
                    _ => format!("Windows could not eject {root_s} (error {code})."),
                });
            }
        }
        unsafe { CloseHandle(handle) };
        Ok(root_s)
    }
}

/// Eject the removable volume or optical disc that holds `path`.
/// Returns the volume root that was ejected.
pub fn eject_volume(path: &Path) -> Result<String, String> {
    if path.as_os_str().is_empty() {
        return Err("No volume to eject.".to_string());
    }
    #[cfg(windows)]
    {
        win::eject(path)
    }
    #[cfg(target_os = "macos")]
    {
        let root = mac_mount_root(path).ok_or_else(|| {
            "Only mounted volumes under /Volumes can be ejected.".to_string()
        })?;
        let out = std::process::Command::new("diskutil")
            .arg("eject")
            .arg(&root)
            .output()
            .map_err(|e| format!("Could not run diskutil: {e}"))?;
        if !out.status.success() {
            let detail = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return Err(if detail.is_empty() {
                format!("Could not eject {}.", root.display())
            } else {
                format!("Could not eject {}: {detail}", root.display())
            });
        }
        Ok(root.to_string_lossy().into_owned())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let table = std::fs::read_to_string("/proc/mounts").unwrap_or_default();
        let root = mount_root_from_table(path, &table).ok_or_else(|| {
            "Only mounted volumes under /media, /mnt or /run/media can be ejected.".to_string()
        })?;
        let out = std::process::Command::new("umount")
            .arg(&root)
            .output()
            .map_err(|e| format!("Could not run umount: {e}"))?;
        if !out.status.success() {
            let detail = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return Err(if detail.is_empty() {
                format!("Could not eject {}.", root.display())
            } else {
                format!("Could not eject {}: {detail}", root.display())
            });
        }
        Ok(root.to_string_lossy().into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_path_is_refused() {
        let err = eject_volume(Path::new("")).unwrap_err();
        assert!(err.contains("No volume"), "{err}");
    }

    #[cfg(windows)]
    #[test]
    fn drive_root_and_system_drive_guard() {
        assert_eq!(drive_root(Path::new("E:\\photos\\a.jpg")), Some(PathBuf::from("E:\\")));
        assert_eq!(drive_root(Path::new("e:/x")), Some(PathBuf::from("E:\\")));
        assert_eq!(drive_root(Path::new("relative\\path")), None);
        let err = eject_volume(Path::new("C:\\Windows")).unwrap_err();
        assert!(err.contains("system drive"), "{err}");
        let err = eject_volume(Path::new("relative/path")).unwrap_err();
        assert!(err.contains("drive"), "{err}");
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn mount_table_picks_longest_removable_mount() {
        let table = "\
/dev/sda1 / ext4 rw 0 0
/dev/sdb1 /media/user/USB ext4 rw 0 0
/dev/sdb2 /media/user/USB/extra vfat rw 0 0
/dev/sdc1 /home/user/disk ext4 rw 0 0
";
        assert_eq!(
            mount_root_from_table(Path::new("/media/user/USB/extra/dir/x.txt"), table),
            Some(PathBuf::from("/media/user/USB/extra"))
        );
        assert_eq!(
            mount_root_from_table(Path::new("/media/user/USB/other/x.txt"), table),
            Some(PathBuf::from("/media/user/USB"))
        );
        assert_eq!(mount_root_from_table(Path::new("/home/user/disk/x"), table), None);
        assert_eq!(mount_root_from_table(Path::new("/etc/hosts"), table), None);
    }
}
