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

//! Remote servers for Super Files by Don PELY (IMP-054, slice 1: FTP/FTPS).
//!
//! Saved profiles live in the app data dir WITHOUT secrets; passwords live in
//! the OS vault (keyring) keyed by server id. Connections are short-lived and
//! stateless (connect → op → quit), passive mode, 15s connect timeout.
//! Listings prefer MLSD and fall back to parsed LIST output (POSIX then DOS).
//! FTPS verifies certificates against Mozilla roots: self-signed servers fail
//! with a message saying so (no silent trust).

use serde::{Deserialize, Serialize};
use std::fs;
use std::net::{SocketAddr, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, UNIX_EPOCH};

pub const SERVICE_NAME: &str = "superfiles-by-don-pely";
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

fn default_kind() -> String {
    "ftp".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ServerProfile {
    pub id: String,
    pub name: String,
    pub host: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// "explicit" | "implicit" | "plain" (FTP only; SFTP always encrypts)
    pub protection: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// "ftp" | "sftp" (default ftp, so old files keep working)
    #[serde(default = "default_kind")]
    pub kind: String,
    /// SFTP private-key file (optional; password otherwise)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_path: Option<String>,
    /// SFTP: offer the running SSH agent's keys (default true, so old files keep working)
    #[serde(default = "default_agent")]
    pub agent: bool,
    /// SFTP jump chain (ProxyJump hops in order; same credentials as the target)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub jumps: Vec<JumpHop>,
}

/// One ProxyJump hop: `user@host:port` parts (user/port/key fall back to the
/// profile's own, then to login name / 22).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct JumpHop {
    pub host: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_path: Option<String>,
}

fn default_agent() -> bool {
    true
}

pub fn is_sftp(profile: &ServerProfile) -> bool {
    profile.kind == "sftp"
}

pub fn is_s3(profile: &ServerProfile) -> bool {
    profile.kind == "s3"
}

pub fn is_azure(profile: &ServerProfile) -> bool {
    profile.kind == "azure"
}

pub fn is_gcs(profile: &ServerProfile) -> bool {
    profile.kind == "googleStorage"
}

/// GCS credentials from a profile: `password` arg = service-account JSON (vault).
pub fn gcs_credentials(secret: &str) -> Result<crate::gcs::GcsCredentials, String> {
    crate::gcs::parse_credentials(secret)
}

/// Azure config from a profile: `password` arg = connection string
/// (vault), path = "container/prefix". Host is ignored (the endpoint
/// comes from the connection string, upstream rule).
pub fn azure_config(secret: &str) -> Result<crate::azure::AzureConfig, String> {
    crate::azure::parse_connection_string(secret)
}

/// Split an Azure remote path "container/prefix/blob" (container = S3 bucket role).
pub fn azure_container_prefix(remote_dir: &str) -> (String, String) {
    s3_bucket_prefix(remote_dir)
}

/// Build an S3Config from a profile. Conventions:
/// host = endpoint host[:port] (http only), user = access key id,
/// password arg = secret key (vault), path = "bucket" or "bucket/prefix",
/// port = unused. Region defaults to us-east-1 (profile has no region field;
/// endpoint like "s3.eu-west-1.amazonaws.com" yields that region).
pub fn s3_config(profile: &ServerProfile, secret: &str) -> crate::s3::S3Config {
    let endpoint = profile.host.trim().trim_start_matches("http://").trim_start_matches("https://").trim_matches('/');
    let region = if endpoint.contains("eu-west-1") {
        "eu-west-1".to_string()
    } else if endpoint.contains("eu-central-1") {
        "eu-central-1".to_string()
    } else if endpoint.contains("ap-southeast-2") {
        "ap-southeast-2".to_string()
    } else if endpoint.contains("ap-northeast-1") {
        "ap-northeast-1".to_string()
    } else if endpoint.contains("us-west-2") {
        "us-west-2".to_string()
    } else if endpoint.contains("us-east-1") || endpoint.contains("amazonaws.com") {
        "us-east-1".to_string()
    } else {
        "us-east-1".to_string()
    };
    crate::s3::S3Config {
        endpoint: endpoint.to_string(),
        region,
        access_key: profile.user.clone().unwrap_or_default(),
        secret_key: secret.to_string(),
        use_path_style: true,
    }
}

/// Split an S3 remote path "bucket/prefix/" into (bucket, prefix).
pub fn s3_bucket_prefix(remote_dir: &str) -> (String, String) {
    let t = remote_dir.trim_start_matches('/');
    match t.split_once('/') {
        Some((bucket, rest)) => (bucket.to_string(), rest.to_string()),
        None => (t.to_string(), String::new()),
    }
}

/// Lightweight listing row for the lazy-copy cache (#54).
#[derive(Debug, Clone)]
pub struct RemoteEntryLite {
    pub name: String,
    pub is_dir: bool,
    pub size: Option<i64>,
    pub modified_ms: Option<i64>,
}

impl From<&RemoteEntry> for RemoteEntryLite {
    fn from(e: &RemoteEntry) -> Self {
        RemoteEntryLite {
            name: e.name.clone(),
            is_dir: e.is_dir,
            size: e.size.map(|s| s as i64),
            modified_ms: e.modified_ms.map(|v| v as i64),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub is_symlink: bool,
    pub size: Option<u64>,
    pub modified_ms: Option<i128>,
    pub extension: Option<String>,
    /// Object version id for cloud objects (S3/Azure/GCS), when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ObjectMetadataView {
    pub headers: Vec<(String, String)>,
    pub etag: Option<String>,
    pub version: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ObjectRevisionView {
    pub id: String,
    pub modified_ms: i64,
    pub size: i64,
    pub is_latest: bool,
}

pub fn default_port(protection: &str) -> u16 {
    if protection == "implicit" {
        990
    } else {
        21
    }
}

pub fn is_anonymous(profile: &ServerProfile) -> bool {
    profile.user.as_deref().map(|u| u.is_empty() || u.eq_ignore_ascii_case("anonymous")).unwrap_or(true)
}

// ---------------- profile store (no secrets) ----------------

pub fn servers_path() -> Option<PathBuf> {
    dirs::data_dir().map(|d| d.join("superfiles-by-don-pely").join("servers.json"))
}

pub fn load_servers() -> Vec<ServerProfile> {
    let Some(path) = servers_path() else { return Vec::new() };
    let Ok(text) = fs::read_to_string(&path) else { return Vec::new() };
    let corrupt = |path: &PathBuf| {
        let _ = fs::rename(path, path.with_extension("json.corrupt"));
        Vec::new()
    };
    let Ok(mut raw) = serde_json::from_str::<Vec<serde_json::Value>>(&text) else { return corrupt(&path) };
    let mut list = Vec::with_capacity(raw.len());
    for mut v in raw.drain(..) {
        migrate_server_value(&mut v);
        match serde_json::from_value::<ServerProfile>(v) {
            Ok(p) => list.push(p),
            Err(_) => return corrupt(&path),
        }
    }
    list.into_iter().filter(|p| validate_profile(p).is_ok()).collect()
}

/// One-time upgrade: slice-5 profiles stored a single jump as flat
/// jump_host/jump_user/jump_port keys; fold them into the jumps chain.
fn migrate_server_value(v: &mut serde_json::Value) {
    let Some(obj) = v.as_object_mut() else { return };
    let legacy_host = obj.remove("jump_host");
    let legacy_user = obj.remove("jump_user");
    let legacy_port = obj.remove("jump_port");
    if obj.contains_key("jumps") {
        return;
    }
    let keep = legacy_host
        .as_ref()
        .and_then(|h| h.as_str())
        .map(|h| !h.trim().is_empty())
        .unwrap_or(false);
    if !keep {
        return;
    }
    let mut hop = serde_json::Map::new();
    hop.insert("host".to_string(), legacy_host.unwrap());
    if let Some(u) = legacy_user {
        hop.insert("user".to_string(), u);
    }
    if let Some(p) = legacy_port {
        hop.insert("port".to_string(), p);
    }
    obj.insert("jumps".to_string(), serde_json::Value::Array(vec![serde_json::Value::Object(hop)]));
}

fn store_servers(list: &[ServerProfile]) -> Result<(), String> {
    let path = servers_path().ok_or_else(|| "No data directory available.".to_string())?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Could not save servers: {}", e))?;
    }
    let text = serde_json::to_string_pretty(list).map_err(|e| e.to_string())?;
    fs::write(&path, text).map_err(|e| format!("Could not save servers: {}", e))
}

pub fn validate_profile(p: &ServerProfile) -> Result<(), String> {
    if p.name.trim().is_empty() {
        return Err("Give this server a name.".to_string());
    }
    if p.host.trim().is_empty() {
        return Err("A host name is required.".to_string());
    }
    if p.host.contains([' ', '\0', '/', '?', '#']) {
        return Err("That host name isn’t valid.".to_string());
    }
    if !matches!(p.kind.as_str(), "ftp" | "sftp" | "smb" | "s3" | "azure" | "googleStorage") {
        return Err("Unknown server kind.".to_string());
    }
    let protection_ok = (p.kind == "ftp" && matches!(p.protection.as_str(), "explicit" | "implicit" | "plain"))
        || (p.kind == "sftp" && p.protection == "sftp")
        || (p.kind == "smb" && p.protection == "smb")
        || (p.kind == "s3" && p.protection == "s3")
        || (p.kind == "azure" && p.protection == "azure")
        || (p.kind == "googleStorage" && p.protection == "googleStorage");
    if !protection_ok {
        return Err("Unknown protection mode.".to_string());
    }
    if let Some(path) = p.path.as_deref() {
        let t = path.trim();
        if !t.is_empty() && (!t.starts_with('/') || t.contains('\0')) {
            return Err("The start folder must be an absolute path.".to_string());
        }
    }
    if !p.jumps.is_empty() {
        if p.kind != "sftp" {
            return Err("Jump hosts are SFTP-only.".to_string());
        }
        let mut seen: Vec<(String, u16)> = Vec::new();
        for hop in &p.jumps {
            let host = hop.host.trim();
            if host.is_empty() || host.contains([' ', '\0', '/', '?', '#']) {
                return Err("That jump host isn’t valid.".to_string());
            }
            let port = hop.port.unwrap_or(22);
            if host.eq_ignore_ascii_case(p.host.trim()) && port == p.port.unwrap_or(22) {
                return Err("The jump host is the target itself.".to_string());
            }
            let key = (host.to_lowercase(), port);
            if seen.contains(&key) {
                return Err("The jump chain visits a host twice.".to_string());
            }
            seen.push(key);
        }
    }
    Ok(())
}

fn new_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{:x}-{}-{}", nanos, std::process::id(), n)
}

pub fn key_vault_id(id: &str) -> String {
    format!("{}.key", id)
}

/// Vault id for one jump hop's password (`index` = position in the chain).
pub fn jump_vault_id(id: &str, index: usize) -> String {
    format!("{}.jump{}", id, index)
}

/// Vault id for one jump hop's key passphrase.
pub fn jump_key_vault_id(id: &str, index: usize) -> String {
    format!("{}.jump{}.key", id, index)
}

/// Save (insert or replace by id). Secrets, when given, go to the vault;
/// passing None leaves stored secrets alone. Shrinking the jump chain deletes
/// the dropped hops' passwords and key passphrases.
pub fn save_server(
    mut profile: ServerProfile,
    password: Option<&str>,
    key_passphrase: Option<&str>,
    jump_passwords: Option<&[Option<String>]>,
    jump_key_passphrases: Option<&[Option<String>]>,
) -> Result<ServerProfile, String> {
    profile.name = profile.name.trim().to_string();
    profile.host = profile.host.trim().trim_matches(|c| c == '[' || c == ']').trim().to_string();
    if let Some(u) = profile.user.as_mut() {
        *u = u.trim().to_string();
        if u.is_empty() {
            profile.user = None;
        }
    }
    validate_profile(&profile)?;
    if profile.id.is_empty() {
        profile.id = new_id();
    }
    if let Some(pw) = password {
        vault_set(&profile.id, pw)?;
    }
    if let Some(kp) = key_passphrase {
        vault_set(&key_vault_id(&profile.id), kp)?;
    }
    let mut list = load_servers();
    let old_len = list.iter().find(|p| p.id == profile.id).map(|p| p.jumps.len()).unwrap_or(0);
    if let Some(pws) = jump_passwords {
        for (i, pw) in pws.iter().enumerate() {
            if let Some(pw) = pw {
                vault_set(&jump_vault_id(&profile.id, i), pw)?;
            }
        }
    }
    if let Some(kps) = jump_key_passphrases {
        for (i, kp) in kps.iter().enumerate() {
            if let Some(kp) = kp {
                vault_set(&jump_key_vault_id(&profile.id, i), kp)?;
            }
        }
    }
    for i in profile.jumps.len()..old_len {
        let _ = vault_delete(&jump_vault_id(&profile.id, i));
        let _ = vault_delete(&jump_key_vault_id(&profile.id, i));
    }
    if let Some(slot) = list.iter_mut().find(|p| p.id == profile.id) {
        *slot = profile.clone();
    } else {
        list.push(profile.clone());
    }
    store_servers(&list)?;
    Ok(profile)
}

pub fn delete_server(id: &str) -> Result<(), String> {
    let servers = load_servers();
    let doomed = servers.iter().find(|p| p.id == id).cloned();
    let list: Vec<ServerProfile> = servers.into_iter().filter(|p| p.id != id).collect();
    store_servers(&list)?;
    let _ = vault_delete(id);
    let _ = vault_delete(&key_vault_id(id));
    if let Some(profile) = doomed {
        for i in 0..profile.jumps.len() {
            let _ = vault_delete(&jump_vault_id(id, i));
            let _ = vault_delete(&jump_key_vault_id(id, i));
        }
    }
    Ok(())
}

pub fn find_server(id: &str) -> Result<ServerProfile, String> {
    load_servers().into_iter().find(|p| p.id == id).ok_or_else(|| "Unknown server.".to_string())
}

/// Shared by the remote.rs and sftp.rs test suites: every test that touches
/// the real servers file must hold this lock so parallel suites can't clobber
/// each other's profiles.
#[cfg(test)]
pub(crate) static TEST_SERVERS_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Run `f` with `profile` saved, holding the shared servers-file lock and
/// restoring the real file afterwards (tests share it).
#[cfg(test)]
pub(crate) fn with_saved_profile<R>(
    profile: ServerProfile,
    password: Option<&str>,
    f: impl FnOnce(&ServerProfile) -> R,
) -> R {
    let _guard = TEST_SERVERS_LOCK.lock().unwrap();
    let bak = servers_path().map(|p| (p.clone(), p.with_extension("json.testbak")));
    if let Some((p, b)) = bak.as_ref() {
        let _ = fs::copy(p, b);
    }
    let saved = save_server(profile, password, None, None, None).unwrap();
    let out = f(&saved);
    if let Some((p, b)) = bak {
        let _ = fs::remove_file(&p);
        if b.exists() {
            let _ = fs::copy(&b, &p);
            let _ = fs::remove_file(&b);
        }
    }
    out
}

// ---------------- vault (OS keychain; memory backend under test) ----------------

#[cfg(not(test))]
fn vault_entry(id: &str) -> Result<keyring::Entry, String> {
    keyring::Entry::new(SERVICE_NAME, id).map_err(|e| format!("Credential vault unavailable: {}", e))
}

#[cfg(test)]
fn vault_store() -> &'static std::sync::Mutex<std::collections::HashMap<String, String>> {
    static STORE: OnceLock<std::sync::Mutex<std::collections::HashMap<String, String>>> = OnceLock::new();
    STORE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

pub fn vault_set(id: &str, password: &str) -> Result<(), String> {
    #[cfg(test)]
    {
        vault_store().lock().unwrap().insert(id.to_string(), password.to_string());
        return Ok(());
    }
    #[cfg(not(test))]
    {
        vault_entry(id)?.set_password(password).map_err(|e| format!("Could not save the password: {}", e))
    }
}

pub fn vault_get(id: &str) -> Option<String> {
    #[cfg(test)]
    {
        return vault_store().lock().unwrap().get(id).cloned();
    }
    #[cfg(not(test))]
    {
        vault_entry(id).ok()?.get_password().ok()
    }
}

pub fn vault_delete(id: &str) -> Result<(), String> {
    #[cfg(test)]
    {
        vault_store().lock().unwrap().remove(id);
        return Ok(());
    }
    #[cfg(not(test))]
    {
        match vault_entry(id)?.delete_credential() {
            Ok(()) => Ok(()),
            Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(format!("Could not remove the password: {}", e)),
        }
    }
}

// ---------------- server address parsing (mirrors ftpProfile) ----------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParsedAddress {
    pub host: String,
    pub user: Option<String>,
    pub port: Option<u16>,
    pub path: String,
}

