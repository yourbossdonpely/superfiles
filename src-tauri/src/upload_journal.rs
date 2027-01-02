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

//! Sealed upload tickets + receipts (GitHub #53, upstream
//! `UploadJournal`/`UploadTickets`). A ticket binds ONE source revision
//! (device/inode/size/birth/ctime fingerprint) to ONE destination; only
//! Strata-created upload IDs resume. Tickets and receipts are AES-256-GCM
//! sealed with the same app key the search index uses, stored under
//! `<data>/superfiles-by-don-pely/uploads/` — plaintext paths of pending
//! uploads are never left on disk. A changed source (different
//! fingerprint) refuses resume loudly.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

pub const MULTIPART_THRESHOLD: i64 = 32 << 20;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UploadFingerprint {
    pub device: String,
    pub inode: String,
    pub size: i64,
    pub birth_ms: Option<i64>,
    pub changed_ms: Option<i64>,
}

pub fn fingerprint_of(path: &Path) -> Result<UploadFingerprint, String> {
    let meta = std::fs::symlink_metadata(path).map_err(|_| format!("'{}' does not exist.", path.display()))?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err("Only regular files can be uploaded resumably.".to_string());
    }
    #[cfg(unix)]
    let (device, inode) = {
        use std::os::unix::fs::MetadataExt as _;
        (format!("dev:{}", meta.dev()), format!("ino:{}", meta.ino()))
    };
    #[cfg(windows)]
    let (device, inode) = {
        let id = crate::transfer::file_identity(path)
            .filter(|i| i.has_ownership())
            .ok_or_else(|| "Could not identify the source file.".to_string())?;
        (id.volume.unwrap_or_default(), id.file_id.unwrap_or_default())
    };
    let to_ms = |t: std::time::SystemTime| {
        t.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_millis() as i64)
    };
    let birth_ms = meta.created().ok().and_then(to_ms);
    let changed_ms = meta.modified().ok().and_then(to_ms);
    Ok(UploadFingerprint {
        device,
        inode,
        size: meta.len() as i64,
        birth_ms,
        changed_ms,
    })
}

pub fn verify_fingerprint(path: &Path, expected: &UploadFingerprint) -> Result<(), String> {
    let current = fingerprint_of(path)?;
    if &current != expected {
        return Err("It changed in the bucket while it was being read. Reload the folder and try again.".to_string());
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UploadTicket {
    pub id: String,
    pub source: String,
    pub server_id: String,
    pub dest_dir: String,
    pub may_replace: bool,
    pub fingerprint: UploadFingerprint,
    pub created_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UploadReceipt {
    pub ticket_id: String,
    pub publication_id: String,
    pub upload_id: String,
    pub part_size: i64,
    pub destination_etag: Option<String>,
    pub completed: bool,
}

fn uploads_dir() -> Option<PathBuf> {
    dirs::data_dir().map(|d| d.join("superfiles-by-don-pely").join("uploads"))
}

fn ticket_path(id: &str) -> Option<PathBuf> {
    uploads_dir().map(|d| d.join(format!("{}.ticket", id)))
}

fn receipt_path(ticket_id: &str) -> Option<PathBuf> {
    uploads_dir().map(|d| d.join(format!("{}.receipt", ticket_id)))
}

const SEAL_MAGIC: &[u8] = b"SFUP1\0\0\0";

fn seal_bytes(data: &[u8]) -> Result<Vec<u8>, String> {
    use aes_gcm::aead::{Aead, KeyInit};
    let key_hex = crate::search_index::journal_key_hex()
        .ok_or_else(|| "No encryption key is available for upload tickets.".to_string())?;
    let key = key_bytes(&key_hex)?;
    let mut nonce = [0u8; 12];
    {
        use std::io::Read as _;
        #[cfg(unix)]
        {
            if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
                let _ = f.read_exact(&mut nonce);
            }
        }
        #[cfg(not(unix))]
        {
            let mut state: u64 = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(0x9E3779B97F4A7C15)
                ^ ((std::process::id() as u64) << 32);
            for b in nonce.iter_mut() {
                state ^= state >> 12;
                state ^= state << 25;
                state ^= state >> 27;
                *b = (state.wrapping_mul(0x2545F4914F6CDD1D) >> 56) as u8;
            }
        }
    }
    let cipher = aes_gcm::Aes256Gcm::new_from_slice(&key).map_err(|e| e.to_string())?;
    let ct = cipher.encrypt(aes_gcm::Nonce::from_slice(&nonce), data).map_err(|e| format!("Sealing failed: {e}"))?;
    let mut out = Vec::with_capacity(SEAL_MAGIC.len() + 12 + ct.len());
    out.extend_from_slice(SEAL_MAGIC);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ct);
    Ok(out)
}

fn unseal_bytes(raw: &[u8]) -> Result<Vec<u8>, String> {
    use aes_gcm::aead::{Aead, KeyInit};
    if raw.len() < SEAL_MAGIC.len() + 12 || &raw[..SEAL_MAGIC.len()] != SEAL_MAGIC {
        return Err("That upload ticket is damaged.".to_string());
    }
    let key_hex = crate::search_index::journal_key_hex()
        .ok_or_else(|| "No encryption key is available for upload tickets.".to_string())?;
    let key = key_bytes(&key_hex)?;
    let cipher = aes_gcm::Aes256Gcm::new_from_slice(&key).map_err(|e| e.to_string())?;
    cipher
        .decrypt(aes_gcm::Nonce::from_slice(&raw[SEAL_MAGIC.len()..SEAL_MAGIC.len() + 12]), &raw[SEAL_MAGIC.len() + 12..])
        .map_err(|_| "That upload ticket is damaged.".to_string())
}

fn key_bytes(key_hex: &str) -> Result<[u8; 32], String> {
    if key_hex.len() != 64 {
        return Err("Upload key has unexpected length.".into());
    }
    let mut out = [0u8; 32];
    for i in 0..32 {
        out[i] = u8::from_str_radix(&key_hex[i * 2..i * 2 + 2], 16).map_err(|_| "Upload key is not hex.".to_string())?;
    }
    Ok(out)
}

fn write_sealed(path: &Path, data: &[u8]) -> Result<(), String> {
    let sealed = seal_bytes(data)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, &sealed).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

fn read_sealed(path: &Path) -> Result<Vec<u8>, String> {
    let raw = std::fs::read(path).map_err(|e| e.to_string())?;
    unseal_bytes(&raw)
}

pub fn new_ticket_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let mut h = Sha256::new();
    h.update(format!("{}-{}-{}", nanos, std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed)).as_bytes());
    h.finalize().iter().map(|b| format!("{:02x}", b)).collect()
}

