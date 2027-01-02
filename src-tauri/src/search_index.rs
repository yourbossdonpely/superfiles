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

//! Search index for Super Files by Don PELY (Phase 2 first cut: name + metadata).
//!
//! Ports upstream Strata Files' IndexSearch behavior: roots = home (+ /Applications
//! on macOS), noise folders (~/Library + marker/name rules) descended and sized but
//! hidden from default search, user exclusions (whole-component, case-insensitive),
//! query syntax (terms, !exclude, ext:/kind:/size:/modified:/in:/regex:/case:,
//! leading-dot inclusion) and upstream scoring (1000 baseline, positionScore
//! 120/70/45/20, pathScore 4096/1024, recency bonuses, depth/name penalties).
//! Content search, SQLCipher and the FSEvents journal are later phases (see
//! docs/SEARCH_INDEX_SPEC.md). Storage: plain SQLite (FTS5 trigram) in the OS cache dir.

use crate::fs_engine::Entry;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use unicode_normalization::UnicodeNormalization;

pub const NOISE_NAMES: [&str; 25] = [
    "node_modules", ".git", ".hg", ".svn", "DerivedData", "__pycache__", ".venv", "venv",
    ".gradle", ".next", ".nuxt", ".turbo", ".cache", "Caches", ".npm", ".yarn", ".pnpm-store",
    ".build", ".swiftpm", ".Trash", ".godot", ".mypy_cache", ".pytest_cache", ".ruff_cache",
    "Pods",
];
const SKIP_DIRS: [&str; 4] = [".git", "node_modules", "target", ".cache"];

#[derive(Debug, Clone, PartialEq)]
pub struct IndexRow {
    pub path: String,
    pub name: String,
    pub name_folded: String,
    pub path_folded: String,
    pub ext: String,
    pub kind: String,
    pub is_dir: bool,
    pub is_package: bool,
    pub is_symlink: bool,
    pub is_hidden: bool,
    pub is_noise: bool,
    pub size: Option<i64>,
    pub mtime_ms: i64,
    pub depth: i32,
    pub parent_folded: String,
    /// Folded extracted text (content search, #38); empty when not indexed.
    pub body_folded: String,
    /// Folded download source (source: search, #39); empty when none known.
    pub source_folded: String,
    /// Folded EXIF camera make/model; empty when unknown.
    pub camera_folded: String,
    pub width_px: Option<i64>,
    pub height_px: Option<i64>,
    pub duration_s: Option<f64>,
}

pub fn fold(s: &str) -> String {
    // NFD decompose, drop combining marks, lowercase, recompose (upstream folding).
    let decomposed: String = s.nfd().collect();
    let stripped: String = decomposed
        .chars()
        .filter(|c| !(0x0300..=0x036F).contains(&(*c as u32)))
        .collect();
    stripped.to_lowercase().nfc().collect()
}

/* ---------------- content + media metadata extraction (#38/#39) ----------------
   Bounded, header-only where possible: one head read (≤256 KiB) feeds the
   text-body check, image dimensions, and MP3 duration; MP4/MOV additionally
   scans the file tail for the `mvhd` box. Nothing here follows symlinks
   (callers only enrich regular files) and every parser is total on junk. */

const TEXT_EXTS: &[&str] = &[
    "txt", "md", "markdown", "log", "csv", "tsv", "json", "yml", "yaml", "toml", "xml", "ini", "cfg",
    "html", "htm", "css", "js", "ts", "jsx", "tsx", "mjs", "py", "rs", "go", "java", "c", "h", "cpp",
    "hpp", "cs", "rb", "php", "sh", "bash", "sql", "swift", "kt", "scala", "pl", "lua", "r", "jl",
];
const BODY_MAX_FILE_BYTES: u64 = 1_048_576;
const BODY_MAX_CHARS: usize = 65_536;
const HEAD_READ_BYTES: usize = 262_144;

#[derive(Default, Clone, PartialEq, Debug)]
pub struct EntryEnrichment {
    pub body_folded: String,
    pub source_folded: String,
    pub camera_folded: String,
    pub width_px: Option<i64>,
    pub height_px: Option<i64>,
    pub duration_s: Option<f64>,
}

/// Extract indexable body text from a head sample. Returns None for binary
/// data (NUL in the first 4 KiB or >2% control bytes), so a renamed binary
/// is never treated as text.
pub fn extract_body_folded(head: &[u8]) -> Option<String> {
    let sample = &head[..head.len().min(4096)];
    if sample.contains(&0) {
        return None;
    }
    let controls = sample
        .iter()
        .filter(|&&b| (b < 0x09) || (0x0E..0x20).contains(&b) || b == 0x7F)
        .count();
    if !sample.is_empty() && controls * 100 > sample.len() * 2 {
        return None;
    }
    let text = String::from_utf8_lossy(head);
    Some(fold(&text.chars().take(BODY_MAX_CHARS).collect::<String>()))
}

fn be16(b: &[u8], off: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*b.get(off)?, *b.get(off + 1)?]))
}
fn be32(b: &[u8], off: usize) -> Option<u32> {
    Some(u32::from_be_bytes([*b.get(off)?, *b.get(off + 1)?, *b.get(off + 2)?, *b.get(off + 3)?]))
}
fn le16(b: &[u8], off: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*b.get(off)?, *b.get(off + 1)?]))
}
fn le32(b: &[u8], off: usize) -> Option<u32> {
    Some(u32::from_le_bytes([*b.get(off)?, *b.get(off + 1)?, *b.get(off + 2)?, *b.get(off + 3)?]))
}

/// Pixel dimensions from a header sample (PNG/JPEG/GIF/WebP/BMP). Pure and
/// total: junk yields None.
pub fn image_dimensions(ext: &str, b: &[u8]) -> Option<(i64, i64)> {
    match ext {
        "png" => {
            if b.len() >= 24 && &b[0..8] == b"\x89PNG\r\n\x1a\n" && &b[12..16] == b"IHDR" {
                Some((be32(b, 16)? as i64, be32(b, 20)? as i64))
            } else {
                None
            }
        }
        "gif" => {
            if b.len() >= 10 && (&b[0..6] == b"GIF87a" || &b[0..6] == b"GIF89a") {
                Some((le16(b, 6)? as i64, le16(b, 8)? as i64))
            } else {
                None
            }
        }
        "bmp" => {
            if b.len() >= 26 && &b[0..2] == b"BM" {
                let w = le32(b, 18)? as i32;
                let h = (le32(b, 22)? as i32).unsigned_abs() as i64;
                if w > 0 && h > 0 { Some((w as i64, h)) } else { None }
            } else {
                None
            }
        }
        "webp" => {
            if b.len() < 30 || &b[0..4] != b"RIFF" || &b[8..12] != b"WEBP" {
                return None;
            }
            match &b[12..16] {
                b"VP8X" => {
                    let w = 1 + (b[24] as i64 | (b[25] as i64) << 8 | (b[26] as i64) << 16);
                    let h = 1 + (b[27] as i64 | (b[28] as i64) << 8 | (b[29] as i64) << 16);
                    Some((w, h))
                }
                b"VP8 " => {
                    let w = le16(b, 26)? as i64 & 0x3FFF;
                    let h = le16(b, 28)? as i64 & 0x3FFF;
                    Some((w, h))
                }
                b"VP8L" => {
                    if b.len() < 25 { return None; }
                    let v = le32(b, 21)?;
                    Some((((v & 0x3FFF) + 1) as i64, (((v >> 14) & 0x3FFF) + 1) as i64))
                }
                _ => None,
            }
        }
        "jpg" | "jpeg" => {
            if b.len() < 4 || b[0] != 0xFF || b[1] != 0xD8 {
                return None;
            }
            let mut i = 2usize;
            while i + 4 <= b.len() {
                if b[i] != 0xFF {
                    return None;
                }
                let marker = b[i + 1];
                if marker == 0xDA || marker == 0xD9 {
                    return None;
                }
                let len = be16(b, i + 2)? as usize;
                let is_sof = matches!(marker, 0xC0 | 0xC1 | 0xC2 | 0xC3 | 0xC5 | 0xC6 | 0xC7 | 0xC9 | 0xCA | 0xCB | 0xCD | 0xCE | 0xCF);
                if is_sof {
                    let h = be16(b, i + 5)?;
                    let w = be16(b, i + 7)?;
                    return Some((w as i64, h as i64));
                }
                if len < 2 || i + 2 + len > b.len() {
                    return None;
                }
                i += 2 + len;
            }
            None
        }
        _ => None,
    }
}

fn find_subslice(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || hay.len() < needle.len() {
        return None;
    }
    hay.windows(needle.len()).position(|w| w == needle)
}

/// MP4/MOV duration from an `mvhd` box found in the sample (v0/v1 layouts).
pub fn mp4_duration_s(b: &[u8]) -> Option<f64> {
    let at = find_subslice(b, b"mvhd")?;
    let p = at + 4; // payload: version/flags(4), then times
    let version = *b.get(p)?;
    let (timescale, duration) = if version == 1 {
        (be32(b, p + 4 + 16)? as f64, be32(b, p + 4 + 20)? as f64 * 4_294_967_296.0 + be32(b, p + 4 + 24)? as f64)
    } else {
        (be32(b, p + 4 + 8)? as f64, be32(b, p + 4 + 12)? as f64)
    };
    if timescale > 0.0 {
        Some(duration / timescale)
    } else {
        None
    }
}

/// MP3 duration from the ID3v2 TLEN frame (milliseconds), when present.
pub fn mp3_duration_s(b: &[u8]) -> Option<f64> {
    if b.len() < 10 || &b[0..3] != b"ID3" {
        return None;
    }
    let size = ((b[6] as usize) << 21) | ((b[7] as usize) << 14) | ((b[8] as usize) << 7) | b[9] as usize;
    let end = (10 + size).min(b.len());
    let at = find_subslice(&b[10..end], b"TLEN")? + 10;
    // Frame header: id(4) size(4) flags(2), then text encoding byte + text.
    let frame_len = be32(b, at + 4)? as usize;
    let text_start = at + 11;
    let text_end = (at + 10 + frame_len).min(b.len());
    if text_start >= text_end {
        return None;
    }
    let raw = &b[text_start..text_end];
    let text = String::from_utf8_lossy(raw).trim_matches('\0').trim().to_string();
    text.parse::<f64>().ok().map(|ms| ms / 1000.0)
}

fn read_head(path: &Path, max: usize) -> Option<Vec<u8>> {
    use std::io::Read as _;
    let mut f = std::fs::File::open(path).ok()?;
    let mut buf = vec![0u8; max];
    let n = f.read(&mut buf).ok()?;
    buf.truncate(n);
    Some(buf)
}

fn read_tail(path: &Path, max: usize) -> Option<Vec<u8>> {
    use std::io::{Read as _, Seek as _, SeekFrom};
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    if len == 0 {
        return None;
    }
    let start = len.saturating_sub(max as u64);
    f.seek(SeekFrom::Start(start)).ok()?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).ok()?;
    Some(buf)
}

/// Enrich one regular file for indexing. Hidden/noise files get metadata
/// (dimensions/camera) but no body text, keeping scan cost bounded; the
/// download source (#39) fills source_folded on every platform that has one.
pub fn enrich_entry(path: &Path, ext: &str, is_dir: bool, is_symlink: bool, is_hidden: bool, is_noise: bool, size: Option<i64>) -> EntryEnrichment {
    let mut out = EntryEnrichment::default();
    if is_dir || is_symlink {
        return out;
    }
    let head = read_head(path, HEAD_READ_BYTES).unwrap_or_default();
    if !is_hidden && !is_noise && size.map(|s| s >= 0 && s <= BODY_MAX_FILE_BYTES as i64).unwrap_or(false) && TEXT_EXTS.contains(&ext) {
        if let Some(body) = extract_body_folded(&head) {
            out.body_folded = body;
        }
    }
    if let Some((w, h)) = image_dimensions(ext, &head) {
        if w > 0 && h > 0 {
            out.width_px = Some(w);
            out.height_px = Some(h);
        }
    }
    if ext == "jpg" || ext == "jpeg" {
        let cam = crate::exif::camera_name(path);
        if cam != "Unknown camera" && !cam.trim().is_empty() {
            out.camera_folded = fold(&cam);
        }
    }
    match ext {
        "mp4" | "mov" | "m4v" => {
            out.duration_s = mp4_duration_s(&head).or_else(|| read_tail(path, 1_048_576).and_then(|t| mp4_duration_s(&t)));
        }
        "mp3" => {
            out.duration_s = mp3_duration_s(&head);
        }
        _ => {}
    }
    out.source_folded = fold(&super::download_source::download_source(path));
    out
}

fn kind_of(ext: &str) -> &'static str {
    match ext {
        "png"|"jpg"|"jpeg"|"gif"|"webp"|"bmp"|"ico"|"svg"|"heic"|"avif"|"tiff"|"tif" => "image",
        "mp4"|"mov"|"m4v"|"webm"|"mkv"|"avi" => "video",
        "mp3"|"wav"|"flac"|"m4a"|"aac"|"ogg"|"aiff" => "audio",
        "pdf"|"epub" => "book",
        "cbz"|"cbr"|"cb7"|"cbt" => "comic",
        "zip"|"tar"|"gz"|"tgz"|"bz2"|"xz"|"7z"|"rar"|"iso" => "archive",
        "app" => "app",
        "txt"|"md"|"markdown"|"log"|"csv"|"tsv" => "document",
        "swift"|"js"|"ts"|"jsx"|"tsx"|"py"|"rs"|"go"|"java"|"c"|"h"|"cpp"|"hpp"|"cs"|"rb"|"php"|"sh"|"json"|"yml"|"yaml"|"toml"|"html"|"htm"|"css"|"sql" => "code",
        "xls"|"xlsx"|"ods" => "spreadsheet",
        "ppt"|"pptx"|"odp" => "presentation",
        "doc"|"docx"|"odt"|"rtf" => "document",
        _ => "other",
    }
}

pub fn index_db_path() -> Option<PathBuf> {
    dirs::cache_dir().map(|d| d.join("superfiles-by-don-pely").join("index.db"))
}

/// SQLCipher key for the index DB, held in the OS keychain (service
/// "superfiles-by-don-pely", account "index-db-key") with a file fallback
/// ONLY for headless environments where no keychain exists (CI/tests).
/// The key file fallback lives next to the DB with owner-only permissions
/// on Unix; on Windows it relies on the per-user AppData ACL.
const INDEX_KEY_ACCOUNT: &str = "index-db-key";