/// Parse what was typed into the host field: a bare host or a full URL whose
/// scheme must agree with the chosen protection. Passwords, queries and
/// fragments are refused (the password belongs in its own field).
pub fn parse_server_address(text: &str, protection: &str) -> Result<ParsedAddress, String> {
    let scheme = match protection {
        "explicit" => "ftpes",
        "implicit" => "ftps",
        "plain" => "ftp",
        "sftp" => "sftp",
        _ => return Err("Unknown protection mode.".to_string()),
    };
    let typed = text.trim();
    if typed.is_empty() {
        return Err("A host name is required.".to_string());
    }
    let full = if typed.contains("://") { typed.to_string() } else { format!("{}://{}", scheme, typed) };
    let (scheme_part, rest) = full.split_once("://").ok_or_else(|| "That address isn’t valid.".to_string())?;
    if scheme_part.to_lowercase() != scheme {
        return Err(format!("That URL is {}, but {} protection is selected.", scheme_part.to_lowercase(), protection));
    }
    if rest.contains(['?', '#']) {
        return Err("That address isn’t valid.".to_string());
    }
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], rest[i..].to_string()),
        None => (rest, String::new()),
    };
    if authority.is_empty() {
        return Err("A host name is required.".to_string());
    }
    if authority.contains('@') && authority.matches('@').count() > 1 {
        return Err("That address isn’t valid.".to_string());
    }
    let (user, hostport) = match authority.rfind('@') {
        Some(i) => (Some(authority[..i].to_string()), &authority[i + 1..]),
        None => (None, authority),
    };
    if let Some(u) = user.as_deref() {
        if u.is_empty() || u.contains([':', '/', '\0']) {
            return Err("That user name isn’t valid (a password belongs in its own field).".to_string());
        }
    }
    let (host, port) = if let Some(bracketed) = hostport.strip_prefix('[') {
        let end = bracketed.find(']').ok_or_else(|| "That host name isn’t valid.".to_string())?;
        let h = &bracketed[..end];
        let rest = &bracketed[end + 1..];
        if h.is_empty() {
            return Err("A host name is required.".to_string());
        }
        let port = if let Some(p) = rest.strip_prefix(':') {
            Some(parse_port(p)?)
        } else if !rest.is_empty() {
            return Err("That address isn’t valid.".to_string());
        } else {
            None
        };
        (h.to_string(), port)
    } else {
        if hostport.is_empty() {
            return Err("A host name is required.".to_string());
        }
        match hostport.rfind(':') {
            // A second colon without brackets is an unbracketed IPv6 literal:
            // accept it only without a port.
            Some(i) if hostport[..i].contains(':') => (hostport.to_string(), None),
            Some(i) => {
                let h = &hostport[..i];
                if h.is_empty() {
                    return Err("A host name is required.".to_string());
                }
                (h.to_string(), Some(parse_port(&hostport[i + 1..])?))
            }
            None => (hostport.to_string(), None),
        }
    };
    if host.contains([' ', '\0']) {
        return Err("That host name isn’t valid.".to_string());
    }
    Ok(ParsedAddress { host, user, port, path })
}

fn parse_port(text: &str) -> Result<u16, String> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return Err("That port isn’t valid.".to_string());
    }
    text.parse::<u16>().map_err(|_| "That port isn’t valid.".to_string())
}

// ---------------- FTP engine (short-lived connections) ----------------

type Ftp = suppaftp::RustlsFtpStream;

fn tls_config() -> &'static Arc<suppaftp::rustls::ClientConfig> {
    static CONFIG: OnceLock<Arc<suppaftp::rustls::ClientConfig>> = OnceLock::new();
    CONFIG.get_or_init(|| {
        let mut roots = suppaftp::rustls::RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        // ring has no post-quantum key exchange; fine for file transfer.
        #[allow(deprecated)]
        let provider = Arc::new(suppaftp::rustls::crypto::ring::default_provider());
        Arc::new(
            suppaftp::rustls::ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .expect("rustls provider")
                .with_root_certificates(roots)
                .with_no_client_auth(),
        )
    })
}

fn ftp_error(e: suppaftp::FtpError) -> String {
    let s = e.to_string();
    if s.contains("certificate") || s.contains("Certificate") || s.contains("TLS") || s.contains("tls") || s.contains("SSL") {
        return format!(
            "Secure connection failed ({}). This preview only trusts certificates from public authorities; self-signed servers can’t connect yet.",
            s
        );
    }
    s
}

fn resolve(addr: &str, port: u16) -> Result<SocketAddr, String> {
    format!("{}:{}", addr, port)
        .to_socket_addrs()
        .map_err(|_| format!("Could not resolve '{}'.", addr))?
        .next()
        .ok_or_else(|| format!("Could not resolve '{}'.", addr))
}

fn connect_stream(profile: &ServerProfile, password: &str) -> Result<Ftp, String> {
    let port = profile.port.unwrap_or_else(|| default_port(&profile.protection));
    let addr = resolve(&profile.host, port)?;
    let mut ftp = match profile.protection.as_str() {
        "implicit" => {
            let ctx = suppaftp::RustlsConnector::from(Arc::clone(tls_config()));
            let stream = std::net::TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT).map_err(|e| format!("Could not reach {}:{} ({}).", profile.host, port, e))?;
            Ftp::connect_secure_implicit_with_stream(stream, ctx, &profile.host).map_err(ftp_error)?
        }
        plain_or_explicit => {
            let mut ftp = Ftp::connect_timeout(addr, CONNECT_TIMEOUT).map_err(|e| format!("Could not reach {}:{} ({}).", profile.host, port, e))?;
            if plain_or_explicit == "explicit" {
                let ctx = suppaftp::RustlsConnector::from(Arc::clone(tls_config()));
                ftp = ftp.into_secure(ctx, &profile.host).map_err(ftp_error)?;
            }
            ftp
        }
    };
    ftp.set_mode(suppaftp::Mode::Passive);
    let user = profile.user.clone().unwrap_or_else(|| "anonymous".to_string());
    ftp.login(user.as_str(), password).map_err(|e| format!("Login failed for '{}' ({}).", user, ftp_error(e)))?;
    Ok(ftp)
}

fn finish<T>(mut ftp: Ftp, result: Result<T, String>) -> Result<T, String> {
    let _ = ftp.quit();
    result
}

pub(crate) fn check_remote_path(path: &str) -> Result<(), String> {
    if !path.starts_with('/') || path.contains('\0') || path.contains('\r') || path.contains('\n') {
        return Err("That remote path isn’t valid.".to_string());
    }
    Ok(())
}

/// Upstream rule: mutating commands only run on protected (FTPES/FTPS)
/// servers — never over plaintext, where credentials already traveled.
fn require_protected(profile: &ServerProfile) -> Result<(), String> {
    if profile.protection == "plain" {
        return Err("That change needs a protected server (FTPES or FTPS) — plain FTP is read-only here.".to_string());
    }
    Ok(())
}

fn join_remote(dir: &str, name: &str) -> String {
    format!("{}/{}", dir.trim_end_matches('/'), name)
}

pub fn test_connection(
    profile: &ServerProfile,
    password: &str,
    key_passphrase: Option<&str>,
    jump_passwords: &[Option<String>],
    jump_key_passphrases: &[Option<String>],
) -> Result<String, String> {
    validate_profile(profile)?;
    if is_gcs(profile) {
        let creds = gcs_credentials(password)?;
        let (bucket, _prefix) = s3_bucket_prefix(profile.path.as_deref().unwrap_or(""));
        if bucket.is_empty() {
            let buckets = crate::gcs::list_buckets(&creds)?;
            return Ok(format!("Connected to Google Cloud project {} ({} bucket(s))", creds.project, buckets.len()));
        }
        let items = crate::gcs::list_objects(&creds, &bucket, "")?;
        return Ok(format!("Connected to bucket {} ({} object(s) at top level)", bucket, items.len()));
    }
    if is_azure(profile) {
        let cfg = azure_config(password)?;
        let (container, _prefix) = azure_container_prefix(profile.path.as_deref().unwrap_or(""));
        if container.is_empty() {
            return Ok(format!("Connected to Azure account {} (no container chosen yet)", cfg.account));
        }
        let items = crate::azure::list_blobs(&cfg, &container, "", false)?;
        return Ok(format!("Connected to Azure {} container {} ({} blob(s))", cfg.account, container, items.len()));
    }
    if is_s3(profile) {
        let cfg = s3_config(profile, password);
        let buckets = crate::s3::list_buckets(&cfg)?;
        return Ok(format!("Connected to {} ({} bucket(s))", profile.host, buckets.len()));
    }
    if profile.kind == "smb" {
        let share = profile.path.as_deref().unwrap_or("").trim().trim_matches('/');
        let mounted = crate::share_mount::mount_share(
            &profile.host,
            share,
            profile.user.as_deref(),
            if password.is_empty() { None } else { Some(password) },
        )?;
        return Ok(format!("Mounted {} at {}", share, mounted.display()));
    }
    if is_sftp(profile) {
        return crate::sftp::test_connection(profile, password, key_passphrase, jump_passwords, jump_key_passphrases);
    }
    let mut ftp = connect_stream(profile, password)?;
    let pwd = ftp.pwd().unwrap_or_else(|_| "/".to_string());
    let welcome = ftp.get_welcome_msg().unwrap_or("Connected.").trim().to_string();
    let _ = ftp.quit();
    Ok(format!("{} (at {})", if welcome.is_empty() { "Connected.".to_string() } else { welcome }, pwd))
}

fn list_s3(profile: &ServerProfile, dir: &str, password: &str, server_id: &str) -> Result<Vec<RemoteEntry>, String> {
    let cfg = s3_config(profile, password);
    let (bucket, prefix) = s3_bucket_prefix(dir);
    if bucket.is_empty() {
        let buckets = crate::s3::list_buckets(&cfg)?;
        return Ok(buckets
            .into_iter()
            .map(|b| RemoteEntry {
                name: b.clone(),
                path: format!("s3://{}/{}", server_id, b),
                is_dir: true,
                is_symlink: false,
                size: None,
                modified_ms: None,
                extension: None,
                version_id: None,
            })
            .collect());
    }
    let entries = crate::s3::list_objects(&cfg, &bucket, &prefix)?;
    Ok(entries
        .into_iter()
        .map(|e| {
            let extension = if e.is_dir {
                None
            } else {
                e.name.rsplit('.').next().filter(|_| e.name.contains('.')).map(|s| s.to_lowercase())
            };
            RemoteEntry {
                path: format!("s3://{}/{}", server_id, e.key.trim_start_matches('/')),
                name: e.name,
                is_dir: e.is_dir,
                is_symlink: false,
                size: e.size,
                modified_ms: e.modified_ms.map(|v| v as i128),
                extension,
                version_id: e.version_id,
            }
        })
        .collect())
}