pub fn create_ticket(source: &Path, server_id: &str, dest_dir: &str, may_replace: bool) -> Result<Option<UploadTicket>, String> {
    let fingerprint = fingerprint_of(source)?;
    if fingerprint.size < MULTIPART_THRESHOLD {
        return Ok(None);
    }
    let ticket = UploadTicket {
        id: new_ticket_id(),
        source: source.to_string_lossy().into_owned(),
        server_id: server_id.to_string(),
        dest_dir: dest_dir.to_string(),
        may_replace,
        fingerprint,
        created_ms: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0),
    };
    let path = ticket_path(&ticket.id).ok_or_else(|| "No data directory available.".to_string())?;
    write_sealed(&path, &serde_json::to_vec(&ticket).map_err(|e| e.to_string())?)?;
    Ok(Some(ticket))
}

pub fn load_ticket(id: &str) -> Result<UploadTicket, String> {
    let path = ticket_path(id).ok_or_else(|| "No data directory available.".to_string())?;
    let raw = read_sealed(&path)?;
    let ticket: UploadTicket = serde_json::from_slice(&raw).map_err(|_| "That upload ticket is damaged.".to_string())?;
    if ticket.id != id {
        return Err("That upload ticket is damaged.".to_string());
    }
    Ok(ticket)
}

pub fn validate_ticket(ticket: &UploadTicket) -> Result<(), String> {
    let path = ticket_path(&ticket.id).ok_or_else(|| "No data directory available.".to_string())?;
    if !path.exists() {
        return Err("It changed in the bucket while it was being read. Reload the folder and try again.".to_string());
    }
    verify_fingerprint(Path::new(&ticket.source), &ticket.fingerprint)
}

pub fn save_receipt(receipt: &UploadReceipt) -> Result<(), String> {
    let path = receipt_path(&receipt.ticket_id).ok_or_else(|| "No data directory available.".to_string())?;
    write_sealed(&path, &serde_json::to_vec(receipt).map_err(|e| e.to_string())?)
}

pub fn load_receipt(ticket_id: &str) -> Result<Option<UploadReceipt>, String> {
    let Some(path) = receipt_path(ticket_id) else { return Ok(None) };
    if !path.exists() {
        return Ok(None);
    }
    let raw = read_sealed(&path)?;
    let receipt: UploadReceipt = serde_json::from_slice(&raw).map_err(|_| "That upload receipt is damaged.".to_string())?;
    if receipt.ticket_id != ticket_id {
        return Err("That upload receipt is damaged.".to_string());
    }
    Ok(Some(receipt))
}

pub fn retire_ticket(ticket_id: &str) -> Result<(), String> {
    if let Some(p) = ticket_path(ticket_id) {
        let _ = std::fs::remove_file(p);
    }
    if let Some(p) = receipt_path(ticket_id) {
        let _ = std::fs::remove_file(p);
    }
    Ok(())
}

pub fn pending_tickets() -> Vec<UploadTicket> {
    let Some(dir) = uploads_dir() else { return Vec::new() };
    let Ok(rd) = std::fs::read_dir(&dir) else { return Vec::new() };
    let mut out = Vec::new();
    for e in rd.flatten() {
        let p = e.path();
        if p.extension().and_then(|x| x.to_str()) != Some("ticket") {
            continue;
        }
        let Some(id) = p.file_stem().and_then(|s| s.to_str()) else { continue };
        if let Ok(ticket) = load_ticket(id) {
            if validate_ticket(&ticket).is_ok() {
                out.push(ticket);
            }
        }
    }
    out.sort_by_key(|t| t.created_ms);
    out
}

/// Scope identity for one upload (upstream lease identity hash).
pub fn upload_scope_hash(parts: &[&str]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p.as_bytes());
        h.update(b"\0");
    }
    h.finalize().iter().map(|b| format!("{:02x}", b)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprint_detects_change() {
        let root = std::env::temp_dir().join(format!("sf-upload-journal-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir_all(&root).unwrap();
        let f = root.join("big.bin");
        std::fs::write(&f, vec![7u8; 1024]).unwrap();
        let fp = fingerprint_of(&f).unwrap();
        assert!(verify_fingerprint(&f, &fp).is_ok());
        std::fs::write(&f, vec![9u8; 2048]).unwrap();
        assert!(verify_fingerprint(&f, &fp).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn seal_roundtrip() {
        let data = b"ticket-bytes";
        let sealed = seal_bytes(data).unwrap();
        assert!(!sealed.windows(6).any(|w| w == b"ticket"));
        assert_eq!(unseal_bytes(&sealed).unwrap(), data);
    }
}