fn keyfile_path() -> Option<PathBuf> {
    index_db_path().map(|p| {
        let mut q = p;
        q.set_file_name("index.key");
        q
    })
}

/// Shared app encryption key (upload tickets reuse the index key so no
/// second secret is ever stored). None when no cache dir exists.
pub fn journal_key_hex() -> Option<String> {
    load_or_create_index_key().ok()
}

fn load_or_create_index_key() -> Result<String, String> {
    if let Some(existing) = crate::remote::vault_get(INDEX_KEY_ACCOUNT) {
        if is_valid_hex_key(&existing) {
            return Ok(existing);
        }
    }
    if let Some(kf) = keyfile_path() {
        if let Ok(text) = std::fs::read_to_string(&kf) {
            let trimmed = text.trim().to_string();
            if is_valid_hex_key(&trimmed) {
                return Ok(trimmed);
            }
        }
        let key = random_hex_key();
        if let Some(parent) = kf.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::write(&kf, &key).map_err(|e| format!("Could not save index key file: {e}"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&kf, std::fs::Permissions::from_mode(0o600));
        }
        return Ok(key);
    }
    Err("No cache directory available for the index key.".to_string())
}

fn is_valid_hex_key(s: &str) -> bool {
    s.len() == 64 && s.chars().all(|c| c.is_ascii_hexdigit())
}

fn random_hex_key() -> String {
    // OS CSPRNG via /dev/urandom (unix) or std hash mixing (windows fallback);
    // strong enough for a local-at-rest cache key; keyring is primary storage
    // on real desktops where available.
    fn fill(buf: &mut [u8]) {
        #[cfg(unix)]
        {
            if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
                use std::io::Read as _;
                if f.read_exact(buf).is_ok() {
                    return;
                }
            }
        }
        // Fallback: mix time/pid/address entropy (still 256 bits of output).
        let mut state: u64 = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9E3779B97F4A7C15)
            ^ ((std::process::id() as u64) << 32)
            ^ (buf.as_ptr() as u64);
        for b in buf.iter_mut() {
            // xorshift64*
            state ^= state >> 12;
            state ^= state << 25;
            state ^= state >> 27;
            *b = (state.wrapping_mul(0x2545F4914F6CDD1D) >> 56) as u8;
        }
    }
    let mut bytes = [0u8; 32];
    fill(&mut bytes);
    bytes.iter().map(|b| format!("{:02x}", b)).collect()
}

/// Detect whether the DB file at `path` is already SQLCipher-encrypted
/// (SQLite plaintext starts with "SQLite format 3\0").
fn db_file_is_plaintext(path: &Path) -> bool {
    let mut buf = [0u8; 16];
    match std::fs::File::open(path) {
        Ok(mut f) => {
            use std::io::Read as _;
            if f.read_exact(&mut buf).is_err() {
                return false;
            }
            &buf == b"SQLite format 3\0"
        }
        Err(_) => false,
    }
}

/// Encrypted-at-rest envelope (IMP-041): the on-disk index file is
/// AES-256-GCM ciphertext (magic + 12-byte nonce + ciphertext+tag).
/// On open we decrypt into the sibling plain temp file `index.plain.db`,
/// use it for the session, and re-encrypt on Drop. The plain temp file is
/// deleted on drop; a crash may leave it behind, and `open_db` re-encrypts/
/// deletes any stale plain file before decrypting. Key lives in the OS
/// keychain (fallback: owner-only key file, see load_or_create_index_key).
const ENC_MAGIC: &[u8] = b"SFIDX1\0\0";

fn plain_db_path() -> Option<PathBuf> {
    index_db_path().map(|p| {
        let mut q = p;
        q.set_file_name("index.plain.db");
        q
    })
}

fn key_bytes(key_hex: &str) -> Result<[u8; 32], String> {
    if key_hex.len() != 64 {
        return Err("Index key has unexpected length.".into());
    }
    let mut out = [0u8; 32];
    for i in 0..32 {
        out[i] = u8::from_str_radix(&key_hex[i * 2..i * 2 + 2], 16).map_err(|_| "Index key is not hex.".to_string())?;
    }
    Ok(out)
}

fn encrypt_file(plain: &Path, enc_path: &Path, key_hex: &str) -> Result<(), String> {
    use aes_gcm::aead::{Aead, KeyInit};
    let key = key_bytes(key_hex)?;
    let mut nonce = [0u8; 12];
    {
        let mut tmp = [0u8; 32];
        fill_random(&mut tmp);
        nonce.copy_from_slice(&tmp[..12]);
    }
    let cipher = aes_gcm::Aes256Gcm::new_from_slice(&key).map_err(|e| e.to_string())?;
    let data = std::fs::read(plain).map_err(|e| format!("Could not read index: {e}"))?;
    let ct = cipher
        .encrypt(aes_gcm::Nonce::from_slice(&nonce), data.as_ref())
        .map_err(|e| format!("Index encryption failed: {e}"))?;
    let mut out = Vec::with_capacity(ENC_MAGIC.len() + 12 + ct.len());
    out.extend_from_slice(ENC_MAGIC);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ct);
    let tmp_path = enc_path.with_extension("enc.tmp");
    std::fs::write(&tmp_path, &out).map_err(|e| format!("Could not write encrypted index: {e}"))?;
    std::fs::rename(&tmp_path, enc_path).map_err(|e| format!("Could not finalize encrypted index: {e}"))?;
    Ok(())
}

fn decrypt_file(enc_path: &Path, plain: &Path, key_hex: &str) -> Result<bool, String> {
    use aes_gcm::aead::{Aead, KeyInit};
    let raw = std::fs::read(enc_path).map_err(|e| format!("Could not read encrypted index: {e}"))?;
    if raw.len() < ENC_MAGIC.len() + 12 || &raw[..ENC_MAGIC.len()] != ENC_MAGIC {
        return Ok(false); // not our envelope (legacy plaintext handled by caller)
    }
    let key = key_bytes(key_hex)?;
    let cipher = aes_gcm::Aes256Gcm::new_from_slice(&key).map_err(|e| e.to_string())?;
    let nonce = &raw[ENC_MAGIC.len()..ENC_MAGIC.len() + 12];
    let pt = cipher
        .decrypt(aes_gcm::Nonce::from_slice(nonce), &raw[ENC_MAGIC.len() + 12..])
        .map_err(|e| format!("Could not unlock search index (wrong key or corrupt file): {e}"))?;
    std::fs::write(plain, &pt).map_err(|e| format!("Could not materialize index: {e}"))?;
    Ok(true)
}

fn fill_random(buf: &mut [u8]) {
    #[cfg(unix)]
    {
        use std::io::Read as _;
        if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
            if f.read_exact(buf).is_ok() {
                return;
            }
        }
    }
    let mut state: u64 = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9E3779B97F4A7C15)
        ^ ((std::process::id() as u64) << 32)
        ^ (buf.as_ptr() as u64);
    for b in buf.iter_mut() {
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        *b = (state.wrapping_mul(0x2545F4914F6CDD1D) >> 56) as u8;
    }
}

/// Wrapper whose Drop re-encrypts the plain DB and deletes the plaintext.
pub struct DbConn {
    conn: Connection,
    plain: PathBuf,
    enc: PathBuf,
    key: String,
}

impl std::ops::Deref for DbConn {
    type Target = Connection;
    fn deref(&self) -> &Connection {
        &self.conn
    }
}
impl std::ops::DerefMut for DbConn {
    fn deref_mut(&mut self) -> &mut Connection {
        &mut self.conn
    }
}
impl Drop for DbConn {
    fn drop(&mut self) {
        // Close the connection FIRST (Windows cannot delete/replace an open
        // SQLite file), then encrypt + remove the plain temp.
        let _ = self.conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
        let conn = std::mem::replace(&mut self.conn, Connection::open_in_memory().expect("infallible"));
        drop(conn);
        let _ = encrypt_file(&self.plain, &self.enc, &self.key);
        let _ = std::fs::remove_file(&self.plain);
    }
}

pub fn open_db() -> Result<DbConn, String> {
    let path = index_db_path().ok_or("No cache directory available.".to_string())?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let key = load_or_create_index_key()?;
    let plain = plain_db_path().ok_or("No cache directory available.".to_string())?;
    // Stale plain file from a crash: re-encrypt it, then remove.
    if plain.exists() {
        let _ = encrypt_file(&plain, &path, &key);
        let _ = std::fs::remove_file(&plain);
    }
    let exists = path.exists() && std::fs::metadata(&path).map(|m| m.len() > 0).unwrap_or(false);
    if exists && !db_file_is_plaintext(&path) {
        // Encrypted envelope: decrypt to plain temp for this session.
        decrypt_file(&path, &plain, &key)?;
    } else if exists && db_file_is_plaintext(&path) {
        // Legacy plaintext DB: adopt it as the plain file (will be encrypted on Drop).
        std::fs::rename(&path, &plain).map_err(|e| format!("Could not adopt legacy index: {e}"))?;
    }
    let conn = Connection::open(&plain).map_err(|e| format!("Could not open search index: {e}"))?;
    init_schema(&conn)?;
    Ok(DbConn { conn, plain, enc: path, key })
}

pub fn init_schema(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS entries(
           id INTEGER PRIMARY KEY,
           path TEXT NOT NULL,
           name TEXT NOT NULL,
           name_folded TEXT NOT NULL,
           stem_folded TEXT NOT NULL,
           path_folded TEXT NOT NULL,
           parent_folded TEXT NOT NULL DEFAULT '',
           ext TEXT NOT NULL DEFAULT '',
           kind TEXT NOT NULL DEFAULT 'other',
           is_dir INTEGER NOT NULL DEFAULT 0,
           is_package INTEGER NOT NULL DEFAULT 0,
           is_symlink INTEGER NOT NULL DEFAULT 0,
           is_hidden INTEGER NOT NULL DEFAULT 0,
           is_noise INTEGER NOT NULL DEFAULT 0,
           size INTEGER,
           mtime_ms INTEGER NOT NULL DEFAULT 0,
           depth INTEGER NOT NULL DEFAULT 0
         );
         CREATE UNIQUE INDEX IF NOT EXISTS idx_entries_path ON entries(path);
         CREATE INDEX IF NOT EXISTS idx_entries_parent ON entries(parent_folded);
         CREATE INDEX IF NOT EXISTS idx_entries_ext ON entries(ext);
         CREATE INDEX IF NOT EXISTS idx_entries_kind ON entries(kind);
         CREATE INDEX IF NOT EXISTS idx_entries_mtime ON entries(mtime_ms);
         CREATE INDEX IF NOT EXISTS idx_entries_size ON entries(size);
         CREATE INDEX IF NOT EXISTS idx_entries_noise ON entries(is_noise, is_hidden);
         CREATE VIRTUAL TABLE IF NOT EXISTS entries_fts USING fts5(name_folded, content='entries', content_rowid='id', tokenize='trigram');
         CREATE TRIGGER IF NOT EXISTS entries_ai AFTER INSERT ON entries BEGIN
           INSERT INTO entries_fts(rowid, name_folded) VALUES (new.id, new.name_folded);
         END;
         CREATE TRIGGER IF NOT EXISTS entries_ad AFTER DELETE ON entries BEGIN
           INSERT INTO entries_fts(entries_fts, rowid, name_folded) VALUES('delete', old.id, old.name_folded);
         END;
         CREATE TRIGGER IF NOT EXISTS entries_au AFTER UPDATE OF name_folded ON entries BEGIN
           INSERT INTO entries_fts(entries_fts, rowid, name_folded) VALUES('delete', old.id, old.name_folded);
           INSERT INTO entries_fts(rowid, name_folded) VALUES (new.id, new.name_folded);
         END;",
    )
    .map_err(|e| format!("Could not initialize search index: {e}"))?;
    // Content/metadata columns (#38/#39), added idempotently for existing
    // index files. "duplicate column name" is the expected no-op error.
    for (name, decl) in [
        ("body_folded", "TEXT NOT NULL DEFAULT ''"),
        ("source_folded", "TEXT NOT NULL DEFAULT ''"),
        ("camera_folded", "TEXT NOT NULL DEFAULT ''"),
        ("width_px", "INTEGER"),
        ("height_px", "INTEGER"),
        ("duration_s", "REAL"),
    ] {
        match conn.execute(&format!("ALTER TABLE entries ADD COLUMN {} {}", name, decl), []) {
            Ok(_) => {}
            Err(e) if e.to_string().contains("duplicate column") => {}
            Err(e) => return Err(format!("Could not migrate search index: {e}")),
        }
    }
    conn.execute_batch(
        "CREATE VIRTUAL TABLE IF NOT EXISTS body_fts USING fts5(body_folded, content='entries', content_rowid='id', tokenize='unicode61');
         CREATE TRIGGER IF NOT EXISTS body_ai AFTER INSERT ON entries BEGIN
           INSERT INTO body_fts(rowid, body_folded) VALUES (new.id, new.body_folded);
         END;
         CREATE TRIGGER IF NOT EXISTS body_ad AFTER DELETE ON entries BEGIN
           INSERT INTO body_fts(body_fts, rowid, body_folded) VALUES('delete', old.id, old.body_folded);
         END;
         CREATE TRIGGER IF NOT EXISTS body_au AFTER UPDATE OF body_folded ON entries BEGIN
           INSERT INTO body_fts(body_fts, rowid, body_folded) VALUES('delete', old.id, old.body_folded);
           INSERT INTO body_fts(rowid, body_folded) VALUES (new.id, new.body_folded);
         END;",
    )
    .map_err(|e| format!("Could not initialize content index: {e}"))?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexStatus {
    pub state: String, // idle | building | ready | error
    pub entries: i64,
    pub roots: Vec<String>,
    pub message: String,
    #[serde(default)]
    pub checkpoint: i64,
    #[serde(default)]
    pub watcher: String,
}

static STATUS: Mutex<Option<IndexStatus>> = Mutex::new(None);
static BUILDING: Mutex<bool> = Mutex::new(false);

static WATCHER_OK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn checkpoint_now() -> i64 {
    open_db()
        .and_then(|c| {
            c.query_row(
                "SELECT CAST(COALESCE((SELECT value FROM meta WHERE key='checkpoint'), '0') AS INTEGER)",
                [],
                |r| r.get::<_, i64>(0),
            )
            .map_err(|e| e.to_string())
        })
        .unwrap_or(0)
}