fn s3_download_one(profile: &ServerProfile, server_id: &str, remote_path: &str, dest: &Path) -> Result<(), String> {
    let _ = server_id;
    let cfg = s3_config(profile, &vault_get(&profile.id).unwrap_or_default());
    let (bucket, key) = s3_bucket_prefix(remote_path);
    crate::s3::download_object(&cfg, &bucket, &key, dest)
}

fn entry_from_name(server_id: &str, dir: &str, name: &str, is_dir: bool, is_symlink: bool, size: Option<u64>, modified_ms: Option<i128>) -> RemoteEntry {
    let extension = (!is_dir)
        .then(|| name.rsplit('.').next().filter(|_| name.contains('.')).map(|s| s.to_lowercase()))
        .flatten();
    RemoteEntry {
        name: name.to_string(),
        path: format!("ftp://{}/{}", server_id, join_remote(dir, name).trim_start_matches('/')),
        is_dir,
        is_symlink,
        size,
        modified_ms,
        extension,
        version_id: None,
    }
}

fn system_time_ms(t: std::time::SystemTime) -> Option<i128> {
    t.duration_since(UNIX_EPOCH).ok().map(|d| d.as_millis() as i128)
}

/// List a remote folder: MLSD first, then parsed LIST (POSIX, then DOS).
/// Unparseable lines are skipped, never fatal.
fn list_azure(profile: &ServerProfile, dir: &str, password: &str, server_id: &str) -> Result<Vec<RemoteEntry>, String> {
    let cfg = azure_config(password)?;
    let (container, prefix) = azure_container_prefix(dir);
    if container.is_empty() {
        return Err("Azure: choose a container (path like container/prefix).".to_string());
    }
    let entries = crate::azure::list_blobs(&cfg, &container, &prefix, true)?;
    Ok(entries
        .into_iter()
        .filter(|(name, _, is_prefix)| {
            // Blobs at this level only; deeper keys are covered by their prefix folders.
            let rest = name.strip_prefix(&prefix).unwrap_or(name.as_str());
            *is_prefix || !rest.contains('/')
        })
        .map(|(name, size, is_prefix)| {
            let leaf = name.trim_end_matches('/').rsplit('/').next().unwrap_or(&name).to_string();
            let extension = if is_prefix { None } else { leaf.rsplit('.').next().filter(|_| leaf.contains('.')).map(|s| s.to_lowercase()) };
            RemoteEntry {
                path: format!("azure://{}/{}", server_id, name.trim_start_matches('/')),
                name: leaf,
                is_dir: is_prefix,
                is_symlink: false,
                size: (!is_prefix && size >= 0).then_some(size as u64),
                modified_ms: None,
                extension,
                version_id: None,
            }
        })
        .collect())
}

fn list_gcs(profile: &ServerProfile, dir: &str, password: &str, server_id: &str) -> Result<Vec<RemoteEntry>, String> {
    let creds = gcs_credentials(password)?;
    let (bucket, prefix) = s3_bucket_prefix(dir);
    if bucket.is_empty() {
        let buckets = crate::gcs::list_buckets(&creds)?;
        return Ok(buckets
            .into_iter()
            .map(|b| RemoteEntry {
                name: b.clone(),
                path: format!("gs://{}/{}", server_id, b),
                is_dir: true,
                is_symlink: false,
                size: None,
                modified_ms: None,
                extension: None,
                version_id: None,
            })
            .collect());
    }
    let entries = crate::gcs::list_objects(&creds, &bucket, &prefix)?;
    Ok(entries
        .into_iter()
        .map(|(name, size, is_prefix)| {
            let leaf = name.trim_end_matches('/').rsplit('/').next().unwrap_or(&name).to_string();
            let extension = if is_prefix { None } else { leaf.rsplit('.').next().filter(|_| leaf.contains('.')).map(|s| s.to_lowercase()) };
            RemoteEntry {
                path: format!("gs://{}/{}", server_id, name.trim_start_matches('/')),
                name: leaf,
                is_dir: is_prefix,
                is_symlink: false,
                size: (!is_prefix && size >= 0).then_some(size as u64),
                modified_ms: None,
                extension,
                version_id: None,
            }
        })
        .collect())
}

pub fn list_remote(server_id: &str, dir: &str, password: &str) -> Result<Vec<RemoteEntry>, String> {
    check_remote_path(dir)?;
    let profile = find_server(server_id)?;
    let listed = if is_gcs(&profile) {
        list_gcs(&profile, dir, password, server_id)
    } else if is_azure(&profile) {
        list_azure(&profile, dir, password, server_id)
    } else if is_s3(&profile) {
        list_s3(&profile, dir, password, server_id)
    } else if is_sftp(&profile) {
        crate::sftp::list_sftp(server_id, dir, password, vault_get(&key_vault_id(server_id)).as_deref())
    } else {
        let entries = list_remote_ftp(server_id, dir, password, &profile)?;
        let lites: Vec<RemoteEntryLite> = entries.iter().map(RemoteEntryLite::from).collect();
        if let Ok(eager) = crate::lazy_copies::apply_listing(server_id, dir, &lites) {
            for remote_path in eager {
                let _ = fetch_cached(server_id, &remote_path, password);
            }
        }
        return Ok(entries);
    };
    let entries = listed?;
    // Lazy-copy bookkeeping (#54): placeholders + bounded eager set.
    let lites: Vec<RemoteEntryLite> = entries.iter().map(RemoteEntryLite::from).collect();
    if let Ok(eager) = crate::lazy_copies::apply_listing(server_id, dir, &lites) {
        for remote_path in eager {
            let _ = fetch_cached(server_id, &remote_path, password);
        }
    }
    Ok(entries)
}

fn list_remote_ftp(server_id: &str, dir: &str, password: &str, profile: &ServerProfile) -> Result<Vec<RemoteEntry>, String> {
    let mut ftp = connect_stream(&profile, password)?;
    let result = (|| {
        if let Ok(lines) = ftp.mlsd(Some(dir)) {
            let mut out = Vec::new();
            for line in lines {
                let Ok(f) = suppaftp::list::ListParser::parse_mlsd(&line) else { continue };
                if f.name() == "." || f.name() == ".." {
                    continue;
                }
                out.push(entry_from_name(
                    server_id,
                    dir,
                    f.name(),
                    f.is_directory(),
                    f.is_symlink(),
                    Some(f.size() as u64),
                    system_time_ms(f.modified()),
                ));
            }
            if !out.is_empty() {
                out.sort_by(|a, b| (!a.is_dir, a.name.to_lowercase()).cmp(&(!b.is_dir, b.name.to_lowercase())));
                return Ok(out);
            }
        }
        let lines = ftp.list(Some(dir)).map_err(|e| format!("Could not list '{}': {}", dir, ftp_error(e)))?;
        let mut out = Vec::new();
        for line in &lines {
            let parsed = suppaftp::list::ListParser::parse_posix(line)
                .or_else(|_| suppaftp::list::ListParser::parse_dos(line));
            let Ok(f) = parsed else { continue };
            if f.name() == "." || f.name() == ".." {
                continue;
            }
            // A LIST against a file path echoes the file itself: not a folder.
            out.push(entry_from_name(
                server_id,
                dir,
                f.name(),
                f.is_directory(),
                f.is_symlink(),
                Some(f.size() as u64),
                system_time_ms(f.modified()),
            ));
        }
        out.sort_by(|a, b| (!a.is_dir, a.name.to_lowercase()).cmp(&(!b.is_dir, b.name.to_lowercase())));
        Ok(out)
    })();
    finish(ftp, result)
}

pub fn mkdir_remote(server_id: &str, path: &str, password: &str) -> Result<(), String> {
    check_remote_path(path)?;
    let profile = find_server(server_id)?;
    if is_gcs(&profile) {
        let creds = gcs_credentials(password)?;
        let (bucket, prefix) = s3_bucket_prefix(path);
        if bucket.is_empty() {
            return Err("Google Cloud Storage: choose a bucket first.".to_string());
        }
        let key = format!("{}/", prefix.trim_end_matches('/'));
        return crate::gcs::make_folder_marker(&creds, &bucket, &key);
    }
    if is_azure(&profile) {
        let cfg = azure_config(password)?;
        let (container, prefix) = azure_container_prefix(path);
        if container.is_empty() {
            return Err("Azure: choose a container first.".to_string());
        }
        let key = format!("{}/", prefix.trim_end_matches('/'));
        return crate::azure::make_folder_marker(&cfg, &container, &key);
    }
    if is_s3(&profile) {
        // Folder = prefix marker object (zero-byte key ending '/').
        let cfg = s3_config(&profile, password);
        let (bucket, prefix) = s3_bucket_prefix(path);
        let key = format!("{}/", prefix.trim_end_matches('/'));
        return crate::s3::upload_object(&cfg, &bucket, &key, &[]);
    }
    if is_sftp(&profile) {
        return crate::sftp::mkdir_sftp(server_id, path, password, vault_get(&key_vault_id(server_id)).as_deref());
    }
    require_protected(&profile)?;
    let mut ftp = connect_stream(&profile, password)?;
    let result = mkdir_inner(&mut ftp, path);
    finish(ftp, result)
}

fn mkdir_inner(ftp: &mut Ftp, path: &str) -> Result<(), String> {
    ftp.mkdir(path).map_err(|e| format!("Could not create '{}': {}", path, ftp_error(e)))
}

pub fn delete_remote(server_id: &str, path: &str, is_dir: bool, password: &str) -> Result<(), String> {
    check_remote_path(path)?;
    if path == "/" {
        return Err("The server’s root folder can’t be deleted.".to_string());
    }
    let profile = find_server(server_id)?;
    if is_gcs(&profile) {
        let creds = gcs_credentials(password)?;
        let (bucket, key) = s3_bucket_prefix(path);
        if bucket.is_empty() {
            return Err("Google Cloud Storage: choose a bucket first.".to_string());
        }
        return crate::gcs::delete_object(&creds, &bucket, &key);
    }
    if is_azure(&profile) {
        let cfg = azure_config(password)?;
        let (container, key) = azure_container_prefix(path);
        if container.is_empty() {
            return Err("Azure: choose a container first.".to_string());
        }
        return crate::azure::delete_blob(&cfg, &container, &key);
    }
    if is_s3(&profile) {
        let cfg = s3_config(&profile, password);
        let (bucket, key) = s3_bucket_prefix(path);
        return crate::s3::delete_object(&cfg, &bucket, &key);
    }
    if is_sftp(&profile) {
        return crate::sftp::delete_sftp(server_id, path, is_dir, password, vault_get(&key_vault_id(server_id)).as_deref());
    }
    require_protected(&profile)?;
    let mut ftp = connect_stream(&profile, password)?;
    let result = delete_inner(&mut ftp, path, is_dir);
    finish(ftp, result)
}

fn delete_inner(ftp: &mut Ftp, path: &str, is_dir: bool) -> Result<(), String> {
    (if is_dir { ftp.rmdir(path) } else { ftp.rm(path) })
        .map_err(|e| format!("Could not delete '{}': {}", path, ftp_error(e)))
}

pub fn rename_remote(server_id: &str, from: &str, to_name: &str, password: &str) -> Result<(), String> {
    check_remote_path(from)?;
    if to_name.is_empty() || to_name.contains(['/', '\0', '\r', '\n']) || to_name == "." || to_name == ".." {
        return Err("That name isn’t valid.".to_string());
    }
    if from == "/" {
        return Err("The server’s root folder can’t be renamed.".to_string());
    }
    let parent = from.rsplit_once('/').map(|(p, _)| if p.is_empty() { "/" } else { p }).unwrap_or("/");
    let to = join_remote(parent, to_name);
    let profile = find_server(server_id)?;
    if is_sftp(&profile) {
        return crate::sftp::rename_sftp(server_id, from, to_name, password, vault_get(&key_vault_id(server_id)).as_deref());
    }
    require_protected(&profile)?;
    let mut ftp = connect_stream(&profile, password)?;
    // NB3 fix: FTP RNFR/RNTO overwrites silently — probe first, refuse if taken.
    if to != from && remote_exists(&mut ftp, &to) {
        let _ = ftp.quit();
        return Err(format!("“{}” already exists there. Nothing was changed.", to_name));
    }
    let result = rename_inner(&mut ftp, from, &to);
    finish(ftp, result)
}

fn remote_exists(ftp: &mut Ftp, path: &str) -> bool {
    // SIZE succeeds for files; MLSD lists the entry for dirs. Either proves existence.
    if ftp.size(path).is_ok() {
        return true;
    }
    if let Ok(lines) = ftp.mlsd(Some(path)) {
        return !lines.is_empty();
    }
    false
}

fn rename_inner(ftp: &mut Ftp, from: &str, to: &str) -> Result<(), String> {
    ftp.rename(from, to).map_err(|e| format!("Could not rename '{}': {}", from, ftp_error(e)))
}