pub fn status() -> IndexStatus {
    if let Ok(g) = STATUS.lock() {
        if let Some(mut s) = g.clone() {
            s.checkpoint = checkpoint_now();
            s.watcher = if WATCHER_OK.load(std::sync::atomic::Ordering::Relaxed) { "ok".into() } else { "off".into() };
            return s;
        }
    }
    let count = open_db()
        .and_then(|c| c.query_row("SELECT COUNT(*) FROM entries", [], |r| r.get::<_, i64>(0)).map_err(|e| e.to_string()))
        .unwrap_or(0);
    IndexStatus {
        state: if count > 0 { "ready".into() } else { "idle".into() },
        entries: count,
        roots: default_roots(),
        message: String::new(),
        checkpoint: checkpoint_now(),
        watcher: if WATCHER_OK.load(std::sync::atomic::Ordering::Relaxed) { "ok".into() } else { "off".into() },
    }
}

fn set_status(s: IndexStatus) {
    if let Ok(mut g) = STATUS.lock() {
        *g = Some(s);
    }
}

pub fn default_roots() -> Vec<String> {
    let mut roots = Vec::new();
    if let Some(h) = dirs::home_dir() {
        roots.push(h.to_string_lossy().into_owned());
    }
    #[cfg(target_os = "macos")]
    roots.push("/Applications".to_string());
    roots
}

fn is_excluded(path: &Path, exclusions: &HashSet<String>) -> bool {
    // Whole-component, case-insensitive match (upstream IndexExclusions).
    for comp in path.components() {
        let s = comp.as_os_str().to_string_lossy().to_lowercase();
        if exclusions.contains(&s) {
            return true;
        }
    }
    false
}

pub fn build_index(exclusions: Vec<String>) -> Result<IndexStatus, String> {
    let mut guard = BUILDING.lock().map_err(|e| e.to_string())?;
    if *guard {
        return Ok(IndexStatus { state: "building".into(), entries: 0, roots: default_roots(), message: "Index build already running.".into(), checkpoint: 0, watcher: String::new() });
    }
    *guard = true;
    let result = build_index_inner(&exclusions);
    *guard = false;
    result
}

fn collect_rows_for_roots(roots: &[String], exclusions: &[String]) -> Vec<IndexRow> {
    let excl: HashSet<String> = exclusions.iter().take(100).map(|s| s.to_lowercase()).collect();
    let noise_roots: Vec<PathBuf> = dirs::home_dir()
        .map(|h| h.join("Library"))
        .into_iter()
        .collect();

    let mut rows: Vec<IndexRow> = Vec::new();
    for root in roots {
        let root_path = PathBuf::from(root);
        if !root_path.exists() {
            continue;
        }
        set_status(IndexStatus { state: "building".into(), entries: rows.len() as i64, roots: roots.to_vec(), message: format!("Indexing {root}…"), checkpoint: 0, watcher: String::new() });
        scan_dir(&root_path, &root_path, 0, false, false, &excl, &noise_roots, &mut rows);
    }

    // Folder sizes: aggregate bottom-up (children have larger depth; sort desc depth).
    let mut idx: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for (i, r) in rows.iter().enumerate() {
        idx.insert(r.path_folded.clone(), i);
    }
    let order: Vec<usize> = {
        let mut v: Vec<usize> = (0..rows.len()).collect();
        v.sort_by_key(|&i| -(rows[i].depth));
        v
    };
    for &i in &order {
        if rows[i].is_dir {
            let prefix = format!("{}/", rows[i].path_folded.trim_end_matches('/'));
            let mut sum: i64 = 0;
            let mut known = false;
            for r in rows.iter() {
                if r.path_folded.starts_with(&prefix) {
                    if let Some(s) = r.size {
                        sum += s;
                        known = true;
                    }
                }
            }
            if known {
                rows[i].size = Some(sum);
            }
        }
    }
    rows
}

fn upsert_row(tx: &rusqlite::Transaction<'_>, r: &IndexRow) -> Result<(), String> {
    let stem = r.name.rsplit_once('.').map(|(a, _)| a).unwrap_or(&r.name).to_string();
    tx.execute(
        "INSERT INTO entries(path,name,name_folded,stem_folded,path_folded,parent_folded,ext,kind,is_dir,is_package,is_symlink,is_hidden,is_noise,size,mtime_ms,depth,body_folded,source_folded,camera_folded,width_px,height_px,duration_s) \
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22) \
         ON CONFLICT(path) DO UPDATE SET name=excluded.name,name_folded=excluded.name_folded,stem_folded=excluded.stem_folded,path_folded=excluded.path_folded,parent_folded=excluded.parent_folded,ext=excluded.ext,kind=excluded.kind,is_dir=excluded.is_dir,is_package=excluded.is_package,is_symlink=excluded.is_symlink,is_hidden=excluded.is_hidden,is_noise=excluded.is_noise,size=excluded.size,mtime_ms=excluded.mtime_ms,depth=excluded.depth,body_folded=excluded.body_folded,source_folded=excluded.source_folded,camera_folded=excluded.camera_folded,width_px=excluded.width_px,height_px=excluded.height_px,duration_s=excluded.duration_s",
        params![r.path, r.name, r.name_folded, fold(&stem), r.path_folded, r.parent_folded, r.ext, r.kind, r.is_dir as i32, r.is_package as i32, r.is_symlink as i32, r.is_hidden as i32, r.is_noise as i32, r.size, r.mtime_ms, r.depth, r.body_folded, r.source_folded, r.camera_folded, r.width_px, r.height_px, r.duration_s],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn build_index_inner(exclusions: &[String]) -> Result<IndexStatus, String> {
    let roots = default_roots();
    let rows = collect_rows_for_roots(&roots, exclusions);
    let mut conn = open_db()?;
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    tx.execute("DELETE FROM entries", []).map_err(|e| e.to_string())?;
    for r in &rows {
        upsert_row(&tx, r)?;
    }
    tx.execute(
        "INSERT INTO meta(key,value) VALUES('built_at', strftime('%s','now')) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        [],
    )
    .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;

    let st = IndexStatus {
        state: "ready".into(),
        entries: rows.len() as i64,
        roots,
        message: "Index ready.".into(),
        checkpoint: 0,
        watcher: String::new(),
    };
    set_status(st.clone());
    Ok(st)
}

/* ---------------- full reconcile (IMP-041) ---------------- */

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReconcileReport {
    pub added: usize,
    pub updated: usize,
    pub removed: usize,
    pub entries: i64,
}

/// Diff a scanned row set against the index and apply only the differences
/// (added / changed / removed paths) in one transaction. Folder sizes are
/// part of the row set, so a changed descendant also marks its ancestors
/// updated.
pub fn reconcile_conn(conn: &mut Connection, rows: &[IndexRow]) -> Result<ReconcileReport, String> {
    let existing: std::collections::HashMap<String, (Option<i64>, i64, String)> = {
        let mut stmt = conn.prepare("SELECT path, size, mtime_ms, name FROM entries").map_err(|e| e.to_string())?;
        let mapped = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    (r.get::<_, Option<i64>>(1)?, r.get::<_, i64>(2)?, r.get::<_, String>(3)?),
                ))
            })
            .map_err(|e| e.to_string())?;
        let mut map = std::collections::HashMap::new();
        for row in mapped.flatten() {
            map.insert(row.0, row.1);
        }
        map
    };
    let new_paths: HashSet<&str> = rows.iter().map(|r| r.path.as_str()).collect();
    let mut added = 0usize;
    let mut updated = 0usize;
    let mut removed = 0usize;
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    for path in existing.keys() {
        if !new_paths.contains(path.as_str()) {
            tx.execute("DELETE FROM entries WHERE path = ?1", params![path]).map_err(|e| e.to_string())?;
            removed += 1;
        }
    }
    for r in rows {
        match existing.get(&r.path) {
            None => {
                upsert_row(&tx, r)?;
                added += 1;
            }
            Some((size, mtime, name)) => {
                if *size != r.size || *mtime != r.mtime_ms || name != &r.name {
                    upsert_row(&tx, r)?;
                    updated += 1;
                }
            }
        }
    }
    tx.execute(
        "INSERT INTO meta(key,value) VALUES('reconciled_at', strftime('%s','now')) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        [],
    )
    .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    let entries: i64 = conn.query_row("SELECT COUNT(*) FROM entries", [], |r| r.get(0)).map_err(|e| e.to_string())?;
    Ok(ReconcileReport { added, updated, removed, entries })
}

/// Full reconcile: rescan all roots from disk and diff against the index.
/// Picks up changes missed while the watcher was not running (app closed,
/// dropped events) without rebuilding from scratch.
pub fn reconcile_index(exclusions: Vec<String>) -> Result<ReconcileReport, String> {
    let mut guard = BUILDING.lock().map_err(|e| e.to_string())?;
    if *guard {
        return Err("Index build already running.".into());
    }
    *guard = true;
    let result = (|| {
        let roots = default_roots();
        let rows = collect_rows_for_roots(&roots, &exclusions);
        let mut conn = open_db()?;
        let rep = reconcile_conn(&mut conn, &rows)?;
        let st = IndexStatus {
            state: "ready".into(),
            entries: rep.entries,
            roots,
            message: "Index reconciled.".into(),
            checkpoint: 0,
            watcher: String::new(),
        };
        set_status(st);
        Ok(rep)
    })();
    *guard = false;
    result
}

#[allow(clippy::too_many_arguments)]
fn scan_dir(
    dir: &Path,
    root: &Path,
    depth: i32,
    parent_hidden: bool,
    parent_noise: bool,
    exclusions: &HashSet<String>,
    noise_roots: &[PathBuf],
    rows: &mut Vec<IndexRow>,
) {
    let reader = match std::fs::read_dir(dir) {
        Ok(r) => r,
        Err(_) => return,
    };
    let in_library = noise_roots.iter().any(|n| dir.starts_with(n));
    for item in reader.flatten() {
        let path = item.path();
        let name = item.file_name().to_string_lossy().into_owned();
        let lower = name.to_lowercase();
        if depth > 0 && SKIP_DIRS.contains(&lower.as_str()) && ![".git"].contains(&lower.as_str()) {
            // node_modules/target/.cache pruned entirely at index time is wrong for
            // upstream (they are noise, not excluded) — so only prune nothing here;
            // handled by is_noise below. Kept for clarity, no continue.
        }
        if is_excluded(&path, exclusions) {
            continue;
        }
        let meta = match std::fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(_) => continue,
        };
        let is_symlink = meta.file_type().is_symlink();
        let is_dir = meta.is_dir() && !is_symlink;
        let hidden = parent_hidden || name.starts_with('.');
        let noise_name = NOISE_NAMES.contains(&name.as_str());
        let is_noise = parent_noise || in_library || noise_name;
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let is_package = is_dir && (ext == "app" || ext == "framework" || ext == "bundle");
        let mtime_ms = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let size = if is_dir {
            None
        } else {
            Some(meta.len() as i64)
        };
        let path_str = path.to_string_lossy().into_owned();
        let parent_str = dir.to_string_lossy().into_owned();
        let enrich = enrich_entry(&path, &ext, is_dir, is_symlink, hidden, is_noise, size);
        rows.push(IndexRow {
            path: path_str.clone(),
            name: name.clone(),
            name_folded: fold(&name),
            path_folded: fold(&path_str.replace('\\', "/")),
            ext: ext.clone(),
            kind: kind_of(&ext).to_string(),
            is_dir,
            is_package,
            is_symlink,
            is_hidden: hidden,
            is_noise,
            size,
            mtime_ms,
            depth: depth + 1,
            parent_folded: fold(&parent_str.replace('\\', "/")),
            body_folded: enrich.body_folded,
            source_folded: enrich.source_folded,
            camera_folded: enrich.camera_folded,
            width_px: enrich.width_px,
            height_px: enrich.height_px,
            duration_s: enrich.duration_s,
        });
        if is_dir {
            scan_dir(&path, root, depth + 1, hidden, is_noise, exclusions, noise_roots, rows);
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ParsedQuery {
    pub terms: Vec<String>,
    pub excludes: Vec<String>,
    pub exts: Vec<String>,
    pub kinds: Vec<String>,
    pub min_size: Option<i64>,
    pub max_size: Option<i64>,
    pub min_mtime: Option<i64>,
    pub max_mtime: Option<i64>,
    pub scope_path: Option<String>,
    pub scope_name: Option<String>,
    pub regex_raw: Option<String>,
    pub case_sensitive: bool,
    pub include_hidden: bool,
    pub include_noise: bool,
    /// Folded camera substring conditions (`camera:`/`device:`).
    pub cameras: Vec<String>,
    pub min_width: Option<i64>,
    pub max_width: Option<i64>,
    pub min_height: Option<i64>,
    pub max_height: Option<i64>,
    pub min_duration_s: Option<f64>,
    pub max_duration_s: Option<f64>,
    /// Folded download-source substring conditions (`source:`/`from:`, #39).
    pub sources: Vec<String>,
    /// Plain-words-only query: name hits, then content hits merged after
    /// (upstream `searchesContent`). False when any explicit filter, scope,
    /// regex, case: mode, or leading-dot term is present.
    pub searches_content: bool,
}

pub fn split_terms(q: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_q = false;
    let mut chars = q.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => in_q = !in_q,
            '\\' if in_q && matches!(chars.peek(), Some('"') | Some('\\')) => {
                cur.push(chars.next().unwrap());
            }
            ' ' | '\t' if !in_q => {
                if !cur.is_empty() {
                    out.push(cur.clone());
                    cur.clear();
                }
            }
            _ => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn parse_size_bound(s: &str) -> Option<i64> {
    let s = s.trim().to_lowercase();
    let units: [(&str, i64); 10] = [
        ("tib", 1 << 40), ("tb", 1_000_000_000_000),
        ("gib", 1 << 30), ("gb", 1_000_000_000),
        ("mib", 1 << 20), ("mb", 1_000_000),
        ("kib", 1 << 10), ("kb", 1000),
        ("b", 1),
        ("", 1),
    ];
    let num_end = s.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(s.len());
    let (num, unit) = s.split_at(num_end);
    let v: f64 = num.parse().ok()?;
    for (u, mult) in units {
        if unit == u {
            return Some((v * mult as f64) as i64);
        }
    }
    None
}

fn parse_modified_bound(spec: &str, now_ms: i64) -> (Option<i64>, Option<i64>) {
    let day = 86_400_000i64;
    let start_of_day = now_ms - (now_ms % day);
    match spec.to_lowercase().as_str() {
        "today" => (Some(start_of_day), None),
        "yesterday" => (Some(start_of_day - day), Some(start_of_day)),
        "thisweek" | "week" => (Some(now_ms - 7 * day), None),
        "thismonth" | "month" => (Some(now_ms - 30 * day), None),
        _ => {
            if let Some(rest) = spec.strip_prefix('<') {
                if let Some(n) = rest.strip_suffix('d') {
                    if let Ok(d) = n.parse::<i64>() {
                        return (Some(now_ms - d * day), None);
                    }
                }
            }
            if let Some(rest) = spec.strip_prefix('>') {
                if let Some(n) = rest.strip_suffix('d') {
                    if let Ok(d) = n.parse::<i64>() {
                        return (None, Some(now_ms - d * day));
                    }
                }
            }
            if let Some((a, b)) = spec.split_once("..") {
                let pa = parse_date_ms(a.trim());
                let pb = parse_date_ms(b.trim());
                return (pa, pb);
            }
            if let Some(d) = parse_date_ms(spec) {
                if spec.len() == 4 {
                    // whole year
                    let y = spec.parse::<i64>().unwrap_or(1970);
                    let start = days_from_civil(y, 1, 1) * day;
                    return (Some(start), Some(start + 365 * day));
                }
                return (Some(d), Some(d + day));
            }
            (None, None)
        }
    }
}

fn days_from_civil(y_in: i64, m: u32, d: u32) -> i64 {
    // Howard Hinnant days_from_civil (days since 1970-01-01 offset handled by +719468).
    let y = if m <= 2 { y_in - 1 } else { y_in };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = ((m + 9) % 12) as i64;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn parse_date_ms(s: &str) -> Option<i64> {
    let mut parts = s.split('-');
    let y: i64 = parts.next()?.parse().ok()?;
    let m: u32 = parts.next()?.parse().ok()?;
    let d: u32 = parts.next()?.parse().ok()?;
    Some(days_from_civil(y, m, d) * 86_400_000)
}

const KIND_VALUES: &[(&str, &str)] = &[
    ("folder", "folder"), ("folders", "folder"), ("dir", "folder"), ("directory", "folder"), ("directories", "folder"),
    ("file", "file"), ("files", "file"),
    ("image", "image"), ("images", "image"), ("photo", "image"), ("photos", "image"), ("picture", "image"), ("pictures", "image"), ("pic", "image"),
    ("video", "video"), ("videos", "video"), ("movie", "video"), ("movies", "video"),
    ("audio", "audio"), ("music", "audio"), ("sound", "audio"), ("song", "audio"), ("songs", "audio"),
    ("doc", "document"), ("docs", "document"), ("document", "document"), ("documents", "document"), ("text", "document"),
    ("book", "book"), ("books", "book"), ("ebook", "book"), ("ebooks", "book"),
    ("comic", "comic"), ("comics", "comic"),
    ("code", "code"), ("source", "code"), ("src", "code"),
    ("archive", "archive"), ("archives", "archive"), ("zip", "archive"), ("compressed", "archive"),
    ("app", "app"), ("apps", "app"), ("application", "app"), ("applications", "app"),
    ("spreadsheet", "spreadsheet"), ("spreadsheets", "spreadsheet"),
    ("presentation", "presentation"), ("presentations", "presentation"), ("slides", "presentation"),
    ("diskimage", "diskimage"), ("diskimages", "diskimage"),
    ("pdf", "pdf"), ("pdfs", "pdf"),
];

fn size_word_range(w: &str) -> Option<(Option<i64>, Option<i64>)> {
    match w {
        "empty" => Some((Some(0), Some(0))),
        "tiny" => Some((None, Some(10_000))),
        "small" => Some((None, Some(1_000_000))),
        "medium" => Some((Some(1_000_000), Some(100_000_000))),
        "large" => Some((Some(100_000_000), Some(1_000_000_000))),
        "huge" => Some((Some(1_000_000_000), None)),
        _ => None,
    }
}

/// `width:`/`height:` bound: optional comparator + integer (optional `px`).
/// Plain value means exact. Returns (min, max).
fn parse_dimension_bound(spec: &str) -> (Option<i64>, Option<i64>) {
    let s = spec.trim().to_lowercase();
    let s = s.strip_suffix("px").unwrap_or(&s);
    let (op, num) = if let Some(rest) = s.strip_prefix(">=") {
        (">=", rest)
    } else if let Some(rest) = s.strip_prefix("<=") {
        ("<=", rest)
    } else if let Some(rest) = s.strip_prefix('>') {
        (">", rest)
    } else if let Some(rest) = s.strip_prefix('<') {
        ("<", rest)
    } else {
        ("=", s)
    };
    let Ok(v) = num.trim().parse::<i64>() else {
        return (None, None);
    };
    match op {
        ">=" => (Some(v), None),
        "<=" => (None, Some(v)),
        ">" => (Some(v + 1), None),
        "<" => (None, Some(v - 1)),
        _ => (Some(v), Some(v)),
    }
}

/// `duration:`/`length:` bound to seconds: optional comparator + number with
/// optional unit (`s`, `sec`, `m`, `min`, `h`, `hr`, …). Plain = exact.
/// Returns (min_s, max_s).
fn parse_duration_bound(spec: &str) -> (Option<f64>, Option<f64>) {
    let s = spec.trim().to_lowercase();
    let (op, num) = if let Some(rest) = s.strip_prefix(">=") {
        (">=", rest)
    } else if let Some(rest) = s.strip_prefix("<=") {
        ("<=", rest)
    } else if let Some(rest) = s.strip_prefix('>') {
        (">", rest)
    } else if let Some(rest) = s.strip_prefix('<') {
        ("<", rest)
    } else {
        ("=", s.as_str())
    };
    let mult = |unit: &str| -> Option<f64> {
        match unit {
            "" | "s" | "sec" | "secs" | "second" | "seconds" => Some(1.0),
            "m" | "min" | "mins" | "minute" | "minutes" => Some(60.0),
            "h" | "hr" | "hrs" | "hour" | "hours" => Some(3600.0),
            _ => None,
        }
    };
    let num = num.trim();
    let num_end = num.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(num.len());
    let (digits, unit) = num.split_at(num_end);
    let (Ok(v), Some(m)) = (digits.parse::<f64>(), mult(unit.trim())) else {
        return (None, None);
    };
    let secs = v * m;
    match op {
        ">=" | ">" => (Some(secs), None),
        "<=" | "<" => (None, Some(secs)),
        _ => (Some(secs), Some(secs)),
    }
}

pub fn parse_query(raw: &str) -> ParsedQuery {
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let mut q = ParsedQuery::default();
    for tok in split_terms(raw) {
        let lower = tok.to_lowercase();
        if let Some(v) = lower.strip_prefix("ext:").or_else(|| lower.strip_prefix("extension:")) {
            q.exts.extend(v.split([';', ',', '|']).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()));
            continue;
        }
        if let Some(v) = lower.strip_prefix("kind:").or_else(|| lower.strip_prefix("type:")).or_else(|| lower.strip_prefix("is:")) {
            match KIND_VALUES.iter().find(|(k, _)| *k == v) {
                Some((_, canon)) => q.kinds.push(canon.to_string()),
                None => q.exts.push(v.to_string()),
            }
            continue;
        }
        if let Some(v) = lower.strip_prefix("size:") {
            if let Some((lo, hi)) = size_word_range(v) {
                if q.min_size.is_none() { q.min_size = lo; }
                if q.max_size.is_none() { q.max_size = hi; }
            } else if let Some((a, b)) = v.split_once("..") {
                q.min_size = parse_size_bound(a);
                q.max_size = parse_size_bound(b);
            } else if let Some(rest) = v.strip_prefix(">=") {
                q.min_size = parse_size_bound(rest);
            } else if let Some(rest) = v.strip_prefix("<=") {
                q.max_size = parse_size_bound(rest);
            } else if let Some(rest) = v.strip_prefix('>') {
                q.min_size = parse_size_bound(rest).map(|x| x + 1);
            } else if let Some(rest) = v.strip_prefix('<') {
                q.max_size = parse_size_bound(rest).map(|x| x - 1);
            } else {
                let x = parse_size_bound(v);
                q.min_size = x;
                q.max_size = x;
            }
            continue;
        }
        if let Some(v) = lower
            .strip_prefix("modified:")
            .or_else(|| lower.strip_prefix("mod:"))
            .or_else(|| lower.strip_prefix("date:"))
            .or_else(|| lower.strip_prefix("dm:"))
        {
            let (lo, hi) = parse_modified_bound(v, now_ms);
            q.min_mtime = lo;
            q.max_mtime = hi;
            continue;
        }
        if let Some(v) = lower.strip_prefix("camera:").or_else(|| lower.strip_prefix("device:")) {
            if !v.is_empty() {
                q.cameras.push(fold(v));
            }
            continue;
        }
        if let Some(v) = lower.strip_prefix("width:") {
            let (lo, hi) = parse_dimension_bound(v);
            q.min_width = lo;
            q.max_width = hi;
            continue;
        }
        if let Some(v) = lower.strip_prefix("height:") {
            let (lo, hi) = parse_dimension_bound(v);
            q.min_height = lo;
            q.max_height = hi;
            continue;
        }
        if let Some(v) = lower.strip_prefix("duration:").or_else(|| lower.strip_prefix("length:")) {
            let (lo, hi) = parse_duration_bound(v);
            q.min_duration_s = lo;
            q.max_duration_s = hi;
            continue;
        }
        if let Some(v) = lower.strip_prefix("source:").or_else(|| lower.strip_prefix("from:")) {
            if !v.is_empty() {
                q.sources.push(fold(v));
            }
            continue;
        }
        if tok.to_lowercase().starts_with("in:") {
            let v = &tok[3..];
            if v.starts_with('/') || v.starts_with('~') || v.contains('/') || v.contains('\\') {
                let expanded = if let Some(rest) = v.strip_prefix('~') {
                    dirs::home_dir()
                        .map(|h| h.join(rest.trim_start_matches('/')).to_string_lossy().into_owned())
                        .unwrap_or_else(|| v.to_string())
                } else {
                    v.to_string()
                };
                q.scope_path = Some(expanded);
            } else {
                q.scope_name = Some(fold(v));
            }
            continue;
        }
        if let Some(v) = lower.strip_prefix("regex:").or_else(|| lower.strip_prefix("re:")) {
            if v.chars().count() <= 500 {
                q.regex_raw = Some(if q.case_sensitive { tok[tok.to_lowercase().find(':').unwrap() + 1..].to_string() } else { v.to_string() });
            }
            continue;
        }
        if lower == "case:" || lower == "case:yes" || lower == "case:on" || lower == "case:match" || lower == "case:sensitive" {
            q.case_sensitive = true;
            continue;
        }
        if lower.starts_with("case:") {
            continue;
        }
        if let Some(stripped) = tok.strip_prefix('!').or_else(|| tok.strip_prefix('-')) {
            if !stripped.is_empty() {
                q.excludes.push(fold(stripped));
            }
            continue;
        }
        if let Some(rest) = tok.strip_prefix("*.") {
            if !rest.contains('*') {
                let parts: Vec<&str> = rest.split('.').collect();
                q.exts.push(parts.last().unwrap_or(&"").to_lowercase());
                if parts.len() > 1 {
                    q.terms.push(fold(&parts[..parts.len() - 1].join(".")));
                }
            }
            continue;
        }
        // Plain term (may be a/b path term — handled in matching via terms containing '/').
        q.terms.push(tok.clone());
    }

    // Inclusion rules (upstream finish()).
    let noise_words = ["library", "node_modules", "caches", "deriveddata", "pods", ".git"];
    let build_words = ["target", "dist", "build", "bin", "obj", "out", "coverage"];
    let mut include_hidden = false;
    let mut include_noise = false;
    for t in &q.terms {
        if t.starts_with('.') {
            include_hidden = true;
        }
        if noise_words.contains(&fold(t).as_str()) {
            include_noise = true;
        }
        for part in t.split('/') {
            if part.starts_with('.') {
                include_hidden = true;
            }
        }
    }
    if let Some(sn) = &q.scope_name {
        if sn.starts_with('.') || noise_words.contains(&sn.as_str()) {
            include_hidden = true;
        }
        if noise_words.contains(&sn.as_str()) {
            include_noise = true;
        }
        if build_words.contains(&sn.as_str()) {
            include_noise = true;
        }
    }
    q.include_hidden = include_hidden;
    q.include_noise = include_noise;
    // Upstream searchesContent gate: plain words only. Any explicit filter,
    // scope, regex, case: mode, metadata condition, or leading-dot term
    // makes the query name-only.
    q.searches_content = !q.terms.is_empty()
        && q.exts.is_empty()
        && q.kinds.is_empty()
        && q.min_size.is_none()
        && q.max_size.is_none()
        && q.min_mtime.is_none()
        && q.max_mtime.is_none()
        && q.scope_path.is_none()
        && q.scope_name.is_none()
        && q.regex_raw.is_none()
        && !q.case_sensitive
        && q.cameras.is_empty()
        && q.sources.is_empty()
        && q.min_width.is_none()
        && q.max_width.is_none()
        && q.min_height.is_none()
        && q.max_height.is_none()
        && q.min_duration_s.is_none()
        && q.max_duration_s.is_none()
        && !q.terms.iter().any(|t| t.starts_with('.'));
    q
}

fn position_score(term_folded: &str, name_folded: &str, name_raw: &str, case_sensitive: bool) -> i64 {
    let (needle, hay) = if case_sensitive {
        (term_folded.to_string(), name_raw.to_string())
    } else {
        (term_folded.to_string(), name_folded.to_string())
    };
    if hay == needle {
        return 120;
    }
    if hay.starts_with(&needle) {
        return 70;
    }
    // After space - _ . boundary.
    let bytes = hay.as_bytes();
    let nb = needle.as_bytes();
    if nb.len() <= bytes.len() {
        for i in 0..=bytes.len() - nb.len() {
            if &bytes[i..i + nb.len()] == nb {
                if i == 0 {
                    return 70;
                }
                let prev = bytes[i - 1] as char;
                if matches!(prev, ' ' | '-' | '_' | '.') {
                    return 45;
                }
                return 20;
            }
        }
    }
    0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchHit {
    pub entry: Entry,
    pub score: i64,
    /// Snippet around the first content match (content hits only; from the
    /// folded body text, so case/diacritics are normalized).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snippet: Option<String>,
}

/// Content ("by content") hits for plain-word queries (#38): candidates via
/// the body FTS (or an instr scan for <3-char terms), verified in Rust so
/// every term must appear in the extracted body. Path terms (`a/b`) are
/// name-side semantics and never produce content hits.
fn content_search(conn: &Connection, q: &ParsedQuery, now_ms: i64) -> Result<Vec<SearchHit>, String> {
    if q.terms.is_empty() || q.terms.iter().any(|t| t.contains('/')) {
        return Ok(Vec::new());
    }
    let folded: Vec<String> = q.terms.iter().map(|t| fold(t)).filter(|t| !t.is_empty()).collect();
    if folded.is_empty() {
        return Ok(Vec::new());
    }
    let first = &folded[0];
    let (mut sql, binds): (String, Vec<rusqlite::types::Value>) = if first.chars().count() >= 3 {
        (
            String::from(
                "SELECT e.path,e.name,e.ext,e.is_dir,e.is_package,e.is_symlink,e.size,e.mtime_ms,e.depth,e.body_folded \
                 FROM entries e JOIN body_fts f ON f.rowid = e.id WHERE body_fts MATCH ?1",
            ),
            vec![rusqlite::types::Value::Text(format!("\"{}\"", first.replace('"', "")))],
        )
    } else {
        (
            String::from(
                "SELECT e.path,e.name,e.ext,e.is_dir,e.is_package,e.is_symlink,e.size,e.mtime_ms,e.depth,e.body_folded \
                 FROM entries e WHERE instr(e.body_folded, ?1) > 0",
            ),
            vec![rusqlite::types::Value::Text(first.clone())],
        )
    };
    if !q.include_hidden {
        sql.push_str(" AND e.is_hidden = 0");
    }
    if !q.include_noise {
        sql.push_str(" AND e.is_noise = 0");
    }
    sql.push_str(" AND e.is_dir = 0 AND e.body_folded <> '' LIMIT 2000");
    let mut stmt = conn.prepare(&sql).map_err(|e| format!("Content search failed: {e}"))?;
    let rows = stmt
        .query_map(rusqlite::params_from_iter(binds.iter()), |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, i64>(5)?,
                row.get::<_, Option<i64>>(6)?,
                row.get::<_, i64>(7)?,
                row.get::<_, i64>(8)?,
                row.get::<_, String>(9)?,
            ))
        })
        .map_err(|e| e.to_string())?;
    let mut hits: Vec<SearchHit> = Vec::new();
    for r in rows.flatten() {
        let (path, name, ext, is_dir, is_package, _sym, size, mtime_ms, depth, body) = r;
        if !folded.iter().all(|t| body.contains(t.as_str())) {
            continue;
        }
        if q.excludes.iter().any(|ex| body.contains(ex.as_str())) {
            continue;
        }
        let snippet = body
            .find(first.as_str())
            .map(|pos| {
                let start_char = body[..pos].chars().count().saturating_sub(60);
                let text: String = body.chars().skip(start_char).take(160).collect();
                text.split_whitespace().collect::<Vec<_>>().join(" ")
            });
        let mut score: i64 = 400;
        let age = now_ms - mtime_ms;
        if age < 86_400_000 {
            score += 12;
        } else if age < 7 * 86_400_000 {
            score += 8;
        } else if age < 30 * 86_400_000 {
            score += 4;
        }
        if is_package == 1 {
            score += 10;
        } else if is_dir == 1 {
            score += 4;
        }
        score -= depth * 2 + (name.chars().count() as i64) / 6;
        hits.push(SearchHit {
            entry: Entry {
                name,
                path,
                is_dir: is_dir == 1,
                is_symlink: _sym == 1,
                size: size.map(|v| v.max(0) as u64),
                modified_ms: Some(mtime_ms as i128),
                extension: if ext.is_empty() { None } else { Some(ext) },
                created_ms: None,
                child_count: None,
                width: None,
                height: None,
            },
            score,
            snippet,
        });
    }
    hits.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.entry.path.cmp(&b.entry.path)));
    Ok(hits)
}