pub fn move_remote(server_id: &str, from: &str, dest_dir: &str, password: &str) -> Result<String, String> {
    check_remote_path(from)?;
    check_remote_path(dest_dir)?;
    let name = from.rsplit('/').next().filter(|s| !s.is_empty()).ok_or_else(|| "That path isn’t valid.".to_string())?;
    let to = join_remote(dest_dir, name);
    let profile = find_server(server_id)?;
    if is_sftp(&profile) {
        return crate::sftp::move_sftp(server_id, from, dest_dir, password, vault_get(&key_vault_id(server_id)).as_deref());
    }
    require_protected(&profile)?;
    if to == from {
        return Ok(format!("ftp://{}/{}", server_id, to.trim_start_matches('/')));
    }
    let mut ftp = connect_stream(&profile, password)?;
    if remote_exists(&mut ftp, &to) {
        let _ = ftp.quit();
        return Err(format!("“{}” already exists at the destination. Nothing was moved.", name));
    }
    let result = rename_inner(&mut ftp, from, &to)
        .map(|_| format!("ftp://{}/{}", server_id, to.trim_start_matches('/')));
    finish(ftp, result)
}

/// Fetch one remote file into the lazy cache (#54) and return its local
/// path. Already-fetched files return immediately (no re-download).
pub fn fetch_cached(server_id: &str, remote_path: &str, password: &str) -> Result<PathBuf, String> {
    check_remote_path(remote_path)?;
    crate::lazy_copies::fetch_one(server_id, remote_path, |tmp| {
        // Backend transfer into the temp placeholder sibling.
        raw_download_to(server_id, remote_path, password, tmp)
    })
}

fn raw_download_to(server_id: &str, remote_path: &str, password: &str, dest: &Path) -> Result<(), String> {
    let profile = find_server(server_id)?;
    if is_gcs(&profile) {
        let creds = gcs_credentials(password)?;
        let (bucket, key) = s3_bucket_prefix(remote_path);
        return crate::gcs::download_object_to(&creds, &bucket, &key, dest);
    }
    if is_azure(&profile) {
        let cfg = azure_config(password)?;
        let (container, key) = azure_container_prefix(remote_path);
        return crate::azure::download_blob_to(&cfg, &container, &key, dest);
    }
    if is_s3(&profile) {
        let cfg = s3_config(&profile, password);
        let (bucket, key) = s3_bucket_prefix(remote_path);
        return crate::s3::download_object_to(&cfg, &bucket, &key, dest);
    }
    if is_sftp(&profile) {
        return crate::sftp::download_to_sftp(server_id, remote_path, dest, password, vault_get(&key_vault_id(server_id)).as_deref());
    }
    let mut ftp = connect_stream(&profile, password)?;
    let result = (|| {
        let mut out = std::fs::OpenOptions::new().write(true).create_new(true).open(dest)
            .map_err(|e| format!("Could not write '{}': {}", dest.display(), e))?;
        ftp.retr(remote_path, |stream| {
            std::io::copy(stream, &mut out).map(|_| ()).map_err(suppaftp::FtpError::ConnectionError)
        })
        .map_err(|e| format!("Could not download '{}': {}", remote_path, ftp_error(e)))
    })();
    finish(ftp, result)
}

/// Bounded selection prefetch (#54): ≤20 files, ≤256 MiB (upstream rule).
pub fn prefetch_selection(server_id: &str, remote_dir: &str, password: &str) -> Result<Vec<String>, String> {
    let Some(rec) = crate::lazy_copies::entry_record(server_id, remote_dir) else { return Ok(Vec::new()) };
    let _ = rec;
    let entries = list_remote(server_id, remote_dir, password)?;
    let lites: Vec<RemoteEntryLite> = entries.iter().filter(|e| !e.is_dir).map(RemoteEntryLite::from).collect();
    if lites.len() > crate::lazy_copies::PREFETCH_MAX_FILES {
        return Ok(Vec::new());
    }
    let records: Vec<crate::lazy_copies::LazyEntry> = lites
        .iter()
        .filter_map(|e| {
            let rp = if remote_dir == "/" { format!("/{}", e.name) } else { format!("{}/{}", remote_dir.trim_end_matches('/'), e.name) };
            crate::lazy_copies::entry_record(server_id, &rp)
        })
        .collect();
    let chosen = crate::lazy_copies::prefetch_candidates(&records);
    let mut fetched = Vec::new();
    for rec in chosen {
        if fetch_cached(server_id, &rec.remote_path, password).is_ok() {
            fetched.push(rec.remote_path);
        }
    }
    Ok(fetched)
}

/// Download one remote file into a fresh temp dir; returns the local path.
/// Goes through the lazy cache (#54): repeated opens reuse fetched bytes,
/// and the returned path is the cache slot (stable, reused).
pub fn download_temp(server_id: &str, remote_path: &str, password: &str) -> Result<String, String> {
    check_remote_path(remote_path)?;
    let profile = find_server(server_id)?;
    if is_sftp(&profile) || is_s3(&profile) || is_azure(&profile) || is_gcs(&profile) {
        let local = fetch_cached(server_id, remote_path, password)?;
        return Ok(local.to_string_lossy().into_owned());
    }
    let _ = profile;
    // FTP also goes through the shared lazy cache now (#54).
    let local = fetch_cached(server_id, remote_path, password)?;
    Ok(local.to_string_lossy().into_owned())
}

pub(crate) fn sanitize_local_name(name: &str) -> String {
    let clean: String = name.chars().map(|c| if "/\\?%*:|\"<>".contains(c) { '_' } else { c }).collect();
    let clean = clean.trim().trim_matches('.').to_string();
    if clean.is_empty() {
        "download".to_string()
    } else {
        clean.chars().take(120).collect()
    }
}

/// Download remote files/folders into a local folder. Returns landed paths.
/// Folders recurse; symlinks are skipped (never followed off-server).
pub fn download_into(server_id: &str, remote_paths: &[String], dest_dir: &Path, password: &str) -> Result<Vec<String>, String> {
    let meta = fs::symlink_metadata(dest_dir).map_err(|_| format!("'{}' is not a folder.", dest_dir.display()))?;
    if !meta.is_dir() {
        return Err(format!("'{}' is not a folder.", dest_dir.display()));
    }
    {
        let profile = find_server(server_id)?;
        if is_gcs(&profile) {
            let creds = gcs_credentials(password)?;
            let mut landed = Vec::new();
            for remote in remote_paths {
                check_remote_path(remote)?;
                let name = remote.rsplit('/').next().filter(|s| !s.is_empty()).ok_or_else(|| "That path isn’t valid.".to_string())?;
                let dest = dest_dir.join(sanitize_local_name(name));
                if dest.exists() {
                    return Err(format!("“{}” already exists there. Nothing was overwritten.", name));
                }
                let (bucket, key) = s3_bucket_prefix(remote);
                if bucket.is_empty() {
                    return Err("Google Cloud Storage: choose a bucket first.".to_string());
                }
                crate::gcs::download_object(&creds, &bucket, &key, &dest)?;
                landed.push(dest.to_string_lossy().into_owned());
            }
            return Ok(landed);
        }
        if is_azure(&profile) {
            let cfg = azure_config(password)?;
            let mut landed = Vec::new();
            for remote in remote_paths {
                check_remote_path(remote)?;
                let name = remote.rsplit('/').next().filter(|s| !s.is_empty()).ok_or_else(|| "That path isn’t valid.".to_string())?;
                let dest = dest_dir.join(sanitize_local_name(name));
                if dest.exists() {
                    return Err(format!("“{}” already exists there. Nothing was overwritten.", name));
                }
                let (container, key) = azure_container_prefix(remote);
                if container.is_empty() {
                    return Err("Azure: choose a container first.".to_string());
                }
                crate::azure::download_blob(&cfg, &container, &key, &dest)?;
                landed.push(dest.to_string_lossy().into_owned());
            }
            return Ok(landed);
        }
        if is_s3(&profile) {
            let cfg = s3_config(&profile, password);
            let mut landed = Vec::new();
            for remote in remote_paths {
                check_remote_path(remote)?;
                let name = remote.rsplit('/').next().filter(|s| !s.is_empty()).ok_or_else(|| "That path isn’t valid.".to_string())?;
                let dest = dest_dir.join(sanitize_local_name(name));
                if dest.exists() {
                    return Err(format!("“{}” already exists there. Nothing was overwritten.", name));
                }
                let (bucket, key) = s3_bucket_prefix(remote);
                crate::s3::download_object(&cfg, &bucket, &key, &dest)?;
                landed.push(dest.to_string_lossy().into_owned());
            }
            return Ok(landed);
        }
        if is_sftp(&profile) {
            return crate::sftp::download_into_sftp(server_id, remote_paths, dest_dir, password, vault_get(&key_vault_id(server_id)).as_deref());
        }
    }
    let mut landed = Vec::new();
    for remote in remote_paths {
        check_remote_path(remote)?;
        let profile = find_server(server_id)?;
        let mut ftp = connect_stream(&profile, password)?;
        let name = remote.rsplit('/').next().filter(|s| !s.is_empty()).ok_or_else(|| "That path isn’t valid.".to_string())?;
        let dest = dest_dir.join(sanitize_local_name(name));
        // Probe: MLSD shape tells file from folder; cwd as fallback.
        let is_dir = is_remote_dir(&mut ftp, remote);
        // NB3 fix: never truncate an existing local file/folder on download.
        if dest.exists() {
            let _ = ftp.quit();
            return Err(format!("“{}” already exists there. Nothing was overwritten.", name));
        }
        let result: Result<(), String> = if is_dir {
            fs::create_dir_all(&dest).map_err(|e| format!("Could not create '{}': {}", dest.display(), e))?;
            download_tree(&mut ftp, remote, &dest)
        } else {
            let mut out = fs::OpenOptions::new().write(true).create_new(true).open(&dest).map_err(|e| format!("Could not write '{}' (it may already exist): {}", dest.display(), e))?;
            ftp.retr(remote, |stream| {
                std::io::copy(stream, &mut out).map(|_| ()).map_err(suppaftp::FtpError::ConnectionError)
            })
            .map_err(|e| format!("Could not download '{}': {}", remote, ftp_error(e)))
        };
        finish(ftp, result)?;
        landed.push(dest.to_string_lossy().into_owned());
    }
    Ok(landed)
}

fn is_remote_dir(ftp: &mut Ftp, remote: &str) -> bool {
    // MLSD on a folder lists its children; on a file it lists the file
    // itself — so a single entry only means "file" when its name matches.
    if let Ok(lines) = ftp.mlsd(Some(remote)) {
        if lines.len() != 1 {
            return true;
        }
        let base = remote.rsplit('/').next().unwrap_or("");
        if let Ok(f) = suppaftp::list::ListParser::parse_mlsd(&lines[0]) {
            if f.name() != base {
                return true;
            }
            return f.is_directory();
        }
    }
    // Fallback: cwd-and-back (restores state).
    if ftp.cwd(remote).is_ok() {
        let _ = ftp.cwd("..");
        return true;
    }
    false
}

fn download_tree(ftp: &mut Ftp, remote_dir: &str, local_dir: &Path) -> Result<(), String> {
    let lines = ftp.list(Some(remote_dir)).map_err(|e| format!("Could not list '{}': {}", remote_dir, e))?;
    for line in &lines {
        let parsed = suppaftp::list::ListParser::parse_posix(line)
            .or_else(|_| suppaftp::list::ListParser::parse_dos(line));
        let Ok(f) = parsed else { continue };
        if f.name() == "." || f.name() == ".." || f.is_symlink() {
            continue;
        }
        let remote_child = join_remote(remote_dir, f.name());
        let local_child = local_dir.join(sanitize_local_name(f.name()));
        if f.is_directory() {
            fs::create_dir_all(&local_child).map_err(|e| format!("Could not create '{}': {}", local_child.display(), e))?;
            download_tree(ftp, &remote_child, &local_child)?;
        } else if f.is_file() {
            if local_child.exists() {
                continue; // NB3: never truncate existing local files inside trees either
            }
            let mut out = fs::OpenOptions::new().write(true).create_new(true).open(&local_child).map_err(|e| format!("Could not write '{}' (it may already exist): {}", local_child.display(), e))?;
            ftp.retr(&remote_child, |stream| {
                std::io::copy(stream, &mut out).map(|_| ()).map_err(suppaftp::FtpError::ConnectionError)
            })
            .map_err(|e| format!("Could not download '{}': {}", remote_child, e))?;
        }
    }
    Ok(())
}

/// Upload local files/folders into a remote folder. Returns landed ftp: URLs.
/// Symlinks are never followed.
pub fn upload_into(server_id: &str, local_paths: &[PathBuf], dest_dir: &str, password: &str) -> Result<Vec<String>, String> {
    upload_into_inner(server_id, local_paths, dest_dir, password, false)
}

/// Internal save-back path may overwrite its OWN staged remote file only.
pub(crate) fn upload_into_force(server_id: &str, local_paths: &[PathBuf], dest_dir: &str, password: &str) -> Result<Vec<String>, String> {
    upload_into_inner(server_id, local_paths, dest_dir, password, true)
}