/// Large Files finder (upstream sidebar entry = size>500MB search; shipped as
/// a dedicated ordered query). Files only, hidden/noise excluded by default.
pub fn large_files(min_size_exclusive: i64, limit: usize) -> Result<Vec<Entry>, String> {
    let conn = open_db()?;
    let mut stmt = conn
        .prepare(
            "SELECT path,name,ext,size,mtime_ms,is_dir,is_package,is_symlink FROM entries \
             WHERE is_dir = 0 AND size > ?1 AND is_hidden = 0 AND is_noise = 0 ORDER BY size DESC, path ASC LIMIT ?2",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![min_size_exclusive, limit as i64], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<i64>>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, i64>(5)?,
                row.get::<_, i64>(6)?,
                row.get::<_, i64>(7)?,
            ))
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for r in rows.flatten() {
        out.push(Entry {
            name: r.1,
            path: r.0,
            is_dir: r.5 == 1,
            is_symlink: r.7 == 1,
            size: r.3.map(|v| v.max(0) as u64),
            modified_ms: Some(r.4 as i128),
            extension: if r.2.is_empty() { None } else { Some(r.2) },
            created_ms: None,
            child_count: None,
            width: None,
            height: None,
        });
    }
    Ok(out)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DuplicateGroup {
    pub size: u64,
    pub paths: Vec<String>,
    pub reclaimable: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DuplicatesResult {
    pub groups: Vec<DuplicateGroup>,
    pub total_groups: i64,
    pub total_reclaimable: u64,
}

/// Duplicates: same-size candidates >= 1MB, quick hash (first+last 64KiB),
/// then full SHA-256 streaming. Keeper = first sorted path (never auto-selected
/// by callers). Hash verification: regular file, no-follow, size unchanged.
pub fn find_duplicates(min_size: i64, max_groups: usize) -> Result<DuplicatesResult, String> {
    use sha2::{Digest, Sha256};
    use std::io::Read as _;
    let conn = open_db()?;
    let mut by_size: std::collections::HashMap<i64, Vec<String>> = std::collections::HashMap::new();
    {
        let mut stmt = conn
            .prepare(
                "SELECT path, size FROM entries WHERE is_dir = 0 AND is_symlink = 0 AND is_noise = 0 AND is_hidden = 0 AND size >= ?1 ORDER BY path ASC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt.query_map(params![min_size], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))).map_err(|e| e.to_string())?;
        for r in rows.flatten() {
            by_size.entry(r.1).or_default().push(r.0);
        }
    }
    let quick_hash = |p: &Path| -> Option<String> {
        let mut f = std::fs::File::open(p).ok()?;
        let len = f.metadata().ok()?.len();
        let mut h = Sha256::new();
        let head_take = len.min(65536);
        let mut buf = vec![0u8; head_take as usize];
        f.read_exact(&mut buf).ok()?;
        h.update(&buf);
        if len > 131072 {
            use std::io::{Seek, SeekFrom};
            f.seek(SeekFrom::Start(len - 65536)).ok()?;
            let mut tail = vec![0u8; 65536];
            f.read_exact(&mut tail).ok()?;
            h.update(&tail);
        }
        Some(format!("{:x}", h.finalize()))
    };
    let full_hash = |p: &Path| -> Option<String> {
        let mut f = std::fs::File::open(p).ok()?;
        if !f.metadata().ok()?.is_file() {
            return None;
        }
        let mut h = Sha256::new();
        let mut buf = vec![0u8; 1 << 20];
        loop {
            let n = f.read(&mut buf).ok()?;
            if n == 0 {
                break;
            }
            h.update(&buf[..n]);
        }
        Some(format!("{:x}", h.finalize()))
    };
    let mut groups: Vec<DuplicateGroup> = Vec::new();
    let mut total_reclaimable: u64 = 0;
    let mut sizes_sorted: Vec<i64> = by_size.keys().cloned().collect();
    sizes_sorted.sort_unstable_by(|a, b| b.cmp(a));
    for size in sizes_sorted {
        let paths = by_size.remove(&size).unwrap_or_default();
        if paths.len() < 2 {
            continue;
        }
        // Dedupe hardlinks by canonical path identity is out of scope v1;
        // same-size different-content splits by quick hash first.
        let mut by_quick: std::collections::HashMap<String, Vec<String>> = std::collections::HashMap::new();
        for p in &paths {
            if let Some(qh) = quick_hash(Path::new(p)) {
                by_quick.entry(qh).or_default().push(p.clone());
            }
        }
        for (_qh, cands) in by_quick {
            if cands.len() < 2 {
                continue;
            }
            let mut by_full: std::collections::HashMap<String, Vec<String>> = std::collections::HashMap::new();
            for p in &cands {
                let meta = match std::fs::symlink_metadata(p) {
                    Ok(m) if m.is_file() && !m.file_type().is_symlink() => m,
                    _ => continue,
                };
                if meta.len() as i64 != size {
                    continue;
                }
                if let Some(fh) = full_hash(Path::new(p)) {
                    by_full.entry(fh).or_default().push(p.clone());
                }
            }
            for (_fh, exact) in by_full {
                if exact.len() < 2 {
                    continue;
                }
                let mut sorted = exact.clone();
                sorted.sort();
                let reclaim = (size as u64) * ((sorted.len() - 1) as u64);
                total_reclaimable = total_reclaimable.saturating_add(reclaim);
                groups.push(DuplicateGroup { size: size as u64, paths: sorted, reclaimable: reclaim });
            }
        }
    }
    groups.sort_by(|a, b| b.reclaimable.cmp(&a.reclaimable));
    let total_groups = groups.len() as i64;
    groups.truncate(max_groups.max(1));
    Ok(DuplicatesResult { groups, total_groups, total_reclaimable })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResult {
    pub hits: Vec<SearchHit>,
    pub total: i64,
    pub chips: Vec<String>,
}

/// Deterministic plain-English interpreter subset (upstream QueryInterpreter).
/// Only applies when the explicit parse found no filters. Returns a rewritten
/// query string plus chip labels, or None when nothing interpretable was found.
pub fn interpret_plain_english(raw: &str) -> Option<(String, Vec<String>)> {
    let lower = raw.to_lowercase();
    let explicit = parse_query(raw);
    let has_explicit = !explicit.exts.is_empty()
        || !explicit.kinds.is_empty()
        || explicit.min_size.is_some()
        || explicit.max_size.is_some()
        || explicit.min_mtime.is_some()
        || explicit.scope_path.is_some()
        || explicit.regex_raw.is_some()
        || !explicit.cameras.is_empty()
        || !explicit.sources.is_empty()
        || explicit.min_width.is_some()
        || explicit.min_height.is_some()
        || explicit.min_duration_s.is_some();
    if has_explicit {
        return None;
    }
    let mut parts: Vec<String> = Vec::new();
    let mut chips: Vec<String> = Vec::new();
    let mut consumed = lower.clone();

    // "videos longer than 10 minutes" → duration condition. Runs before the
    // size regex so "than 10" is never misread as a byte size.
    let re_duration = regex::Regex::new(
        r"(?:longer|length over|duration over)\s+than\s+(\d+(?:\.\d+)?)\s*(minutes?|mins?|seconds?|secs?|hours?|hrs?)",
    )
    .ok();
    if let Some(re) = &re_duration {
        if let Some(caps) = re.captures(&consumed) {
            let text = caps.get(0).unwrap().as_str().to_string();
            let num = caps.get(1).unwrap().as_str();
            let unit = caps.get(2).unwrap().as_str();
            let mult = if unit.starts_with('m') { 60.0 } else if unit.starts_with('h') { 3600.0 } else { 1.0 };
            if let Ok(v) = num.parse::<f64>() {
                let secs = (v * mult) as i64;
                parts.push(format!("duration:>{}s", secs));
                chips.push(format!("Longer than {} min", secs / 60));
            }
            consumed = consumed.replace(&text, " ");
        }
    }
    // "downloaded from github.com" → source condition (#39; saved metadata
    // only — this never contacts the site).
    let re_source = regex::Regex::new(r"downloaded\s+from\s+([a-z0-9][a-z0-9.-]*)").ok();
    if let Some(re) = &re_source {
        if let Some(caps) = re.captures(&consumed) {
            let text = caps.get(0).unwrap().as_str().to_string();
            let token = caps.get(1).unwrap().as_str().trim_end_matches('.');
            if !token.is_empty() {
                parts.push(format!("source:{}", token));
                chips.push(format!("From {}", token));
            }
            consumed = consumed.replace(&text, " ");
        }
    }
    // "photos taken with iPhone" → camera condition (upstream Spotlight form).
    let re_camera = regex::Regex::new(r"photos?\s+taken\s+with\s+([a-z0-9][a-z0-9 ._-]*)").ok();
    if let Some(re) = &re_camera {
        if let Some(caps) = re.captures(&consumed) {
            let text = caps.get(0).unwrap().as_str().to_string();
            let words: Vec<&str> = caps.get(1).unwrap().as_str().split_whitespace().collect();
            if let Some(last) = words.last() {
                parts.push(format!("camera:{}", last));
                chips.push(format!("Camera {}", last));
            }
            consumed = consumed.replace(&text, " ");
        }
    }
    // kind words
    let kind_words: [(&str, &str, &str); 14] = [
        ("videos bigger", "video", "Movies"),
        ("videos", "video", "Movies"),
        ("movies", "video", "Movies"),
        ("films", "video", "Movies"),
        ("clips", "video", "Movies"),
        ("footage", "video", "Movies"),
        ("photos", "image", "Pictures"),
        ("pictures", "image", "Pictures"),
        ("images", "image", "Images"),
        ("pdfs", "pdf", "PDFs"),
        ("pdf", "pdf", "PDFs"),
        ("music", "audio", "Music"),
        ("songs", "audio", "Music"),
        ("folders", "folder", "Folders"),
    ];
    for (word, kind, chip) in kind_words {
        if consumed.contains(word) {
            parts.push(format!("kind:{}", kind));
            chips.push(chip.to_string());
            consumed = consumed.replace(word, " ");
            break;
        }
    }
    // size relations: "(bigger|larger|over|above|at least) [than] N unit" etc.
    let re_size = regex::Regex::new(
        r"(bigger|larger|greater|heavier|more|over|above|exceeding|at least|smaller|less|lighter|under|below|at most|up to|no more|than)\s*(?:than\s*)?(\d+(?:\.\d+)?)\s*(tb|gb|mb|kb|tib|gib|mib|kib|b)?",
    )
    .ok()?;
    if let Some(m) = re_size.find(&lower) {
        let text = &lower[m.start()..m.end()];
        let caps = re_size.captures(text)?;
        let op = caps.get(1)?.as_str();
        let num = caps.get(2)?.as_str();
        let unit = caps.get(3).map(|u| u.as_str()).unwrap_or("b");
        let bound = parse_size_bound(&format!("{}{}", num, unit))?;
        if matches!(op, "smaller" | "less" | "lighter" | "under" | "below" | "at most" | "up to" | "no more") {
            parts.push(format!("size:<={}", bound));
            chips.push(format!("Under {}", crate::fs_engine::format_bytes_pub(bound as u64)));
        } else {
            parts.push(format!("size:>={}", bound));
            chips.push(format!("Over {}", crate::fs_engine::format_bytes_pub(bound as u64)));
        }
        consumed = consumed.replace(text, " ");
    }
    // date relations
    if consumed.contains("last week") {
        parts.push("modified:>14d".into());
        chips.push("Last week".into());
        consumed = consumed.replace("last week", " ");
    } else if consumed.contains("this week") {
        parts.push("modified:>7d".into());
        chips.push("This week".into());
        consumed = consumed.replace("this week", " ");
    } else if consumed.contains("last month") {
        parts.push("modified:>60d".into());
        chips.push("Last month".into());
        consumed = consumed.replace("last month", " ");
    } else if consumed.contains("today") {
        parts.push("modified:today".into());
        chips.push("Today".into());
        consumed = consumed.replace("today", " ");
    } else if consumed.contains("yesterday") {
        parts.push("modified:yesterday".into());
        chips.push("Yesterday".into());
        consumed = consumed.replace("yesterday", " ");
    }
    if consumed.contains("older than") {
        parts.push("modified:>30d".into());
        chips.push("Older".into());
    }
    // named/called/titled ... X
    let re_named = regex::Regex::new(r"(?:named|called|titled|name contains|starting with)\s+([^\s]+)").ok()?;
    if let Some(caps) = re_named.captures(&consumed) {
        let term = caps.get(1)?.as_str().trim_matches('"').to_string();
        if !term.is_empty() {
            parts.push(term);
        }
    }
    if parts.is_empty() {
        return None;
    }
    // Keep leftover plain terms (minus fillers) as searchable terms.
    let fillers = ["than", "from", "with", "the", "a", "an", "in", "of", "bigger", "larger", "smaller", "over", "under", "videos", "movies", "pdfs", "photos"];
    let leftover: Vec<String> = consumed
        .split_whitespace()
        .filter(|w| !fillers.contains(w) && w.chars().any(|c| c.is_alphanumeric()))
        .map(|w| w.to_string())
        .collect();
    for t in leftover.iter().take(3) {
        if !parts.iter().any(|p| p == t) {
            parts.push(t.clone());
        }
    }
    Some((parts.join(" "), chips))
}

pub fn search_index(raw_query: &str, limit: usize) -> Result<SearchResult, String> {
    let conn = open_db()?;
    search_in_conn(&conn, raw_query, limit)
}

fn search_in_conn(conn: &Connection, raw_query: &str, limit: usize) -> Result<SearchResult, String> {
    let mut effective = raw_query.to_string();
    let mut natural_chips: Vec<String> = Vec::new();
    if let Some((rewritten, chips)) = interpret_plain_english(raw_query) {
        effective = rewritten;
        natural_chips = chips;
    }
    let q = parse_query(&effective);
    let _ = &natural_chips;
    // Upstream editor refusal (#39): download-source search cannot combine
    // with the index's regex, exclusions, or exact-case mode. Refuse loudly
    // (explanatory chip) instead of silently broadening or dropping terms.
    if !q.sources.is_empty() && (q.regex_raw.is_some() || q.case_sensitive || !q.excludes.is_empty()) {
        return Ok(SearchResult {
            hits: vec![],
            total: 0,
            chips: vec!["Source search can't combine with regex, exclusions or case:".into()],
        });
    }
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);

    // Candidate narrowing: FTS trigram for first term >=3 chars (folded).
    let first_folded = q.terms.first().map(|t| fold(t)).unwrap_or_default();
    let mut sql = String::from(
        "SELECT id,path,name,name_folded,path_folded,parent_folded,ext,kind,is_dir,is_package,is_symlink,is_hidden,is_noise,size,mtime_ms,depth FROM entries WHERE 1=1",
    );
    let mut binds: Vec<rusqlite::types::Value> = Vec::new();
    if first_folded.chars().count() >= 3 && q.regex_raw.is_none() {
        sql = String::from(
            "SELECT e.id,e.path,e.name,e.name_folded,e.path_folded,e.parent_folded,e.ext,e.kind,e.is_dir,e.is_package,e.is_symlink,e.is_hidden,e.is_noise,e.size,e.mtime_ms,e.depth \
             FROM entries e JOIN entries_fts f ON f.rowid = e.id WHERE entries_fts MATCH ?1",
        );
        binds.push(rusqlite::types::Value::Text(format!("\"{}\"", first_folded.replace('"', ""))));
    }
    if !q.include_hidden {
        sql.push_str(" AND is_hidden = 0");
    }
    if !q.include_noise {
        sql.push_str(" AND is_noise = 0");
    }
    if let Some(sp) = &q.scope_path {
        sql.push_str(" AND (path = ? OR path_folded LIKE ? ESCAPE '\\')");
        binds.push(rusqlite::types::Value::Text(sp.clone()));
        binds.push(rusqlite::types::Value::Text(format!("{}%", fold(sp).trim_end_matches('/'))));
    }
    if let Some(sn) = &q.scope_name {
        sql.push_str(" AND parent_folded LIKE ?");
        binds.push(rusqlite::types::Value::Text(format!("%/{}/%", sn)));
    }
    if !q.exts.is_empty() {
        let ph: Vec<String> = q.exts.iter().enumerate().map(|(i, _)| format!("?{}", binds.len() + i + 1)).collect();
        sql.push_str(&format!(" AND ext IN ({})", ph.join(",")));
        for e in &q.exts {
            binds.push(rusqlite::types::Value::Text(e.to_lowercase()));
        }
    }
    if !q.kinds.is_empty() {
        let mut conds: Vec<String> = Vec::new();
        for k in &q.kinds {
            match k.as_str() {
                "folder" => conds.push("is_dir = 1".into()),
                "file" => conds.push("is_dir = 0".into()),
                "app" => conds.push("(is_package = 1 AND ext = 'app')".into()),
                "pdf" => conds.push("ext = 'pdf'".into()),
                "spreadsheet" => conds.push("kind = 'spreadsheet'".into()),
                "presentation" => conds.push("kind = 'presentation'".into()),
                "diskimage" => conds.push("(ext IN ('dmg','iso','img'))".into()),
                other => {
                    conds.push(format!("kind = ?{}", binds.len() + 1));
                    binds.push(rusqlite::types::Value::Text(other.to_string()));
                }
            }
        }
        if !conds.is_empty() {
            sql.push_str(&format!(" AND ({})", conds.join(" OR ")));
        }
    }
    if let Some(v) = q.min_size {
        sql.push_str(&format!(" AND size >= ?{}", binds.len() + 1));
        binds.push(rusqlite::types::Value::Integer(v));
    }
    if let Some(v) = q.max_size {
        sql.push_str(&format!(" AND size <= ?{}", binds.len() + 1));
        binds.push(rusqlite::types::Value::Integer(v));
    }
    if let Some(v) = q.min_mtime {
        sql.push_str(&format!(" AND mtime_ms >= ?{}", binds.len() + 1));
        binds.push(rusqlite::types::Value::Integer(v));
    }
    if let Some(v) = q.max_mtime {
        sql.push_str(&format!(" AND mtime_ms < ?{}", binds.len() + 1));
        binds.push(rusqlite::types::Value::Integer(v));
    }
    // Spotlight-equivalent metadata conditions (#38). NULL metadata never
    // matches a comparison, so unknown values cannot broaden a search.
    for cam in &q.cameras {
        sql.push_str(&format!(" AND instr(camera_folded, ?{}) > 0", binds.len() + 1));
        binds.push(rusqlite::types::Value::Text(cam.clone()));
    }
    if let Some(v) = q.min_width {
        sql.push_str(&format!(" AND width_px >= ?{}", binds.len() + 1));
        binds.push(rusqlite::types::Value::Integer(v));
    }
    if let Some(v) = q.max_width {
        sql.push_str(&format!(" AND width_px <= ?{}", binds.len() + 1));
        binds.push(rusqlite::types::Value::Integer(v));
    }
    if let Some(v) = q.min_height {
        sql.push_str(&format!(" AND height_px >= ?{}", binds.len() + 1));
        binds.push(rusqlite::types::Value::Integer(v));
    }
    if let Some(v) = q.max_height {
        sql.push_str(&format!(" AND height_px <= ?{}", binds.len() + 1));
        binds.push(rusqlite::types::Value::Integer(v));
    }
    if let Some(v) = q.min_duration_s {
        sql.push_str(&format!(" AND duration_s >= ?{}", binds.len() + 1));
        binds.push(rusqlite::types::Value::Real(v));
    }
    if let Some(v) = q.max_duration_s {
        sql.push_str(&format!(" AND duration_s <= ?{}", binds.len() + 1));
        binds.push(rusqlite::types::Value::Real(v));
    }
    // Download-source conditions (#39): substring over the folded saved
    // source (Windows Zone.Identifier / macOS quarantine URLs). Files with
    // no saved source never match — the search contacts no network.
    for src in &q.sources {
        sql.push_str(&format!(" AND instr(source_folded, ?{}) > 0", binds.len() + 1));
        binds.push(rusqlite::types::Value::Text(src.clone()));
    }

    let mut stmt = conn.prepare(&sql).map_err(|e| format!("Search failed: {e}"))?;
    let rows = stmt
        .query_map(rusqlite::params_from_iter(binds.iter()), |row| {
            Ok((
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, String>(6)?,
                row.get::<_, String>(7)?,
                row.get::<_, i64>(8)?,
                row.get::<_, i64>(9)?,
                row.get::<_, i64>(10)?,
                row.get::<_, i64>(11)?,
                row.get::<_, i64>(12)?,
                row.get::<_, Option<i64>>(13)?,
                row.get::<_, i64>(14)?,
                row.get::<_, i64>(15)?,
            ))
        })
        .map_err(|e| e.to_string())?;

    let regex_obj = q.regex_raw.as_ref().map(|pat| {
        if q.case_sensitive {
            regex::Regex::new(pat).ok()
        } else {
            regex::RegexBuilder::new(pat).case_insensitive(true).build().ok()
        }
    });
    let mut hits: Vec<(String, String, String, String, String, String, String, i64, i64, i64, i64, i64, Option<i64>, i64, i64)> = Vec::new();
    for r in rows.flatten() {
        hits.push(r);
    }
    if q.regex_raw.is_some() && matches!(regex_obj, Some(None)) {
        return Ok(SearchResult { hits: vec![], total: 0, chips: vec![] });
    }

    let mut scored: Vec<SearchHit> = Vec::new();
    let mut total_matched: i64 = 0;
    for (path, name, name_folded, path_folded, parent_folded, ext, kind, is_dir, is_package, _sym, _hidden, _noise, size, mtime_ms, depth) in hits {
        let mut ok = true;
        let mut score: i64 = 1000;
        // Excludes.
        for ex in &q.excludes {
            if name_folded.contains(ex.as_str()) {
                ok = false;
                break;
            }
        }
        if !ok {
            continue;
        }
        // Terms: AND of substrings; a/b: ancestors match leading parts, name matches last.
        for (ti, term) in q.terms.iter().enumerate() {
            if term.contains('/') {
                let parts: Vec<&str> = term.split('/').collect();
                let (ancestors, last) = parts.split_at(parts.len() - 1);
                let last_folded = fold(last[0]);
                let name_ok = if q.case_sensitive {
                    name.contains(last[0])
                } else {
                    name_folded.contains(&last_folded)
                };
                if !name_ok {
                    ok = false;
                    break;
                }
                let mut path_ok = true;
                for a in ancestors {
                    if !parent_folded.contains(&fold(a)) {
                        path_ok = false;
                        break;
                    }
                }
                if !path_ok {
                    ok = false;
                    break;
                }
                score += position_score(&last_folded, &name_folded, &name, q.case_sensitive) + 20 + 4096;
                continue;
            }
            if let Some(re) = &regex_obj {
                if let Some(re) = re {
                    if !re.is_match(&name) {
                        ok = false;
                        break;
                    }
                    score += 10;
                    continue;
                }
            }
            let tf = fold(term);
            let hit = if q.case_sensitive {
                name.contains(term)
            } else {
                name_folded.contains(&tf)
            };
            if !hit {
                ok = false;
                break;
            }
            if ti == 0 {
                score += position_score(&tf, &name_folded, &name, q.case_sensitive);
            } else {
                score += 10;
            }
        }
        if !ok {
            continue;
        }
        if let Some(re) = &regex_obj {
            if q.terms.is_empty() {
                if let Some(re) = re {
                    if !re.is_match(&name) {
                        continue;
                    }
                    score += 10;
                } else {
                    continue;
                }
            }
        }
        let age = now_ms - mtime_ms;
        if age < 86_400_000 {
            score += 12;
        } else if age < 7 * 86_400_000 {
            score += 8;
        } else if age < 30 * 86_400_000 {
            score += 4;
        }
        if is_package == 1 {
            score += 10;
        } else if is_dir == 1 {
            score += 4;
        }
        score -= depth * 2 + (name.chars().count() as i64) / 6;
        total_matched += 1;
        let entry = Entry {
            name: name.clone(),
            path: path.clone(),
            is_dir: is_dir == 1,
            is_symlink: _sym == 1,
            size: size.map(|v| v.max(0) as u64),
            modified_ms: Some(mtime_ms as i128),
            extension: if ext.is_empty() { None } else { Some(ext.clone()) },
            created_ms: None,
            child_count: None,
            width: None,
            height: None,
        };
        let _ = (path_folded, parent_folded, kind);
        scored.push(SearchHit { entry, score, snippet: None });
    }
    scored.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.entry.path.cmp(&b.entry.path)));
    // Content merge (#38): plain-word queries append "by content" hits after
    // the name hits, de-duplicated by path (upstream merge order).
    let mut content_added: i64 = 0;
    if q.searches_content {
        let name_paths: std::collections::HashSet<String> = scored.iter().map(|h| h.entry.path.clone()).collect();
        let mut content_hits = content_search(conn, &q, now_ms)?;
        content_hits.retain(|h| !name_paths.contains(&h.entry.path));
        content_added = content_hits.len() as i64;
        scored.extend(content_hits);
    }
    scored.truncate(limit.max(1));
    Ok(SearchResult {
        total: total_matched + content_added,
        hits: scored,
        chips: {
            let mut c = natural_chips.clone();
            for chip in build_chips(&q) {
                if !c.contains(&chip) {
                    c.push(chip);
                }
            }
            if content_added > 0 && !c.iter().any(|x| x == "Matches in text") {
                c.push("Matches in text".into());
            }
            c
        },
    })
}

fn build_chips(q: &ParsedQuery) -> Vec<String> {
    let mut chips = Vec::new();
    for k in &q.kinds {
        chips.push(match k.as_str() {
            "video" => "Movies".into(),
            "image" => "Images".into(),
            "folder" => "Folders".into(),
            "file" => "Files".into(),
            other => other.to_string(),
        });
    }
    for e in &q.exts {
        chips.push(format!(".{}", e));
    }
    for s in &q.sources {
        chips.push(format!("From {}", s));
    }
    if let Some(v) = q.min_size {
        if v > 0 {
            chips.push(format!("Over {}", crate::fs_engine::format_bytes_pub(v as u64)));
        }
    }
    chips
}

/* ---------------- watcher (notify coalescer, IMP-041 first cut) ---------------- */

pub fn watcher_roots() -> Vec<PathBuf> {
    default_roots().into_iter().map(PathBuf::from).collect()
}

fn is_own_db_path(p: &Path) -> bool {
    if let Some(db) = index_db_path() {
        if let Some(dir) = db.parent() {
            let dir_s = dir.to_string_lossy().to_lowercase().replace('\\', "/");
            let ps = p.to_string_lossy().to_lowercase().replace('\\', "/");
            if ps.starts_with(&dir_s) {
                return true;
            }
        }
    }
    false
}