/// Object metadata for one cloud object (S3/Azure/GCS only).
pub fn object_details(server_id: &str, remote_path: &str, password: &str) -> Result<ObjectMetadataView, String> {
    check_remote_path(remote_path)?;
    let profile = find_server(server_id)?;
    if is_s3(&profile) {
        let cfg = s3_config(&profile, password);
        let (bucket, key) = s3_bucket_prefix(remote_path);
        if bucket.is_empty() || key.is_empty() {
            return Err("Choose an object first.".to_string());
        }
        let meta = crate::s3::object_metadata(&cfg, &bucket, &key, None)?
            .ok_or_else(|| "That object is no longer there.".to_string())?;
        return Ok(ObjectMetadataView { headers: meta.headers, etag: meta.etag, version: meta.version });
    }
    if is_azure(&profile) {
        let cfg = azure_config(password)?;
        let (container, key) = azure_container_prefix(remote_path);
        if container.is_empty() || key.is_empty() {
            return Err("Choose an object first.".to_string());
        }
        let meta = crate::azure::object_metadata(&cfg, &container, &key, None)?
            .ok_or_else(|| "That object is no longer there.".to_string())?;
        return Ok(ObjectMetadataView { headers: meta.headers, etag: meta.etag, version: meta.version });
    }
    if is_gcs(&profile) {
        let creds = gcs_credentials(password)?;
        let (bucket, key) = s3_bucket_prefix(remote_path);
        if bucket.is_empty() || key.is_empty() {
            return Err("Choose an object first.".to_string());
        }
        let meta = crate::gcs::object_metadata(&creds, &bucket, &key)?
            .ok_or_else(|| "That object is no longer there.".to_string())?;
        return Ok(ObjectMetadataView { headers: meta.headers, etag: meta.etag, version: meta.version });
    }
    Err("Object details are available for cloud storage servers.".to_string())
}

/// Previous versions of one cloud object (newest first; latest flagged).
pub fn object_versions(server_id: &str, remote_path: &str, password: &str) -> Result<Vec<ObjectRevisionView>, String> {
    check_remote_path(remote_path)?;
    let profile = find_server(server_id)?;
    if is_s3(&profile) {
        let cfg = s3_config(&profile, password);
        let (bucket, key) = s3_bucket_prefix(remote_path);
        if bucket.is_empty() || key.is_empty() {
            return Err("Choose an object first.".to_string());
        }
        return Ok(crate::s3::list_versions(&cfg, &bucket, &key)?
            .into_iter()
            .map(|v| ObjectRevisionView { id: v.id, modified_ms: v.modified_ms, size: v.size, is_latest: v.is_latest })
            .collect());
    }
    if is_azure(&profile) {
        let cfg = azure_config(password)?;
        let (container, key) = azure_container_prefix(remote_path);
        if container.is_empty() || key.is_empty() {
            return Err("Choose an object first.".to_string());
        }
        return Ok(crate::azure::list_versions(&cfg, &container, &key)?
            .into_iter()
            .map(|v| ObjectRevisionView { id: v.id, modified_ms: v.modified_ms, size: v.size, is_latest: v.is_latest })
            .collect());
    }
    if is_gcs(&profile) {
        let creds = gcs_credentials(password)?;
        let (bucket, key) = s3_bucket_prefix(remote_path);
        if bucket.is_empty() || key.is_empty() {
            return Err("Choose an object first.".to_string());
        }
        return Ok(crate::gcs::list_versions(&creds, &bucket, &key)?
            .into_iter()
            .map(|v| ObjectRevisionView { id: v.id, modified_ms: v.modified_ms, size: v.size, is_latest: v.is_latest })
            .collect());
    }
    Err("Version history is available for cloud storage servers.".to_string())
}

/// Restore a previous version as current (ETag/generation-guarded).
pub fn restore_object_version(server_id: &str, remote_path: &str, revision_id: &str, expected_etag: &str, expected_version: Option<&str>, password: &str) -> Result<(), String> {
    check_remote_path(remote_path)?;
    let profile = find_server(server_id)?;
    if is_s3(&profile) {
        let cfg = s3_config(&profile, password);
        let (bucket, key) = s3_bucket_prefix(remote_path);
        return crate::s3::restore_version(&cfg, &bucket, &key, revision_id, expected_etag, expected_version);
    }
    if is_azure(&profile) {
        let cfg = azure_config(password)?;
        let (container, key) = azure_container_prefix(remote_path);
        return crate::azure::restore_version(&cfg, &container, &key, revision_id, expected_etag, expected_version);
    }
    if is_gcs(&profile) {
        let creds = gcs_credentials(password)?;
        let (bucket, key) = s3_bucket_prefix(remote_path);
        return crate::gcs::restore_version(&creds, &bucket, &key, revision_id, expected_version);
    }
    Err("Version restore is available for cloud storage servers.".to_string())
}

/// Expiring download link (1h / 1d / 7d upstream choices enforced server-side).
pub fn object_download_link(server_id: &str, remote_path: &str, expires_secs: i64, password: &str) -> Result<String, String> {
    check_remote_path(remote_path)?;
    let profile = find_server(server_id)?;
    if is_s3(&profile) {
        let cfg = s3_config(&profile, password);
        let (bucket, key) = s3_bucket_prefix(remote_path);
        if bucket.is_empty() || key.is_empty() {
            return Err("Choose an object first.".to_string());
        }
        return crate::s3::presigned_download_url(&cfg, &bucket, &key, expires_secs);
    }
    if is_azure(&profile) {
        let cfg = azure_config(password)?;
        let (container, key) = azure_container_prefix(remote_path);
        if container.is_empty() || key.is_empty() {
            return Err("Choose an object first.".to_string());
        }
        return crate::azure::presigned_download_url(&cfg, &container, &key, expires_secs, None);
    }
    if is_gcs(&profile) {
        let creds = gcs_credentials(password)?;
        let (bucket, key) = s3_bucket_prefix(remote_path);
        if bucket.is_empty() || key.is_empty() {
            return Err("Choose an object first.".to_string());
        }
        return crate::gcs::presigned_download_url(&creds, &bucket, &key, expires_secs);
    }
    Err("Download links are available for cloud storage servers.".to_string())
}

fn upload_into_inner(server_id: &str, local_paths: &[PathBuf], dest_dir: &str, password: &str, overwrite: bool) -> Result<Vec<String>, String> {
    check_remote_path(dest_dir)?;
    let probe = find_server(server_id)?;
    if is_gcs(&probe) || is_azure(&probe) {
        if overwrite {
            return Err("Save-back overwrite is not available for cloud storage servers.".to_string());
        }
        let mut landed = Vec::new();
        for local in local_paths {
            let meta = fs::symlink_metadata(local).map_err(|_| format!("'{}' does not exist.", local.display()))?;
            if meta.file_type().is_symlink() {
                continue;
            }
            let name = local.file_name().and_then(|s| s.to_str()).ok_or_else(|| format!("'{}' has no usable name.", local.display()))?;
            if meta.is_dir() {
                let base = format!("{}/{}", dest_dir.trim_end_matches('/'), name);
                upload_object_tree(server_id, &probe, password, local, &base)?;
                landed.push(format!("{}://{}/{}/", if is_gcs(&probe) { "gs" } else { "azure" }, server_id, base.trim_start_matches('/')));
            } else if meta.is_file() {
                let keydest = if dest_dir == "/" { format!("/{}", name) } else { format!("{}/{}", dest_dir.trim_end_matches('/'), name) };
                upload_object_file(server_id, &probe, password, local, &keydest)?;
                landed.push(format!("{}://{}/{}", if is_gcs(&probe) { "gs" } else { "azure" }, server_id, keydest.trim_start_matches('/')));
            }
        }
        return Ok(landed);
    }
    if is_s3(&probe) {
        if overwrite {
            return Err("Save-back overwrite is not available for S3 servers.".to_string());
        }
        let cfg = s3_config(&probe, password);
        let (bucket, prefix) = s3_bucket_prefix(dest_dir);
        let mut landed = Vec::new();
        for local in local_paths {
            let meta = fs::symlink_metadata(local).map_err(|_| format!("'{}' does not exist.", local.display()))?;
            if meta.file_type().is_symlink() {
                continue;
            }
            let name = local.file_name().and_then(|s| s.to_str()).ok_or_else(|| format!("'{}' has no usable name.", local.display()))?;
            if meta.is_dir() {
                // Recurse with prefix joins; upload_object refuses overwrites per-object.
                let base = format!("{}/{}", prefix.trim_end_matches('/'), name);
                upload_s3_tree(server_id, &probe, password, local, &format!("{}/{}", bucket, base))?;
                landed.push(format!("s3://{}/{}/", server_id, base));
            } else if meta.is_file() {
                let key = if prefix.is_empty() { name.to_string() } else { format!("{}/{}", prefix.trim_end_matches('/'), name) };
                let dest_path = format!("/{}/{}", bucket, key);
                upload_object_file(server_id, &probe, password, local, &dest_path)?;
                landed.push(format!("s3://{}/{}", server_id, key));
            }
        }
        return Ok(landed);
    }
    if is_sftp(&probe) {
        let kp = vault_get(&key_vault_id(server_id));
        return if overwrite {
            crate::sftp::upload_into_sftp_force(server_id, local_paths, dest_dir, password, kp.as_deref())
        } else {
            crate::sftp::upload_into_sftp(server_id, local_paths, dest_dir, password, kp.as_deref())
        };
    }
    require_protected(&find_server(server_id)?)?;
    let mut landed = Vec::new();
    for local in local_paths {
        let meta = fs::symlink_metadata(local).map_err(|_| format!("'{}' does not exist.", local.display()))?;
        if meta.file_type().is_symlink() {
            continue;
        }
        let name = local.file_name().and_then(|s| s.to_str()).ok_or_else(|| format!("'{}' has no usable name.", local.display()))?;
        let profile = find_server(server_id)?;
        let mut ftp = connect_stream(&profile, password)?;
        let remote = join_remote(dest_dir, name);
        let result: Result<(), String> = if meta.is_dir() {
            let _ = ftp.mkdir(&remote);
            upload_tree(&mut ftp, local, &remote, overwrite)
        } else if meta.is_file() {
            // NB3 fix: FTP STOR overwrites silently — refuse when target exists
            // (save-back passes overwrite=true for its own staged file only).
            if !overwrite && remote_exists(&mut ftp, &remote) {
                let _ = ftp.quit();
                return Err(format!("“{}” already exists on the server. Nothing was overwritten.", name));
            }
            let mut input = fs::File::open(local).map_err(|e| format!("Could not read '{}': {}", local.display(), e))?;
            ftp.put_file(&remote, &mut input)
                .map(|_| ())
                .map_err(|e| format!("Could not upload '{}': {}", local.display(), ftp_error(e)))
        } else {
            Ok(())
        };
        finish(ftp, result)?;
        landed.push(format!("ftp://{}/{}", server_id, remote.trim_start_matches('/')));
    }
    Ok(landed)
}

fn read_slice(path: &Path, offset: i64, len: usize) -> Result<Vec<u8>, String> {
    use std::io::{Read as _, Seek as _, SeekFrom};
    let mut f = std::fs::File::open(path).map_err(|e| format!("Could not read '{}': {}", path.display(), e))?;
    f.seek(SeekFrom::Start(offset as u64)).map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; len];
    f.read_exact(&mut buf).map_err(|e| format!("Could not read '{}': {}", path.display(), e))?;
    Ok(buf)
}