/// Start a background watcher: any filesystem event under a root queues its
/// parent folder for `refresh_folder` (debounced 500ms bursts in a worker
/// thread). Returns a status string; never panics. Call once at startup.
pub fn start_watcher() -> Result<String, String> {
    use notify::{RecursiveMode, Watcher as _};
    let roots = watcher_roots();
    if roots.is_empty() {
        return Ok("no roots".into());
    }
    let (tx, rx) = std::sync::mpsc::channel::<notify::Result<notify::Event>>();
    let mut watcher = notify::recommended_watcher(tx).map_err(|e| format!("watcher unavailable: {e}"))?;
    let index_dir = index_db_path().and_then(|p| p.parent().map(|d| d.to_path_buf()));
    let mut watched = 0usize;
    for root in &roots {
        if root.exists() {
            watcher.watch(root, RecursiveMode::Recursive).map_err(|e| format!("watch {} failed: {}", root.display(), e))?;
            watched += 1;
        }
    }
    WATCHER_OK.store(true, std::sync::atomic::Ordering::Relaxed);
    std::mem::forget(watcher); // keep alive for process lifetime (leaked handle)
    std::thread::spawn(move || {
        // Startup catch-up: reconcile changes missed while the app was closed.
        let _ = reconcile_index(Vec::new());
        let mut pending: std::collections::HashSet<PathBuf> = HashSet::new();
        loop {
            // Drain events with a short timeout, then refresh queued folders.
            match rx.recv_timeout(std::time::Duration::from_millis(500)) {
                Ok(Ok(ev)) => {
                    for p in &ev.paths {
                        if is_own_db_path(p) {
                            continue;
                        }
                        if let Some(parent) = p.parent() {
                            pending.insert(parent.to_path_buf());
                        } else {
                            pending.insert(p.clone());
                        }
                    }
                }
                Ok(Err(_)) => {
                    // Watch error channel: keep going (reconcile on next launch).
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    if !pending.is_empty() {
                        let batch: Vec<PathBuf> = pending.drain().take(128).collect();
                        for dir in batch {
                            let _ = refresh_folder(&dir);
                        }
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        let _ = &index_dir;
    });
    Ok(format!("watching {} root(s)", watched))
}

/// Refresh one folder's rows from disk (insert/update/delete diff), then
/// re-aggregate ancestor sizes. Idempotent; safe to call redundantly.
pub fn refresh_folder(dir: &Path) -> Result<usize, String> {
    let conn = open_db()?;
    let dir_folded = fold(&dir.to_string_lossy().replace('\\', "/"));
    let current: Vec<IndexRow> = {
        let mut rows = Vec::new();
        let depth = dir.components().count() as i32;
        let parent_hidden = dir.file_name().and_then(|s| s.to_str()).map(|s| s.starts_with('.')).unwrap_or(false);
        let excl: HashSet<String> = HashSet::new();
        let noise_roots: Vec<PathBuf> = dirs::home_dir().map(|h| h.join("Library")).into_iter().collect();
        scan_one_level(dir, depth, parent_hidden, false, &excl, &noise_roots, &mut rows);
        rows
    };
    conn.execute(
        "INSERT INTO meta(key,value) VALUES('checkpoint', CAST(CAST(COALESCE((SELECT value FROM meta WHERE key='checkpoint'), '0') AS INTEGER) + 1 AS TEXT)) \
         ON CONFLICT(key) DO UPDATE SET value = CAST(CAST(meta.value AS INTEGER) + 1 AS TEXT)",
        [],
    )
    .ok();
    let mut stmt = conn.prepare("SELECT path FROM entries WHERE parent_folded = ?1").map_err(|e| e.to_string())?;
    let existing: Vec<String> = stmt.query_map(params![dir_folded], |r| r.get::<_, String>(0)).map_err(|e| e.to_string())?.flatten().collect();
    drop(stmt);
    let current_paths: HashSet<String> = current.iter().map(|r| r.path.clone()).collect();
    let mut conn = conn;
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let mut changed = 0usize;
    for old in &existing {
        if !current_paths.contains(old) {
            let old_folded = fold(old);
            tx.execute("DELETE FROM entries WHERE path_folded = ?1 OR path_folded LIKE ?2 ESCAPE '\\'", params![old_folded, format!("{}%", old_folded)]).map_err(|e| e.to_string())?;
            changed += 1;
        }
    }
    for r in &current {
        let stem = r.name.rsplit_once('.').map(|(a, _)| a).unwrap_or(&r.name).to_string();
        tx.execute(
            "INSERT INTO entries(path,name,name_folded,stem_folded,path_folded,parent_folded,ext,kind,is_dir,is_package,is_symlink,is_hidden,is_noise,size,mtime_ms,depth) \
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16) \
             ON CONFLICT(path) DO UPDATE SET name=excluded.name,name_folded=excluded.name_folded,stem_folded=excluded.stem_folded,path_folded=excluded.path_folded,parent_folded=excluded.parent_folded,ext=excluded.ext,kind=excluded.kind,is_dir=excluded.is_dir,is_package=excluded.is_package,is_symlink=excluded.is_symlink,is_hidden=excluded.is_hidden,is_noise=excluded.is_noise,size=excluded.size,mtime_ms=excluded.mtime_ms,depth=excluded.depth",
            params![r.path, r.name, r.name_folded, fold(&stem), r.path_folded, r.parent_folded, r.ext, r.kind, r.is_dir as i32, r.is_package as i32, r.is_symlink as i32, r.is_hidden as i32, r.is_noise as i32, r.size, r.mtime_ms, r.depth],
        )
        .map_err(|e| e.to_string())?;
        changed += 1;
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(changed)
}

fn scan_one_level(
    dir: &Path,
    depth: i32,
    parent_hidden: bool,
    parent_noise: bool,
    exclusions: &HashSet<String>,
    noise_roots: &[PathBuf],
    rows: &mut Vec<IndexRow>,
) {
    let reader = match std::fs::read_dir(dir) {
        Ok(r) => r,
        Err(_) => return,
    };
    let in_library = noise_roots.iter().any(|n| dir.starts_with(n));
    for item in reader.flatten() {
        let path = item.path();
        if is_excluded(&path, exclusions) {
            continue;
        }
        let name = item.file_name().to_string_lossy().into_owned();
        let meta = match std::fs::symlink_metadata(&path) { Ok(m) => m, Err(_) => continue };
        let is_symlink = meta.file_type().is_symlink();
        let is_dir = meta.is_dir() && !is_symlink;
        let hidden = parent_hidden || name.starts_with('.');
        let is_noise = parent_noise || in_library || NOISE_NAMES.contains(&name.as_str());
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let is_package = is_dir && (ext == "app" || ext == "framework" || ext == "bundle");
        let mtime_ms = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as i64).unwrap_or(0);
        let row_size = if is_dir { None } else { Some(meta.len() as i64) };
        let enrich = enrich_entry(&path, &ext, is_dir, is_symlink, hidden, is_noise, row_size);
        rows.push(IndexRow {
            path: path.to_string_lossy().into_owned(),
            name: name.clone(),
            name_folded: fold(&name),
            path_folded: fold(&path.to_string_lossy().replace('\\', "/")),
            ext: ext.clone(),
            kind: kind_of(&ext).to_string(),
            is_dir,
            is_package,
            is_symlink,
            is_hidden: hidden,
            is_noise,
            size: row_size,
            mtime_ms,
            depth: depth + 1,
            parent_folded: fold(&dir.to_string_lossy().replace('\\', "/")),
            body_folded: enrich.body_folded,
            source_folded: enrich.source_folded,
            camera_folded: enrich.camera_folded,
            width_px: enrich.width_px,
            height_px: enrich.height_px,
            duration_s: enrich.duration_s,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fold_strips_case_and_accents() {
        assert_eq!(fold("Café"), fold("cafe"));
        assert_eq!(fold("FILE.TXT"), "file.txt");
    }

    #[test]
    fn parse_filters() {
        let q = parse_query("kind:video size:>500mb café !draft");
        assert_eq!(q.kinds, vec!["video"]);
        assert_eq!(q.min_size, Some(500_000_001));
        assert_eq!(q.excludes.len(), 1);
        let q2 = parse_query("*.tar.gz");
        assert!(q2.exts.contains(&"gz".to_string()));
        let q3 = parse_query("modified:<7d");
        assert!(q3.min_mtime.is_some());
        let q4 = parse_query("size:empty");
        assert_eq!((q4.min_size, q4.max_size), (Some(0), Some(0)));
    }

    #[test]
    fn plain_english_interpreter_basics() {
        let (q, chips) = interpret_plain_english("videos bigger than 500 MB").unwrap();
        assert!(q.contains("kind:video"), "{}", q);
        assert!(q.contains("size:>=500000000") || q.contains("500000000"), "{}", q);
        assert!(chips.iter().any(|c| c.contains("Movies")), "{:?}", chips);
        let (q2, chips2) = interpret_plain_english("pdfs from last week").unwrap();
        assert!(q2.contains("pdf"), "{}", q2);
        assert!(chips2.iter().any(|c| c.contains("week") || c.contains("Week")), "{:?}", chips2);
        // Explicit filters suppress interpretation.
        assert!(interpret_plain_english("kind:video size:>1gb").is_none());
    }

    #[test]
    fn encrypted_db_roundtrip_hides_plaintext() {
        // open_db encrypts on Drop: the on-disk file must be our envelope,
        // must NOT contain the plaintext SQLite header, and a second open
        // must read the row back.
        let db_path = index_db_path().expect("cache dir");
        let plain_path = plain_db_path().expect("plain path");
        let backup_enc = db_path.with_extension("testbak-enc");
        let had_enc = db_path.exists();
        if had_enc {
            let _ = std::fs::copy(&db_path, &backup_enc);
            let _ = std::fs::remove_file(&db_path);
        }
        let _ = std::fs::remove_file(&plain_path);
        {
            let conn = open_db().expect("open encrypted db first time");
            conn.execute(
                "INSERT OR REPLACE INTO entries(path,name,name_folded,stem_folded,path_folded) VALUES ('/enc-test/secret.txt','secret.txt','secret','secret','/enc-test/secret.txt')",
                [],
            )
            .expect("insert");
        }
        // After Drop: encrypted at rest, no plaintext file left, no SQLite header.
        assert!(db_path.exists(), "encrypted db should exist after drop");
        assert!(!plain_path.exists(), "plain temp must be deleted on drop");
        let raw = std::fs::read(&db_path).expect("read encrypted file");
        assert!(raw.starts_with(ENC_MAGIC), "file must carry SFIDX1 envelope");
        assert!(
            !raw.windows(15).any(|w| w == b"SQLite format 3"),
            "plaintext SQLite header must not appear in encrypted file"
        );
        {
            let conn = open_db().expect("reopen encrypted db");
            let n: i64 = conn
                .query_row("SELECT COUNT(*) FROM entries WHERE path = '/enc-test/secret.txt'", [], |r| r.get(0))
                .expect("query after reopen");
            assert_eq!(n, 1);
            conn.execute("DELETE FROM entries WHERE path = '/enc-test/secret.txt'", []).ok();
        }
        if had_enc {
            let _ = std::fs::copy(&backup_enc, &db_path);
            let _ = std::fs::remove_file(&backup_enc);
        } else {
            let _ = std::fs::remove_file(&db_path);
        }
        let _ = std::fs::remove_file(&plain_path);
    }

    #[test]
    fn kind_app_needs_package_and_app_ext() {
        // kind:app cond in SQL is (is_package=1 AND ext='app'); here just url-check kinds parse.
        let q = parse_query("kind:app");
        assert!(q.kinds.contains(&"app".to_string()));
    }

    #[test]
    fn reconcile_diffs_disk_against_index() {
        let root = std::env::temp_dir().join(format!("superfiles-reconcile-{}-{}", std::process::id(), line!()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::write(root.join("a.txt"), "one").unwrap();
        std::fs::write(root.join("sub/b.txt"), "bb").unwrap();
        let roots = vec![root.to_string_lossy().into_owned()];
        let mut conn = Connection::open_in_memory().unwrap();
        init_schema(&conn).unwrap();
        let rows = collect_rows_for_roots(&roots, &[]);
        let rep = reconcile_conn(&mut conn, &rows).unwrap();
        assert_eq!(rep.removed, 0);
        assert_eq!(rep.added, rows.len());
        assert_eq!(rep.entries, rows.len() as i64);
        // Unchanged rescan is a no-op diff.
        let rep2 = reconcile_conn(&mut conn, &rows).unwrap();
        assert_eq!((rep2.added, rep2.updated, rep2.removed), (0, 0, 0));
        // Change one file, add one, delete one.
        std::fs::write(root.join("a.txt"), "changed content").unwrap();
        std::fs::write(root.join("sub/c.txt"), "c").unwrap();
        std::fs::remove_file(root.join("sub/b.txt")).unwrap();
        let rows2 = collect_rows_for_roots(&roots, &[]);
        let rep3 = reconcile_conn(&mut conn, &rows2).unwrap();
        assert!(rep3.updated >= 1, "updated expected: {:?}", rep3);
        assert!(rep3.added >= 1, "added expected: {:?}", rep3);
        assert!(rep3.removed >= 1, "removed expected: {:?}", rep3);
        let gone: i64 = conn.query_row("SELECT COUNT(*) FROM entries WHERE name = 'b.txt'", [], |r| r.get(0)).unwrap();
        assert_eq!(gone, 0);
        let size: i64 = conn.query_row("SELECT size FROM entries WHERE name = 'a.txt'", [], |r| r.get(0)).unwrap();
        assert_eq!(size, 15);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn metadata_query_parsing_and_content_gate() {
        let q = parse_query("camera:iphone width:>1920 height:<=1080 duration:>10m");
        assert_eq!(q.cameras, vec!["iphone".to_string()]);
        assert_eq!(q.min_width, Some(1921));
        assert_eq!(q.max_height, Some(1080));
        assert_eq!(q.min_duration_s, Some(600.0));
        assert!(!q.searches_content);
        assert!(parse_query("fox hunting").searches_content);
        assert!(!parse_query(".fox").searches_content, "leading dot is name-only");
        assert!(!parse_query("fox kind:text").searches_content, "explicit filter is name-only");
        assert!(!parse_query("fox regex:f.x").searches_content);
        let (lo, hi) = parse_dimension_bound("800");
        assert_eq!((lo, hi), (Some(800), Some(800)));
        let (lo, hi) = parse_duration_bound("90s");
        assert_eq!((lo, hi), (Some(90.0), Some(90.0)));
    }

    #[test]
    fn header_parsers_on_synthetic_bytes() {
        // PNG 1920x1080
        let mut png = vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
        png.extend_from_slice(&13u32.to_be_bytes());
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&1920u32.to_be_bytes());
        png.extend_from_slice(&1080u32.to_be_bytes());
        assert_eq!(image_dimensions("png", &png), Some((1920, 1080)));
        // GIF 320x200
        let mut gif = b"GIF89a".to_vec();
        gif.extend_from_slice(&320u16.to_le_bytes());
        gif.extend_from_slice(&200u16.to_le_bytes());
        assert_eq!(image_dimensions("gif", &gif), Some((320, 200)));
        // BMP 640x480 (top-down negative height)
        let mut bmp = vec![0u8; 26];
        bmp[0..2].copy_from_slice(b"BM");
        bmp[18..22].copy_from_slice(&640i32.to_le_bytes());
        bmp[22..26].copy_from_slice(&(-480i32).to_le_bytes());
        assert_eq!(image_dimensions("bmp", &bmp), Some((640, 480)));
        // WebP VP8X 800x600 (stored minus one)
        let mut webp = vec![0u8; 30];
        webp[0..4].copy_from_slice(b"RIFF");
        webp[8..12].copy_from_slice(b"WEBP");
        webp[12..16].copy_from_slice(b"VP8X");
        webp[24] = (799i64 & 0xFF) as u8;
        webp[25] = ((799i64 >> 8) & 0xFF) as u8;
        webp[27] = (599i64 & 0xFF) as u8;
        webp[28] = ((599i64 >> 8) & 0xFF) as u8;
        assert_eq!(image_dimensions("webp", &webp), Some((800, 600)));
        // JPEG SOF0 1024x768
        let mut jpg = vec![0xFF, 0xD8];
        jpg.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x11, 8]);
        jpg.extend_from_slice(&768u16.to_be_bytes());
        jpg.extend_from_slice(&1024u16.to_be_bytes());
        jpg.extend_from_slice(&[0; 8]);
        assert_eq!(image_dimensions("jpg", &jpg), Some((1024, 768)));
        assert_eq!(image_dimensions("png", b"junk"), None);
        // MP4 mvhd v0: timescale 600, duration 6000 -> 10s
        let mut mp4 = vec![0u8; 64];
        mp4[8..12].copy_from_slice(b"mvhd");
        mp4[16] = 0; // version 0
        mp4[24..28].copy_from_slice(&600u32.to_be_bytes());
        mp4[28..32].copy_from_slice(&6000u32.to_be_bytes());
        assert_eq!(mp4_duration_s(&mp4), Some(10.0));
        // MP3 ID3v2 TLEN 1500ms -> 1.5s (frame payload: encoding 3 + "1500")
        let mut frame = b"TLEN".to_vec();
        frame.extend_from_slice(&5u32.to_be_bytes());
        frame.extend_from_slice(&[0, 0]);
        frame.push(3);
        frame.extend_from_slice(b"1500");
        let mut mp3 = b"ID3".to_vec();
        mp3.extend_from_slice(&[3, 0, 0]);
        let sz = frame.len();
        mp3.push(((sz >> 21) & 0x7F) as u8);
        mp3.push(((sz >> 14) & 0x7F) as u8);
        mp3.push(((sz >> 7) & 0x7F) as u8);
        mp3.push((sz & 0x7F) as u8);
        mp3.extend_from_slice(&frame);
        assert_eq!(mp3_duration_s(&mp3), Some(1.5));
        assert_eq!(mp3_duration_s(b"no id3 here"), None);
    }

    #[test]
    fn body_extraction_rejects_binary() {
        assert!(extract_body_folded(b"hello\x00world").is_none());
        let body = extract_body_folded("Café NOTES\nsecond line".as_bytes()).unwrap();
        assert!(body.contains("cafe notes"), "{}", body);
        assert!(extract_body_folded(&[0x7F; 100]).is_none(), "all-controls sample is binary");
    }

    fn minimal_jpeg_with_exif_camera() -> Vec<u8> {
        // TIFF (little-endian) IFD0 with Make="Apple", Model="iPhone 15".
        let make = b"Apple\0";
        let model = b"iPhone 15\0";
        let mut tiff: Vec<u8> = Vec::new();
        tiff.extend_from_slice(b"II");
        tiff.extend_from_slice(&42u16.to_le_bytes());
        tiff.extend_from_slice(&8u32.to_le_bytes());
        tiff.extend_from_slice(&2u16.to_le_bytes());
        let string_base = 8 + 2 + 24 + 4;
        tiff.extend_from_slice(&0x010Fu16.to_le_bytes());
        tiff.extend_from_slice(&2u16.to_le_bytes());
        tiff.extend_from_slice(&(make.len() as u32).to_le_bytes());
        tiff.extend_from_slice(&(string_base as u32).to_le_bytes());
        tiff.extend_from_slice(&0x0110u16.to_le_bytes());
        tiff.extend_from_slice(&2u16.to_le_bytes());
        tiff.extend_from_slice(&(model.len() as u32).to_le_bytes());
        tiff.extend_from_slice(&((string_base + make.len()) as u32).to_le_bytes());
        tiff.extend_from_slice(&0u32.to_le_bytes());
        tiff.extend_from_slice(make);
        tiff.extend_from_slice(model);
        let mut seg = b"Exif\0\0".to_vec();
        seg.extend_from_slice(&tiff);
        let mut jpg = vec![0xFF, 0xD8, 0xFF, 0xE1];
        jpg.extend_from_slice(&((seg.len() + 2) as u16).to_be_bytes());
        jpg.extend_from_slice(&seg);
        jpg.extend_from_slice(&[0xFF, 0xD9]);
        jpg
    }

    #[test]
    fn content_and_metadata_search_end_to_end() {
        let root = std::env::temp_dir().join(format!("superfiles-content-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("notes.txt"), "the quick brown fox jumps over").unwrap();
        std::fs::write(root.join("fox-notes.txt"), "plain body without the animal").unwrap();
        // PNG header 1920x1080 only (dimensions parser needs no pixel data).
        let mut png = vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
        png.extend_from_slice(&13u32.to_be_bytes());
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&1920u32.to_be_bytes());
        png.extend_from_slice(&1080u32.to_be_bytes());
        png.extend_from_slice(&[0u8; 16]);
        std::fs::write(root.join("photo.png"), &png).unwrap();
        std::fs::write(root.join("cam.jpg"), minimal_jpeg_with_exif_camera()).unwrap();
        // MP4 with mvhd: 10 seconds.
        let mut mp4 = vec![0u8; 64];
        mp4[8..12].copy_from_slice(b"mvhd");
        mp4[24..28].copy_from_slice(&600u32.to_be_bytes());
        mp4[28..32].copy_from_slice(&6000u32.to_be_bytes());
        std::fs::write(root.join("clip.mp4"), &mp4).unwrap();

        let mut conn = Connection::open_in_memory().unwrap();
        init_schema(&conn).unwrap();
        let roots = vec![root.to_string_lossy().into_owned()];
        let rows = collect_rows_for_roots(&roots, &[]);
        reconcile_conn(&mut conn, &rows).unwrap();

        // Plain word: name hit first, then the content-only hit with snippet.
        let res = search_in_conn(&conn, "fox", 50).unwrap();
        let names: Vec<&str> = res.hits.iter().map(|h| h.entry.name.as_str()).collect();
        assert_eq!(names, vec!["fox-notes.txt", "notes.txt"], "hits={:?} chips={:?}", names, res.chips);
        assert_eq!(res.total, 2);
        let content_hit = &res.hits[1];
        assert!(content_hit.snippet.as_deref().unwrap_or("").contains("fox"), "snippet={:?}", content_hit.snippet);
        assert!(res.chips.iter().any(|c| c == "Matches in text"), "{:?}", res.chips);

        // Metadata terms narrow to exactly the matching files.
        let res = search_in_conn(&conn, "width:>1000", 50).unwrap();
        assert_eq!(res.hits.len(), 1);
        assert_eq!(res.hits[0].entry.name, "photo.png");
        let res = search_in_conn(&conn, "camera:iphone", 50).unwrap();
        assert_eq!(res.hits.len(), 1);
        assert_eq!(res.hits[0].entry.name, "cam.jpg");
        let res = search_in_conn(&conn, "duration:>5s", 50).unwrap();
        assert_eq!(res.hits.len(), 1);
        assert_eq!(res.hits[0].entry.name, "clip.mp4");
        let res = search_in_conn(&conn, "duration:>5m", 50).unwrap();
        assert_eq!(res.hits.len(), 0);

        // Plain-English metadata forms.
        let (rewritten, _) = interpret_plain_english("photos taken with iPhone").unwrap();
        assert!(rewritten.contains("camera:iphone"), "{}", rewritten);
        let (rewritten, _) = interpret_plain_english("videos longer than 10 minutes").unwrap();
        assert!(rewritten.contains("duration:>600s"), "{}", rewritten);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn download_source_search_end_to_end() {
        // Parsing + gate.
        let q = parse_query("source:github.com");
        assert_eq!(q.sources, vec!["github.com".to_string()]);
        assert!(!q.searches_content, "source: is an explicit condition");
        assert_eq!(parse_query("from:example.com").sources, vec!["example.com".to_string()]);
        let (rewritten, chips) = interpret_plain_english("downloaded from github.com").unwrap();
        assert!(rewritten.contains("source:github.com"), "{}", rewritten);
        assert!(chips.iter().any(|c| c.contains("github.com")), "{:?}", chips);

        // Query path over inserted rows (cross-platform; capture itself is
        // parser-tested in download_source.rs and ADS-tested below).
        let conn = Connection::open_in_memory().unwrap();
        init_schema(&conn).unwrap();
        conn.execute(
            "INSERT INTO entries(path,name,name_folded,stem_folded,path_folded,source_folded) VALUES \
             ('/t/from-github.zip','from-github.zip','from-github.zip','from-github','/t/from-github.zip','https://github.com/donpely/file.zip'), \
             ('/t/local.txt','local.txt','local.txt','local','/t/local.txt','')",
            [],
        )
        .unwrap();
        let res = search_in_conn(&conn, "source:github.com", 50).unwrap();
        assert_eq!(res.hits.len(), 1);
        assert_eq!(res.hits[0].entry.name, "from-github.zip");
        assert!(res.chips.iter().any(|c| c.contains("github.com")), "{:?}", res.chips);
        let res = search_in_conn(&conn, "from:example.com", 50).unwrap();
        assert_eq!(res.hits.len(), 0);
        // Upstream refusal: source search + regex/exclusion/case never runs.
        for bad in ["source:github.com regex:foo", "source:github.com !file", "source:github.com case:"] {
            let res = search_in_conn(&conn, bad, 50).unwrap();
            assert_eq!(res.hits.len(), 0, "query {} must be refused", bad);
            assert!(res.chips.iter().any(|c| c.contains("can't combine")), "{} -> {:?}", bad, res.chips);
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_zone_identifier_is_captured_at_scan() {
        let root = std::env::temp_dir().join(format!("superfiles-zoneid-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir_all(&root).unwrap();
        let file = root.join("payload.zip");
        std::fs::write(&file, b"PK\x03\x04").unwrap();
        std::fs::write(
            format!("{}:Zone.Identifier", file.display()),
            "[ZoneTransfer]\r\nZoneId=3\r\nHostUrl=https://github.com/donpely/payload.zip\r\n",
        )
        .unwrap();
        let rows = collect_rows_for_roots(&[root.to_string_lossy().into_owned()], &[]);
        let row = rows.iter().find(|r| r.name == "payload.zip").expect("scanned row");
        assert!(row.source_folded.contains("github.com"), "source_folded={}", row.source_folded);
        let _ = std::fs::remove_dir_all(&root);
    }
}