fn upload_object_tree(server_id: &str, profile: &ServerProfile, password: &str, local_dir: &Path, dest_prefix: &str) -> Result<(), String> {
    let read = fs::read_dir(local_dir).map_err(|e| format!("Could not read '{}': {}", local_dir.display(), e))?;
    for entry in read {
        let entry = entry.map_err(|e| e.to_string())?;
        let meta = fs::symlink_metadata(entry.path()).map_err(|e| e.to_string())?;
        if meta.file_type().is_symlink() {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(|s| s.to_string()) else { continue };
        let key = format!("{}/{}", dest_prefix.trim_end_matches('/'), name);
        if meta.is_dir() {
            upload_object_tree(server_id, profile, password, &entry.path(), &key)?;
        } else if meta.is_file() {
            upload_object_file(server_id, profile, password, &entry.path(), &key)?;
        }
        let _ = server_id;
    }
    Ok(())
}

/// Upload one file to S3/Azure/GCS. Files ≥32 MiB go resumable-multipart
/// with a sealed ticket so an interrupted upload resumes after relaunch;
/// smaller files use the existing no-overwrite single PUT.
pub fn upload_object_file(server_id: &str, profile: &ServerProfile, password: &str, local: &Path, dest_path: &str) -> Result<(), String> {
    let fingerprint = crate::upload_journal::fingerprint_of(local)?;
    if fingerprint.size < crate::upload_journal::MULTIPART_THRESHOLD {
        let data = fs::read(local).map_err(|e| format!("Could not read '{}': {}", local.display(), e))?;
        if is_s3(profile) {
            let cfg = s3_config(profile, password);
            let (bucket, key) = s3_bucket_prefix(dest_path);
            return crate::s3::upload_object(&cfg, &bucket, &key, &data);
        }
        if is_azure(profile) {
            let cfg = azure_config(password)?;
            let (container, key) = azure_container_prefix(dest_path);
            return crate::azure::upload_blob(&cfg, &container, &key, &data);
        }
        if is_gcs(profile) {
            let creds = gcs_credentials(password)?;
            let (bucket, key) = s3_bucket_prefix(dest_path);
            return crate::gcs::upload_object(&creds, &bucket, &key, &data);
        }
        return Err("Resumable uploads are available for cloud storage servers.".to_string());
    }
    upload_object_resumable(server_id, profile, password, local, dest_path, None)
}

/// Upload (or resume) one large file. `ticket_id` resumes a sealed ticket;
/// None creates a fresh ticket (returned via the receipt path on success).
pub fn upload_object_resumable(
    server_id: &str,
    profile: &ServerProfile,
    password: &str,
    local: &Path,
    dest_path: &str,
    ticket_id: Option<&str>,
) -> Result<(), String> {
    let dest_dir = dest_path.rsplit_once('/').map(|(d, _)| if d.is_empty() { "/" } else { d }).unwrap_or("/");
    let ticket = match ticket_id {
        Some(id) => {
            let t = crate::upload_journal::load_ticket(id)?;
            crate::upload_journal::validate_ticket(&t)?;
            if t.server_id != server_id || t.dest_dir != dest_dir {
                return Err("That upload ticket belongs to a different destination.".to_string());
            }
            Some(t)
        }
        None => crate::upload_journal::create_ticket(local, server_id, dest_dir, false)?,
    };
    let Some(ticket) = ticket else {
        // Below threshold after all: single PUT.
        let data = fs::read(local).map_err(|e| format!("Could not read '{}': {}", local.display(), e))?;
        if is_s3(profile) {
            let cfg = s3_config(profile, password);
            let (bucket, key) = s3_bucket_prefix(dest_path);
            return crate::s3::upload_object(&cfg, &bucket, &key, &data);
        }
        if is_azure(profile) {
            let cfg = azure_config(password)?;
            let (container, key) = azure_container_prefix(dest_path);
            return crate::azure::upload_blob(&cfg, &container, &key, &data);
        }
        if is_gcs(profile) {
            let creds = gcs_credentials(password)?;
            let (bucket, key) = s3_bucket_prefix(dest_path);
            return crate::gcs::upload_object(&creds, &bucket, &key, &data);
        }
        return Err("Resumable uploads are available for cloud storage servers.".to_string());
    };
    let result = upload_with_ticket(server_id, profile, password, local, dest_path, &ticket);
    match &result {
        Ok(()) => {
            let _ = crate::upload_journal::retire_ticket(&ticket.id);
        }
        Err(_) => {
            // Keep the sealed ticket + receipt: the next run resumes.
        }
    }
    result
}

fn upload_with_ticket(server_id: &str, profile: &ServerProfile, password: &str, local: &Path, dest_path: &str, ticket: &crate::upload_journal::UploadTicket) -> Result<(), String> {
    use crate::upload_journal::{load_receipt, save_receipt, UploadReceipt};
    let size = ticket.fingerprint.size;
    let part_size: i64 = 8 << 20;
    let mut receipt = load_receipt(&ticket.id)?;
    if is_s3(profile) {
        let cfg = s3_config(profile, password);
        let (bucket, key) = s3_bucket_prefix(dest_path);
        if bucket.is_empty() || key.is_empty() {
            return Err("Choose a bucket and object first.".to_string());
        }
        if let Some(r) = &receipt {
            if r.completed {
                return Ok(());
            }
        }
        let (upload_id, publication_id, dest_etag) = match &receipt {
            Some(r) => (r.upload_id.clone(), r.publication_id.clone(), r.destination_etag.clone()),
            None => {
                // Destination precondition: refuse replacing an existing object.
                if crate::s3::object_metadata(&cfg, &bucket, &key, None)?.is_some() {
                    return Err(format!("“{}” already exists in the bucket. Nothing was overwritten.", key.rsplit('/').next().unwrap_or(&key)));
                }
                let publication_id = crate::upload_journal::new_ticket_id();
                let upload_id = crate::s3::begin_multipart(&cfg, &bucket, &key, &publication_id)?;
                let r = UploadReceipt {
                    ticket_id: ticket.id.clone(),
                    publication_id: publication_id.clone(),
                    upload_id: upload_id.clone(),
                    part_size,
                    destination_etag: None,
                    completed: false,
                };
                save_receipt(&r)?;
                (upload_id, publication_id, None)
            }
        };
        let _ = dest_etag;
        // Resume: trust only parts the service lists for this upload ID.
        let previous = match crate::s3::list_parts(&cfg, &bucket, &key, &upload_id) {
            Ok(parts) => parts,
            Err(e) if e == "NoSuchUpload" => {
                // The commit may have landed before we crashed: verify by metadata marker.
                if let Some(meta) = crate::s3::object_metadata(&cfg, &bucket, &key, None)? {
                    let marker = meta.headers.iter().find(|(k, _)| k == "x-amz-meta-strata-upload-id").map(|(_, v)| v.clone());
                    let len = meta.headers.iter().find(|(k, _)| k == "content-length").and_then(|(_, v)| v.parse::<i64>().ok());
                    if marker.as_deref() == Some(publication_id.as_str()) && len == Some(size) {
                        save_receipt(&UploadReceipt { ticket_id: ticket.id.clone(), publication_id, upload_id, part_size, destination_etag: None, completed: true })?;
                        return Ok(());
                    }
                }
                return Err("It changed in the bucket while it was being read. Reload the folder and try again.".to_string());
            }
            Err(e) => return Err(e),
        };
        let done: std::collections::HashMap<i64, crate::s3::MultipartPart> = previous.into_iter().map(|p| (p.number, p)).collect();
        let mut completed_parts: Vec<crate::s3::MultipartPart> = Vec::new();
        let count = ((size - 1) / part_size + 1).max(1);
        for part in 1..=count {
            let offset = (part - 1) * part_size;
            let length = (size - offset).min(part_size) as usize;
            if let Some(existing) = done.get(&part) {
                if existing.size != length as i64 {
                    return Err("It changed in the bucket while it was being read. Reload the folder and try again.".to_string());
                }
                completed_parts.push(existing.clone());
                continue;
            }
            let data = read_slice(local, offset, length)?;
            let etag = crate::s3::upload_part(&cfg, &bucket, &key, &upload_id, part, &data)?;
            completed_parts.push(crate::s3::MultipartPart { number: part, etag, size: length as i64 });
        }
        crate::upload_journal::verify_fingerprint(local, &ticket.fingerprint)?;
        crate::s3::complete_multipart(&cfg, &bucket, &key, &upload_id, &completed_parts, None)?;
        receipt = Some(UploadReceipt { ticket_id: ticket.id.clone(), publication_id, upload_id, part_size, destination_etag: None, completed: true });
        save_receipt(receipt.as_ref().unwrap())?;
        return Ok(());
    }
    if is_azure(profile) {
        let cfg = azure_config(password)?;
        let (container, key) = azure_container_prefix(dest_path);
        if container.is_empty() || key.is_empty() {
            return Err("Choose a container and object first.".to_string());
        }
        if let Some(r) = &receipt {
            if r.completed {
                return Ok(());
            }
        }
        // Published-marker check (crash after Put Block List).
        if let Some(r) = &receipt {
            if let Some(meta) = crate::azure::object_metadata(&cfg, &container, &key, None)? {
                let marker = meta.headers.iter().find(|(k, _)| k == "x-ms-meta-stratauploadid").map(|(_, v)| v.clone());
                let len = meta.headers.iter().find(|(k, _)| k == "content-length").and_then(|(_, v)| v.parse::<i64>().ok());
                if marker.as_deref() == Some(r.publication_id.as_str()) && len == Some(size) {
                    save_receipt(&UploadReceipt { ticket_id: ticket.id.clone(), publication_id: r.publication_id.clone(), upload_id: r.upload_id.clone(), part_size, destination_etag: None, completed: true })?;
                    return Ok(());
                }
            }
        }
        let (publication_id, upload_id) = match &receipt {
            Some(r) => (r.publication_id.clone(), r.upload_id.clone()),
            None => {
                if crate::azure::object_metadata(&cfg, &container, &key, None)?.is_some() {
                    return Err(format!("“{}” already exists in the container. Nothing was overwritten.", key.rsplit('/').next().unwrap_or(&key)));
                }
                let publication_id = crate::upload_journal::new_ticket_id();
                let upload_id = publication_id.clone();
                save_receipt(&UploadReceipt {
                    ticket_id: ticket.id.clone(),
                    publication_id: publication_id.clone(),
                    upload_id: upload_id.clone(),
                    part_size,
                    destination_etag: None,
                    completed: false,
                })?;
                (publication_id, upload_id)
            }
        };
        let block_id_for = |n: i64| -> String {
            use base64::{engine::general_purpose::STANDARD, Engine as _};
            STANDARD.encode(format!("{}-{:08}", upload_id, n))
        };
        let staged = crate::azure::list_uncommitted_blocks(&cfg, &container, &key)?;
        let staged_map: std::collections::HashMap<String, i64> = staged.into_iter().collect();
        let count = ((size - 1) / part_size + 1).max(1);
        let mut block_ids: Vec<String> = Vec::new();
        for part in 0..count {
            let offset = part * part_size;
            let length = (size - offset).min(part_size) as usize;
            let bid = block_id_for(part);
            if staged_map.get(&bid) != Some(&(length as i64)) {
                let data = read_slice(local, offset, length)?;
                crate::azure::put_block(&cfg, &container, &key, &bid, &data)?;
            }
            block_ids.push(bid);
        }
        crate::upload_journal::verify_fingerprint(local, &ticket.fingerprint)?;
        crate::azure::commit_block_list(&cfg, &container, &key, &block_ids, None, &publication_id)?;
        save_receipt(&UploadReceipt { ticket_id: ticket.id.clone(), publication_id, upload_id, part_size, destination_etag: None, completed: true })?;
        return Ok(());
    }
    if is_gcs(profile) {
        let creds = gcs_credentials(password)?;
        let (bucket, key) = s3_bucket_prefix(dest_path);
        if bucket.is_empty() || key.is_empty() {
            return Err("Choose a bucket and object first.".to_string());
        }
        if let Some(r) = &receipt {
            if r.completed {
                return Ok(());
            }
            // Resume: query accepted bytes; 404/410/2xx means published-or-expired.
            match crate::gcs::resumable_accepted(&r.upload_id, size) {
                Ok(accepted) if accepted >= size => {
                    // Verify published marker before declaring done.
                    if let Some(meta) = crate::gcs::object_metadata(&creds, &bucket, &key)? {
                        let marker = meta.headers.iter().find(|(k, _)| k == "x-goog-meta-strata-upload-id").map(|(_, v)| v.clone());
                        let len = meta.headers.iter().find(|(k, _)| k == "content-length").and_then(|(_, v)| v.parse::<i64>().ok());
                        if marker.as_deref() == Some(r.publication_id.as_str()) && len == Some(size) {
                            save_receipt(&UploadReceipt { ticket_id: ticket.id.clone(), publication_id: r.publication_id.clone(), upload_id: r.upload_id.clone(), part_size, destination_etag: None, completed: true })?;
                            return Ok(());
                        }
                    }
                    return Err("It changed in the bucket while it was being read. Reload the folder and try again.".to_string());
                }
                Ok(start) => {
                    let mut offset = start;
                    while offset < size {
                        let length = (size - offset).min(part_size) as usize;
                        let data = read_slice(local, offset, length)?;
                        offset = crate::gcs::resumable_stage(&r.upload_id, offset, &data, size)?;
                    }
                    crate::upload_journal::verify_fingerprint(local, &ticket.fingerprint)?;
                    save_receipt(&UploadReceipt { ticket_id: ticket.id.clone(), publication_id: r.publication_id.clone(), upload_id: r.upload_id.clone(), part_size, destination_etag: None, completed: true })?;
                    return Ok(());
                }
                Err(_) => {
                    // Session expired: fall through to a fresh ticket receipt below.
                }
            }
        }
        if crate::gcs::object_metadata(&creds, &bucket, &key)?.is_some() {
            return Err(format!("“{}” already exists in the bucket. Nothing was overwritten.", key.rsplit('/').next().unwrap_or(&key)));
        }
        let publication_id = crate::upload_journal::new_ticket_id();
        let session_url = crate::gcs::begin_resumable_upload(&creds, &bucket, &key, size, &publication_id, None)?;
        save_receipt(&UploadReceipt {
            ticket_id: ticket.id.clone(),
            publication_id: publication_id.clone(),
            upload_id: session_url.clone(),
            part_size,
            destination_etag: None,
            completed: false,
        })?;
        let mut offset: i64 = 0;
        if size == 0 {
            crate::gcs::resumable_stage(&session_url, 0, &[], 0)?;
        }
        while offset < size {
            let length = (size - offset).min(part_size) as usize;
            let data = read_slice(local, offset, length)?;
            offset = crate::gcs::resumable_stage(&session_url, offset, &data, size)?;
        }
        crate::upload_journal::verify_fingerprint(local, &ticket.fingerprint)?;
        save_receipt(&UploadReceipt { ticket_id: ticket.id.clone(), publication_id, upload_id: session_url, part_size, destination_etag: None, completed: true })?;
        let _ = server_id;
        return Ok(());
    }
    Err("Resumable uploads are available for cloud storage servers.".to_string())
}

fn upload_s3_tree(server_id: &str, profile: &ServerProfile, password: &str, local_dir: &Path, prefix: &str) -> Result<(), String> {
    let read = fs::read_dir(local_dir).map_err(|e| format!("Could not read '{}': {}", local_dir.display(), e))?;
    for entry in read {
        let entry = entry.map_err(|e| e.to_string())?;
        let meta = fs::symlink_metadata(entry.path()).map_err(|e| e.to_string())?;
        if meta.file_type().is_symlink() {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(|s| s.to_string()) else { continue };
        let key = format!("{}/{}", prefix.trim_end_matches('/'), name);
        if meta.is_dir() {
            upload_s3_tree(server_id, profile, password, &entry.path(), &key)?;
        } else if meta.is_file() {
            let bucket = prefix.split('/').next().unwrap_or("").to_string();
            let dest_path = format!("/{}/{}", bucket, key);
            upload_object_file(server_id, profile, password, &entry.path(), &dest_path)?;
        }
    }
    Ok(())
}

fn upload_tree(ftp: &mut Ftp, local_dir: &Path, remote_dir: &str, overwrite: bool) -> Result<(), String> {
    let read = fs::read_dir(local_dir).map_err(|e| format!("Could not read '{}': {}", local_dir.display(), e))?;
    for entry in read {
        let entry = entry.map_err(|e| format!("Could not read '{}': {}", local_dir.display(), e))?;
        let meta = fs::symlink_metadata(entry.path()).map_err(|e| format!("Could not read '{}': {}", entry.path().display(), e))?;
        if meta.file_type().is_symlink() {
            continue;
        }
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let remote = join_remote(remote_dir, name);
        if meta.is_dir() {
            let _ = ftp.mkdir(&remote);
            upload_tree(ftp, &entry.path(), &remote, overwrite)?;
        } else if meta.is_file() {
            if !overwrite && remote_exists(ftp, &remote) {
                return Err(format!("“{}” already exists on the server. Nothing was overwritten.", name));
            }
            let mut input = fs::File::open(entry.path()).map_err(|e| format!("Could not read '{}': {}", entry.path().display(), e))?;
            ftp.put_file(&remote, &mut input)
                .map(|_| ())
                .map_err(|e| format!("Could not upload '{}': {}", entry.path().display(), ftp_error(e)))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write as _};
    use std::net::{TcpListener, TcpStream};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_root(tag: &str) -> PathBuf {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("superfiles-remote-{}-{}-{}", tag, std::process::id(), n));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    // ---------- minimal in-process FTP server (plain FTP only) ----------

    struct ToyFtp {
        port: u16,
        handle: Option<std::thread::JoinHandle<()>>,
        stop: Arc<AtomicU64>,
    }

    impl ToyFtp {
        fn spawn(root: PathBuf, mlsd: bool) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            listener.set_nonblocking(true).unwrap();
            let port = listener.local_addr().unwrap().port();
            let stop = Arc::new(AtomicU64::new(0));
            let stop_clone = Arc::clone(&stop);
            let handle = std::thread::spawn(move || Self::serve(listener, root, mlsd, stop_clone));
            ToyFtp { port, handle: Some(handle), stop }
        }

        fn serve(listener: TcpListener, root: PathBuf, mlsd: bool, stop: Arc<AtomicU64>) {
            loop {
                if stop.load(Ordering::Relaxed) != 0 {
                    break;
                }
                match listener.accept() {
                    Ok((stream, _)) => Self::handle(stream, &root, mlsd),
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(20));
                    }
                    Err(_) => break,
                }
            }
        }

        fn handle(stream: TcpStream, root: &Path, mlsd: bool) {
            // Accepted sockets inherit the listener's non-blocking mode:
            // reads must block (with a timeout) for the command loop.
            let _ = stream.set_nonblocking(false);
            let _ = stream.set_read_timeout(Some(Duration::from_secs(15)));
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut writer = stream;
            let mut cwd = PathBuf::from("/");
            let mut user = String::new();
            let mut logged_in = false;
            let mut pasv: Option<TcpListener> = None;
            let mut rnfr: Option<PathBuf> = None;
            let reply = |w: &mut TcpStream, s: &str| {
                let _ = w.write_all(format!("{}\r\n", s).as_bytes());
                let _ = w.flush();
            };
            reply(&mut writer, "220 toy ftp ready");
            let resolve = |cwd: &PathBuf, arg: &str| -> Option<PathBuf> {
                let joined = if arg.starts_with('/') {
                    PathBuf::from(arg)
                } else if cwd.as_os_str() == "/" {
                    PathBuf::from(format!("/{}", arg))
                } else {
                    cwd.join(arg)
                };
                let mut clean = PathBuf::from("/");
                for comp in joined.components() {
                    use std::path::Component::*;
                    match comp {
                        RootDir | CurDir | Prefix(_) => {}
                        ParentDir => {
                            clean.pop();
                        }
                        Normal(c) => clean.push(c),
                    }
                }
                Some(clean)
            };
            let local = |vpath: &Path| -> PathBuf {
                let rel = vpath.strip_prefix("/").unwrap_or(vpath);
                root.join(rel)
            };
            let mut line = String::new();
            loop {
                line.clear();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    break;
                }
                let text = line.trim_end_matches(['\r', '\n']).to_string();
                let (verb, arg) = match text.split_once(' ') {
                    Some((v, a)) => (v.to_uppercase(), a.trim().to_string()),
                    None => (text.to_uppercase(), String::new()),
                };
                match verb.as_str() {
                    "USER" => {
                        user = arg;
                        reply(&mut writer, "331 password please");
                    }
                    "PASS" => {
                        if (user == "tester" && arg == "secret") || user.eq_ignore_ascii_case("anonymous") {
                            logged_in = true;
                            reply(&mut writer, "230 logged in");
                        } else {
                            reply(&mut writer, "530 login failed");
                        }
                    }
                    "SYST" => reply(&mut writer, "215 UNIX Type: L8"),
                    "FEAT" => {
                        reply(&mut writer, "211-Features:");
                        reply(&mut writer, "211 End");
                    }
                    "PWD" => reply(&mut writer, &format!("257 \"{}\" is current", cwd.display())),
                    "TYPE" => reply(&mut writer, "200 type set"),
                    "QUIT" => {
                        reply(&mut writer, "221 bye");
                        break;
                    }
                    _ if !logged_in => reply(&mut writer, "530 login first"),
                    "CWD" => {
                        let v = resolve(&cwd, &arg).unwrap();
                        if local(&v).is_dir() {
                            cwd = v;
                            reply(&mut writer, "250 ok");
                        } else {
                            reply(&mut writer, "550 no such dir");
                        }
                    }
                    "PASV" => {
                        let data = TcpListener::bind("127.0.0.1:0").unwrap();
                        let p = data.local_addr().unwrap().port();
                        pasv = Some(data);
                        reply(&mut writer, &format!("227 Entering Passive Mode (127,0,0,1,{},{}).", p / 256, p % 256));
                    }
                    "LIST" | "NLST" | "MLSD" => {
                        if verb == "MLSD" && !mlsd {
                            reply(&mut writer, "502 MLSD not implemented");
                            continue;
                        }
                        let v = if arg.is_empty() { cwd.clone() } else { resolve(&cwd, &arg).unwrap() };
                        let target = local(&v);
                        let Some(data) = pasv.take() else {
                            reply(&mut writer, "425 use PASV first");
                            continue;
                        };
                        reply(&mut writer, "150 opening data");
                        let mut body = String::new();
                        if target.is_dir() {
                            let mut names: Vec<_> = fs::read_dir(&target).map(|rd| rd.filter_map(|e| e.ok()).collect()).unwrap_or_default();
                            names.sort_by_key(|e| e.file_name());
                            for entry in names {
                                let name = entry.file_name().to_string_lossy().into_owned();
                                let meta = fs::symlink_metadata(entry.path()).unwrap();
                                if verb == "MLSD" {
                                    let kind = if meta.is_dir() { "dir" } else { "file" };
                                    body.push_str(&format!("type={};size={};modify=20240102150405; {}\r\n", kind, meta.len(), name));
                                } else if verb == "NLST" {
                                    body.push_str(&format!("{}\r\n", name));
                                } else if meta.is_dir() {
                                    body.push_str(&format!("drwxr-xr-x 2 owner group 4096 Jan  2 15:04 {}\r\n", name));
                                } else {
                                    body.push_str(&format!("-rw-r--r-- 1 owner group {} Jan  2 15:04 {}\r\n", meta.len(), name));
                                }
                            }
                        } else if target.is_file() {
                            let name = target.file_name().unwrap().to_string_lossy().into_owned();
                            let meta = fs::symlink_metadata(&target).unwrap();
                            if verb == "MLSD" {
                                body.push_str(&format!("type=file;size={};modify=20240102150405; {}\r\n", meta.len(), name));
                            } else if verb == "NLST" {
                                body.push_str(&format!("{}\r\n", name));
                            } else {
                                body.push_str(&format!("-rw-r--r-- 1 owner group {} Jan  2 15:04 {}\r\n", meta.len(), name));
                            }
                        }
                        if let Ok((mut data_stream, _)) = data.accept() {
                            let _ = data_stream.write_all(body.as_bytes());
                        }
                        reply(&mut writer, "226 done");
                    }
                    "RETR" => {
                        let v = resolve(&cwd, &arg).unwrap();
                        let target = local(&v);
                        let Ok(bytes) = fs::read(&target) else {
                            reply(&mut writer, "550 not found");
                            continue;
                        };
                        let Some(data) = pasv.take() else {
                            reply(&mut writer, "425 use PASV first");
                            continue;
                        };
                        reply(&mut writer, "150 opening data");
                        if let Ok((mut s, _)) = data.accept() {
                            let _ = s.write_all(&bytes);
                        }
                        reply(&mut writer, "226 done");
                    }
                    "STOR" => {
                        let v = resolve(&cwd, &arg).unwrap();
                        let target = local(&v);
                        let Some(data) = pasv.take() else {
                            reply(&mut writer, "425 use PASV first");
                            continue;
                        };
                        reply(&mut writer, "150 opening data");
                        let mut bytes = Vec::new();
                        if let Ok((mut s, _)) = data.accept() {
                            let _ = s.read_to_end(&mut bytes);
                        }
                        if let Some(parent) = target.parent() {
                            let _ = fs::create_dir_all(parent);
                        }
                        let _ = fs::write(&target, &bytes);
                        reply(&mut writer, "226 done");
                    }
                    "DELE" => {
                        let v = resolve(&cwd, &arg).unwrap();
                        if fs::remove_file(local(&v)).is_ok() {
                            reply(&mut writer, "250 deleted");
                        } else {
                            reply(&mut writer, "550 not found");
                        }
                    }
                    "MKD" => {
                        let v = resolve(&cwd, &arg).unwrap();
                        if fs::create_dir(local(&v)).is_ok() {
                            reply(&mut writer, "257 created");
                        } else {
                            reply(&mut writer, "550 failed");
                        }
                    }
                    "RMD" => {
                        let v = resolve(&cwd, &arg).unwrap();
                        if fs::remove_dir(local(&v)).is_ok() {
                            reply(&mut writer, "250 removed");
                        } else {
                            reply(&mut writer, "550 failed");
                        }
                    }
                    "RNFR" => {
                        rnfr = Some(resolve(&cwd, &arg).unwrap());
                        reply(&mut writer, "350 ready");
                    }
                    "RNTO" => {
                        if let Some(from) = rnfr.take() {
                            let to = resolve(&cwd, &arg).unwrap();
                            if fs::rename(local(&from), local(&to)).is_ok() {
                                reply(&mut writer, "250 renamed");
                            } else {
                                reply(&mut writer, "550 failed");
                            }
                        } else {
                            reply(&mut writer, "503 bad sequence");
                        }
                    }
                    _ => reply(&mut writer, "502 not implemented"),
                }
            }
        }
    }

    impl Drop for ToyFtp {
        fn drop(&mut self) {
            self.stop.store(1, Ordering::Relaxed);
            if let Some(h) = self.handle.take() {
                let _ = h.join();
            }
        }
    }

    /// Run `f` with a saved toy profile (shared lock via `with_saved_profile`).
    fn with_saved_toy<R>(root: &Path, toy: &ToyFtp, f: impl FnOnce(&ServerProfile) -> R) -> R {
        super::with_saved_profile(toy_profile(root, toy), Some("secret"), f)
    }

    fn toy_profile(root: &Path, toy: &ToyFtp) -> ServerProfile {
        let _ = root;
        ServerProfile {
            id: format!("test-{}-{}", std::process::id(), toy.port),
            name: "Toy".to_string(),
            host: "127.0.0.1".to_string(),
            user: Some("tester".to_string()),
            port: Some(toy.port),
            protection: "plain".to_string(),
            path: Some("/".to_string()),
            kind: "ftp".to_string(),
            key_path: None,
            agent: true,
            jumps: Vec::new(),
        }
    }

    #[test]
    fn address_parsing_mirrors_profile_rules() {
        let p = parse_server_address("example.com", "plain").unwrap();
        assert_eq!(p.host, "example.com");
        assert_eq!(p.user, None);
        assert_eq!(p.port, None);
        let p = parse_server_address("ftp://me@example.com:2121/srv", "plain").unwrap();
        assert_eq!(p.host, "example.com");
        assert_eq!(p.user.as_deref(), Some("me"));
        assert_eq!(p.port, Some(2121));
        assert_eq!(p.path, "/srv");
        assert!(parse_server_address("ftps://example.com", "plain").unwrap_err().contains("plain"));
        assert!(parse_server_address("ftp://me:pw@example.com", "plain").is_err());
        assert!(parse_server_address("ftp://example.com/x?q=1", "plain").is_err());
        assert!(parse_server_address("ftp://example.com:notaport", "plain").unwrap_err().contains("port"));
        assert!(parse_server_address("", "plain").is_err());
        let p = parse_server_address("[::1]:2121", "explicit").unwrap();
        assert_eq!(p.host, "::1");
        assert_eq!(p.port, Some(2121));
        let p = parse_server_address("user@[2001:db8::1]", "explicit").unwrap();
        assert_eq!(p.host, "2001:db8::1");
        assert_eq!(parse_server_address("example.com", "implicit").unwrap().host, "example.com");
        assert_eq!(default_port("implicit"), 990);
        assert_eq!(default_port("explicit"), 21);
    }

    #[test]
    fn profile_store_roundtrip_and_validation() {
        let _guard = super::TEST_SERVERS_LOCK.lock().unwrap();
        // Back up the real servers file; tests share it.
        let bak = servers_path().map(|p| (p.clone(), p.with_extension("json.testbak")));
        if let Some((p, b)) = bak.as_ref() {
            let _ = fs::copy(p, b);
        }
        let profile = ServerProfile {
            id: String::new(),
            name: "  Office  ".to_string(),
            host: "ftp.example.com".to_string(),
            user: Some("me".to_string()),
            port: Some(21),
            protection: "explicit".to_string(),
            path: Some("/pub".to_string()),
            kind: "ftp".to_string(),
            key_path: None,
            agent: true,
            jumps: Vec::new(),
        };
        let saved = save_server(profile, Some("s3cret"), None, None, None).unwrap();
        assert!(!saved.id.is_empty());
        assert_eq!(saved.name, "Office");
        assert_eq!(vault_get(&saved.id).as_deref(), Some("s3cret"));
        assert!(load_servers().iter().any(|p| p.id == saved.id));
        let mut bad = saved.clone();
        bad.host = String::new();
        assert!(save_server(bad, None, None, None, None).is_err());
        delete_server(&saved.id).unwrap();
        assert!(!load_servers().iter().any(|p| p.id == saved.id));
        assert_eq!(vault_get(&saved.id), None);
        if let Some((p, b)) = bak {
            let _ = fs::remove_file(&p);
            if b.exists() {
                let _ = fs::copy(&b, &p);
                let _ = fs::remove_file(&b);
            }
        }
    }

    #[test]
    fn ftp_list_via_mlsd() {
        let root = temp_root("mlsd");
        fs::create_dir_all(root.join("srv/docs")).unwrap();
        fs::write(root.join("srv/docs/a.txt"), "AAA").unwrap();
        fs::write(root.join("srv/top.txt"), "T").unwrap();
        let toy = ToyFtp::spawn(root.join("srv"), true);
        with_saved_toy(&root, &toy, |saved| {
            let entries = list_remote(&saved.id, "/", "secret").unwrap();
            let names: Vec<_> = entries.iter().map(|e| e.name.clone()).collect();
            assert_eq!(names, vec!["docs", "top.txt"]);
            assert!(entries[0].is_dir);
            assert_eq!(entries[1].size, Some(1));
            assert_eq!(entries[1].path, format!("ftp://{}/top.txt", saved.id));
            assert_eq!(entries[1].extension.as_deref(), Some("txt"));
            assert!(entries[1].modified_ms.unwrap_or(0) > 0);
        });
        drop(toy);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn ftp_list_falls_back_to_parsed_list() {
        let root = temp_root("list");
        fs::create_dir_all(root.join("srv/d")).unwrap();
        fs::write(root.join("srv/f.txt"), "FF").unwrap();
        let toy = ToyFtp::spawn(root.join("srv"), false);
        with_saved_toy(&root, &toy, |saved| {
            let entries = list_remote(&saved.id, "/", "secret").unwrap();
            assert_eq!(entries.iter().map(|e| e.name.clone()).collect::<Vec<_>>(), vec!["d", "f.txt"]);
        });
        drop(toy);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn ftp_auth_and_errors() {
        let root = temp_root("auth");
        fs::create_dir_all(root.join("srv")).unwrap();
        let toy = ToyFtp::spawn(root.join("srv"), true);
        with_saved_toy(&root, &toy, |saved| {
            assert!(list_remote(&saved.id, "/", "wrong").unwrap_err().contains("Login failed"));
            assert!(list_remote("no-such-server", "/", "x").unwrap_err().contains("Unknown server"));
            assert!(list_remote(&saved.id, "relative", "secret").unwrap_err().contains("isn’t valid"));
        });
        drop(toy);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn edit_stage_refuses_plain_ftp() {
        let root = temp_root("editguard");
        fs::create_dir_all(root.join("srv")).unwrap();
        fs::write(root.join("srv/note.txt"), "v1").unwrap();
        let toy = ToyFtp::spawn(root.join("srv"), true);
        with_saved_toy(&root, &toy, |saved| {
            let err = crate::remote_edit::stage_remote_edit(&saved.id, "/note.txt", None).unwrap_err();
            assert!(err.contains("read-only"), "got: {}", err);
        });
    }

    fn jump_base() -> ServerProfile {
        ServerProfile {
            id: "j".into(),
            name: "J".into(),
            host: "target.example".into(),
            user: None,
            port: None,
            protection: "sftp".into(),
            path: None,
            kind: "sftp".into(),
            key_path: None,
            agent: true,
            jumps: vec![
                JumpHop { host: "one.example".into(), user: None, port: None, key_path: None },
                JumpHop { host: "two.example".into(), user: Some("me".into()), port: Some(2222), key_path: None },
            ],
        }
    }

    #[test]
    fn jump_profile_rules() {
        let base = jump_base();
        assert!(validate_profile(&base).is_ok());
        let mut ftp = base.clone();
        ftp.kind = "ftp".into();
        ftp.protection = "explicit".into();
        assert!(validate_profile(&ftp).unwrap_err().contains("SFTP-only"));
        let mut slf = base.clone();
        slf.jumps[1].host = "TARGET.example".into();
        slf.jumps[1].port = None;
        assert!(validate_profile(&slf).unwrap_err().contains("itself"));
        let mut bad = base.clone();
        bad.jumps[0].host = "not a host".into();
        assert!(validate_profile(&bad).unwrap_err().contains("jump host"));
        let mut dup = base.clone();
        dup.jumps[1].host = "ONE.example".into();
        dup.jumps[1].port = None;
        assert!(validate_profile(&dup).unwrap_err().contains("twice"));
        let mut empty = base.clone();
        empty.jumps.push(JumpHop { host: "  ".into(), user: None, port: None, key_path: None });
        assert!(validate_profile(&empty).unwrap_err().contains("jump host"));
    }

    #[test]
    fn shell_refuses_ftp() {
        let root = temp_root("shellguard");
        fs::create_dir_all(root.join("srv")).unwrap();
        let toy = ToyFtp::spawn(root.join("srv"), true);
        with_saved_toy(&root, &toy, |saved| {
            let err = crate::terminal::open_remote_shell(&saved.id, 80, 24).unwrap_err();
            assert!(err.contains("SFTP"), "got: {}", err);
        });
    }

    #[test]
    fn jump_secrets_vault_lifecycle() {
        super::with_saved_profile(jump_base(), None, |saved| {
            let pws = vec![Some("h0".to_string()), Some("h1".to_string())];
            let kps = vec![Some("k0".to_string()), Some("k1".to_string())];
            save_server(saved.clone(), None, None, Some(&pws), Some(&kps)).unwrap();
            assert_eq!(vault_get(&jump_vault_id(&saved.id, 0)).as_deref(), Some("h0"));
            assert_eq!(vault_get(&jump_vault_id(&saved.id, 1)).as_deref(), Some("h1"));
            assert_eq!(vault_get(&jump_key_vault_id(&saved.id, 0)).as_deref(), Some("k0"));
            assert_eq!(vault_get(&jump_key_vault_id(&saved.id, 1)).as_deref(), Some("k1"));
            // Shrinking the chain deletes the dropped hop's secrets only.
            let mut shrunk = saved.clone();
            shrunk.jumps.truncate(1);
            save_server(shrunk, None, None, None, None).unwrap();
            assert_eq!(vault_get(&jump_vault_id(&saved.id, 0)).as_deref(), Some("h0"));
            assert_eq!(vault_get(&jump_vault_id(&saved.id, 1)), None);
            assert_eq!(vault_get(&jump_key_vault_id(&saved.id, 0)).as_deref(), Some("k0"));
            assert_eq!(vault_get(&jump_key_vault_id(&saved.id, 1)), None);
            delete_server(&saved.id).unwrap();
            assert_eq!(vault_get(&jump_vault_id(&saved.id, 0)), None);
            assert_eq!(vault_get(&jump_key_vault_id(&saved.id, 0)), None);
            assert!(find_server(&saved.id).is_err());
        });
    }

    #[test]
    fn legacy_jump_field_migrates() {
        let _guard = super::TEST_SERVERS_LOCK.lock().unwrap();
        let bak = servers_path().map(|p| (p.clone(), p.with_extension("json.testbak")));
        if let Some((p, b)) = bak.as_ref() {
            let _ = fs::copy(p, b);
        }
        let legacy = serde_json::json!([{
            "id": "mig", "name": "Mig", "host": "target.example",
            "protection": "sftp", "kind": "sftp",
            "jump_host": "bastion.example", "jump_user": "me", "jump_port": 2222,
        }]);
        let path = servers_path().unwrap();
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        fs::write(&path, serde_json::to_string(&legacy).unwrap()).unwrap();
        let loaded = load_servers();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].jumps, vec![JumpHop {
            host: "bastion.example".into(),
            user: Some("me".into()),
            port: Some(2222),
            key_path: None,
        }]);
        if let Some((p, b)) = bak {
            let _ = fs::remove_file(&p);
            if b.exists() {
                let _ = fs::copy(&b, &p);
                let _ = fs::remove_file(&b);
            }
        }
    }

    #[test]
    fn protection_guard_blocks_plain_mutations() {
        let plain = ServerProfile {
            id: "x".into(),
            name: "P".into(),
            host: "h".into(),
            user: None,
            port: None,
            protection: "plain".into(),
            path: None,
            kind: "ftp".into(),
            key_path: None,
            agent: true,
            jumps: Vec::new(),
        };
        let mut explicit = plain.clone();
        explicit.protection = "explicit".into();
        let mut implicit = plain.clone();
        implicit.protection = "implicit".into();
        assert!(require_protected(&plain).unwrap_err().contains("protected server"));
        assert!(require_protected(&explicit).is_ok());
        assert!(require_protected(&implicit).is_ok());
    }

    #[test]
    fn ftp_mutations_roundtrip() {
        let root = temp_root("mut");
        fs::create_dir_all(root.join("srv")).unwrap();
        fs::write(root.join("srv/old.txt"), "O").unwrap();
        let toy = ToyFtp::spawn(root.join("srv"), true);
        with_saved_toy(&root, &toy, |saved| {
            // The guard refuses plain profiles before any wire traffic.
            assert!(mkdir_remote(&saved.id, "/newdir", "secret").unwrap_err().contains("protected server"));
            // Wire flow runs through the inner fns on a plain test connection.
            let mut ftp = connect_stream(saved, "secret").unwrap();
            mkdir_inner(&mut ftp, "/newdir").unwrap();
            rename_inner(&mut ftp, "/old.txt", "/new.txt").unwrap();
            rename_inner(&mut ftp, "/new.txt", "/newdir/new.txt").unwrap();
            assert!(root.join("srv/newdir/new.txt").exists());
            delete_inner(&mut ftp, "/newdir/new.txt", false).unwrap();
            assert!(!root.join("srv/newdir/new.txt").exists());
            assert!(delete_remote(&saved.id, "/", true, "secret").unwrap_err().contains("root"));
            assert!(rename_remote(&saved.id, "/newdir", "bad/name", "secret").is_err());
            delete_inner(&mut ftp, "/newdir", true).unwrap();
            assert!(!root.join("srv/newdir").exists());
            let _ = ftp.quit();
        });
        drop(toy);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn ftp_download_upload_roundtrip() {
        let root = temp_root("xfer");
        fs::create_dir_all(root.join("srv/sub")).unwrap();
        fs::write(root.join("srv/sub/deep.bin"), vec![7u8; 3000]).unwrap();
        fs::create_dir_all(root.join("local/nest")).unwrap();
        fs::write(root.join("local/nest/up.txt"), "UP").unwrap();
        let toy = ToyFtp::spawn(root.join("srv"), true);
        with_saved_toy(&root, &toy, |saved| {
            // Download a tree.
            let landed = download_into(&saved.id, &["/sub".to_string()], &root.join("local"), "secret").unwrap();
            assert_eq!(landed.len(), 1);
            assert_eq!(fs::read(root.join("local/sub/deep.bin")).unwrap().len(), 3000);
            // Temp download for open/preview.
            let tmp = download_temp(&saved.id, "/sub/deep.bin", "secret").unwrap();
            assert_eq!(fs::read(&tmp).unwrap().len(), 3000);
            let _ = fs::remove_dir_all(PathBuf::from(&tmp).parent().unwrap());
            // Uploads refuse plain profiles at the guard (upstream rule).
            assert!(upload_into(&saved.id, &[root.join("local/nest")], "/up", "secret")
                .unwrap_err()
                .contains("protected server"));
            // Wire flow through the inner fns on a plain test connection.
            let mut ftp = connect_stream(saved, "secret").unwrap();
            mkdir_inner(&mut ftp, "/up").unwrap();
            mkdir_inner(&mut ftp, "/up/nest").unwrap();
            upload_tree(&mut ftp, &root.join("local/nest"), "/up/nest", false).unwrap();
            assert_eq!(fs::read_to_string(root.join("srv/up/nest/up.txt")).unwrap(), "UP");
            let _ = ftp.quit();
        });
        drop(toy);
        let _ = fs::remove_dir_all(&root);
    }
}
