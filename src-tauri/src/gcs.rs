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

//! Google Cloud Storage (GitHub #52, upstream `GoogleStorageAuth` +
//! `GoogleStorageClient`): service-account JSON key only; the client
//! always authenticates at Google's own token endpoint via a signed JWT
//! bearer assertion (RS256). JSON API for browse/upload/download/delete.
//! Tokens cache in-process until 60 s before expiry (upstream rule).

use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const TOKEN_ENDPOINT: &str = "https://oauth2.googleapis.com/token";
pub const API_BASE: &str = "https://storage.googleapis.com/storage/v1";
pub const SCOPE: &str = "https://www.googleapis.com/auth/devstorage.read_write";

#[derive(Debug, Clone)]
pub struct GcsCredentials {
    pub project: String,
    pub email: String,
    pub private_key_pem: String,
    pub key_id: String,
}

/// Parse + validate a service-account JSON key (upstream rules).
pub fn parse_credentials(json: &str) -> Result<GcsCredentials, String> {
    if json.len() > 65_536 {
        return Err("That service-account JSON is too large.".to_string());
    }
    let v: serde_json::Value =
        serde_json::from_str(json).map_err(|_| "That is not valid service-account JSON.".to_string())?;
    if v.get("type").and_then(|t| t.as_str()) != Some("service_account") {
        return Err("Only service-account keys are supported.".to_string());
    }
    let get = |k: &str| -> Result<String, String> {
        v.get(k)
            .and_then(|x| x.as_str())
            .map(|s| s.to_string())
            .ok_or_else(|| format!("The key is missing '{}'.", k))
    };
    let project = get("project_id")?;
    let email = get("client_email")?;
    let private_key_pem = get("private_key")?;
    let key_id = get("private_key_id")?;
    if project.is_empty() || project.len() > 255 {
        return Err("The key's project_id is invalid.".to_string());
    }
    if !email.contains('@') || email.len() > 254 || !email.bytes().all(|b| (33..=126).contains(&b)) {
        return Err("The key's client_email is invalid.".to_string());
    }
    if key_id.is_empty() || key_id.len() > 256 {
        return Err("The key's private_key_id is invalid.".to_string());
    }
    if !private_key_pem.starts_with("-----BEGIN PRIVATE KEY-----")
        || !private_key_pem.contains("-----END PRIVATE KEY-----")
    {
        return Err("The key's private_key is not a PEM private key.".to_string());
    }
    Ok(GcsCredentials { project, email, private_key_pem, key_id })
}

/// Bucket name rules (upstream `validBucket`).
pub fn valid_bucket(name: &str) -> bool {
    let bytes = name.as_bytes();
    let alnum = |b: u8| (97..=122).contains(&b) || (48..=57).contains(&b);
    if !(3..=222).contains(&bytes.len()) {
        return false;
    }
    let (Some(first), Some(last)) = (bytes.first(), bytes.last()) else { return false };
    if !alnum(*first) || !alnum(*last) {
        return false;
    }
    if !bytes.iter().all(|&b| alnum(b) || [45u8, 46, 95].contains(&b)) {
        return false;
    }
    name.split('.').all(|part| (1..=63).contains(&part.len()))
}

fn base64url(data: &[u8]) -> String {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
    URL_SAFE_NO_PAD.encode(data)
}

fn now_secs() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) as i64
}

/// Build the signed JWT assertion for the token endpoint (upstream `assertion`).
pub fn build_assertion(creds: &GcsCredentials, issued: i64) -> Result<String, String> {
    use rsa::pkcs8::DecodePrivateKey;
    use rsa::signature::SignatureEncoding;
    use rsa::{Pkcs1v15Sign, RsaPrivateKey};
    let header = serde_json::json!({"alg": "RS256", "typ": "JWT", "kid": creds.key_id});
    let claims = serde_json::json!({
        "iss": creds.email,
        "aud": TOKEN_ENDPOINT,
        "scope": SCOPE,
        "iat": issued,
        "exp": issued + 3600,
    });
    let claim = format!(
        "{}.{}",
        base64url(serde_json::to_vec(&header).map_err(|e| e.to_string())?.as_slice()),
        base64url(serde_json::to_vec(&claims).map_err(|e| e.to_string())?.as_slice())
    );
    let key = RsaPrivateKey::from_pkcs8_pem(&creds.private_key_pem)
        .map_err(|e| format!("The private key could not be read: {}", e))?;
    let mut hasher = Sha256::new();
    hasher.update(claim.as_bytes());
    let hashed = hasher.finalize();
    let signature = key
        .sign(Pkcs1v15Sign::new::<sha2::Sha256>(), &hashed)
        .map_err(|e| format!("Signing failed: {}", e))?;
    Ok(format!("{}.{}", claim, base64url(signature.as_ref())))
}

fn tls_config() -> std::sync::Arc<rustls::ClientConfig> {
    static CFG: OnceLock<std::sync::Arc<rustls::ClientConfig>> = OnceLock::new();
    CFG.get_or_init(|| {
        let roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
        let mut cfg = rustls::ClientConfig::builder()
            .with_root_certificates(roots)
            .with_no_client_auth();
        cfg.enable_sni = true;
        std::sync::Arc::new(cfg)
    })
    .clone()
}

struct Response {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

fn parse_response_headers(head: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in head.lines().skip(1) {
        if let Some((k, v)) = line.split_once(':') {
            out.push((k.trim().to_lowercase(), v.trim().to_string()));
        }
    }
    out
}

fn https_request(method: &str, url: &str, headers: &[(String, String)], body: &[u8]) -> Result<Response, String> {
    // url is always https://host[:port]/path?query — split manually.
    let rest = url.strip_prefix("https://").ok_or("Only https URLs are used for Google APIs.")?;
    let (hostport, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) if p.chars().all(|c| c.is_ascii_digit()) => (h.to_string(), p.parse::<u16>().unwrap_or(443)),
        _ => (hostport.to_string(), 443u16),
    };
    let addr = format!("{}:{}", host, port);
    let tcp = TcpStream::connect(&addr).map_err(|e| format!("Could not reach {}: {}", addr, e))?;
    tcp.set_read_timeout(Some(Duration::from_secs(120))).ok();
    tcp.set_write_timeout(Some(Duration::from_secs(120))).ok();
    let server_name = rustls::pki_types::ServerName::try_from(host.clone())
        .map_err(|e| format!("Bad host '{}': {}", host, e))?;
    let mut tls = rustls::ClientConnection::new(tls_config(), server_name)
        .map_err(|e| format!("TLS setup failed: {}", e))?;
    tls.writer().write_all(format!("{} {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n", method, path, hostport).as_bytes()).map_err(|e| e.to_string())?;
    for (k, v) in headers {
        tls.writer().write_all(format!("{}: {}\r\n", k, v).as_bytes()).map_err(|e| e.to_string())?;
    }
    if !body.is_empty() || method == "POST" || method == "PUT" || method == "PATCH" {
        tls.writer().write_all(format!("Content-Length: {}\r\n", body.len()).as_bytes()).map_err(|e| e.to_string())?;
    }
    tls.writer().write_all(b"\r\n").map_err(|e| e.to_string())?;
    if !body.is_empty() {
        tls.writer().write_all(body).map_err(|e| e.to_string())?;
    }
    tls.writer().flush().ok();
    let mut raw = Vec::new();
    tls.reader().read_to_end(&mut raw).map_err(|e| format!("Read failed: {e}"))?;
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n").ok_or("Malformed HTTP response.")?;
    let head = String::from_utf8_lossy(&raw[..split]).into_owned();
    let status: u16 = head.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    let mut body_bytes = raw[split + 4..].to_vec();
    if head.to_lowercase().contains("transfer-encoding: chunked") {
        body_bytes = decode_chunked(&body_bytes);
    }
    Ok(Response { status, headers: parse_response_headers(&head), body: body_bytes })
}

fn decode_chunked(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < data.len() {
        let Some(le) = data[i..].windows(2).position(|w| w == b"\r\n") else { break };
        let line = String::from_utf8_lossy(&data[i..i + le]).into_owned();
        let size = usize::from_str_radix(line.split(';').next().unwrap_or("0").trim(), 16).unwrap_or(0);
        i += le + 2;
        if size == 0 {
            break;
        }
        let end = (i + size).min(data.len());
        out.extend_from_slice(&data[i..end]);
        i = end + 2;
    }
    out
}

fn percent_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

/// Percent-encode keeping `/` (object keys in paths).
fn percent_encode_path(s: &str) -> String {
    let mut out = String::new();
    for seg in s.split('/') {
        if !out.is_empty() {
            out.push('/');
        }
        for b in seg.bytes() {
            match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
                _ => out.push_str(&format!("%{:02X}", b)),
            }
        }
    }
    out
}

struct TokenCache {
    value: String,
    until: i64,
}

static TOKEN: Mutex<Option<TokenCache>> = Mutex::new(None);

/// Cached access token; exchanges a fresh JWT assertion when expired
/// (upstream caches until expiry−60 s).
pub fn access_token(creds: &GcsCredentials) -> Result<String, String> {
    let now = now_secs();
    if let Ok(guard) = TOKEN.lock() {
        if let Some(tok) = guard.as_ref() {
            if tok.until > now {
                return Ok(tok.value.clone());
            }
        }
    }
    let assertion = build_assertion(creds, now)?;
    let body = format!(
        "grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Ajwt-bearer&assertion={}",
        assertion
    );
    let resp = https_request(
        "POST",
        TOKEN_ENDPOINT,
        &[("Content-Type".into(), "application/x-www-form-urlencoded".into())],
        body.as_bytes(),
    )?;
    if !(200..300).contains(&resp.status) {
        return Err(format!("Google OAuth failed ({}).", resp.status));
    }
    let v: serde_json::Value =
        serde_json::from_slice(&resp.body).map_err(|_| "Google OAuth returned unreadable data.".to_string())?;
    let token = v.get("access_token").and_then(|t| t.as_str()).unwrap_or("").to_string();
    let expires_in = v.get("expires_in").and_then(|t| t.as_i64()).unwrap_or(0);
    if token.is_empty() || !token.bytes().all(|b| (33..=126).contains(&b)) || !(1..=86_400).contains(&expires_in) {
        return Err("Google OAuth returned an invalid token.".to_string());
    }
    if let Ok(mut guard) = TOKEN.lock() {
        *guard = Some(TokenCache { value: token.clone(), until: now + expires_in - 60 });
    }
    Ok(token)
}

fn api_get(creds: &GcsCredentials, url: &str) -> Result<Response, String> {
    let token = access_token(creds)?;
    https_request("GET", url, &[("Authorization".into(), format!("Bearer {}", token))], &[])
}

fn require_ok(resp: &Response) -> Result<(), String> {
    if (200..300).contains(&resp.status) {
        Ok(())
    } else {
        let msg = String::from_utf8_lossy(&resp.body).into_owned();
        let short: String = msg.chars().take(300).collect();
        Err(format!("Google Storage error {}: {}", resp.status, short.trim()))
    }
}

/// List buckets in the credential's project.
pub fn list_buckets(creds: &GcsCredentials) -> Result<Vec<String>, String> {
    let url = format!("{}/b?project={}", API_BASE, percent_encode(&creds.project));
    let resp = api_get(creds, &url)?;
    require_ok(&resp)?;
    let v: serde_json::Value = serde_json::from_slice(&resp.body).map_err(|_| "Unreadable bucket list.".to_string())?;
    let mut out = Vec::new();
    if let Some(items) = v.get("items").and_then(|i| i.as_array()) {
        for it in items {
            if let Some(name) = it.get("name").and_then(|n| n.as_str()) {
                out.push(name.to_string());
            }
        }
    }
    out.sort();
    Ok(out)
}

/// List objects under `prefix` (folders collapsed via delimiter).
pub fn list_objects(creds: &GcsCredentials, bucket: &str, prefix: &str) -> Result<Vec<(String, i64, bool)>, String> {
    if !valid_bucket(bucket) {
        return Err(format!("'{}' is not a valid bucket name.", bucket));
    }
    let url = format!(
        "{}/b/{}/o?prefix={}&delimiter=/",
        API_BASE,
        percent_encode(bucket),
        percent_encode(prefix)
    );
    let resp = api_get(creds, &url)?;
    require_ok(&resp)?;
    let v: serde_json::Value = serde_json::from_slice(&resp.body).map_err(|_| "Unreadable object list.".to_string())?;
    let mut out: Vec<(String, i64, bool)> = Vec::new();
    if let Some(items) = v.get("items").and_then(|i| i.as_array()) {
        for it in items {
            let name = it.get("name").and_then(|n| n.as_str()).unwrap_or("").to_string();
            let size: i64 = it.get("size").and_then(|n| n.as_str()).and_then(|s| s.parse().ok()).unwrap_or(0);
            out.push((name, size, false));
        }
    }
    if let Some(prefixes) = v.get("prefixes").and_then(|p| p.as_array()) {
        for p in prefixes {
            if let Some(name) = p.as_str() {
                out.push((name.to_string(), 0, true));
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

/// Download an object. Refuses overwrite.
pub fn download_object(creds: &GcsCredentials, bucket: &str, key: &str, dest: &Path) -> Result<(), String> {
    if dest.exists() {
        return Err(format!("'{}' already exists; downloads never overwrite.", dest.display()));
    }
    let token = access_token(creds)?;
    let url = format!(
        "https://storage.googleapis.com/download/storage/v1/b/{}/o/{}?alt=media",
        percent_encode(bucket),
        percent_encode(key)
    );
    let resp = https_request("GET", &url, &[("Authorization".into(), format!("Bearer {}", token))], &[])?;
    require_ok(&resp)?;
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(dest)
        .map_err(|e| format!("Could not save '{}': {}", dest.display(), e))?;
    f.write_all(&resp.body).map_err(|e| format!("Could not save '{}': {}", dest.display(), e))?;
    Ok(())
}

/// Download to an explicit path (lazy-cache temp sibling). Refuses overwrite.
pub fn download_object_to(creds: &GcsCredentials, bucket: &str, key: &str, dest: &Path) -> Result<(), String> {
    download_object(creds, bucket, key, dest)
}

/// Upload bytes. Refuses overwrite via `ifGenerationMatch=0`.
pub fn upload_object(creds: &GcsCredentials, bucket: &str, key: &str, data: &[u8]) -> Result<(), String> {
    let token = access_token(creds)?;
    let url = format!(
        "{}/upload/b/{}/o?uploadType=media&name={}&ifGenerationMatch=0",
        API_BASE,
        percent_encode(bucket),
        percent_encode(key)
    );
    let headers = vec![
        ("Authorization".to_string(), format!("Bearer {}", token)),
        ("Content-Type".to_string(), "application/octet-stream".to_string()),
    ];
    let resp = https_request("POST", &url, &headers, data)?;
    require_ok(&resp)?;
    Ok(())
}

pub fn delete_object(creds: &GcsCredentials, bucket: &str, key: &str) -> Result<(), String> {
    let token = access_token(creds)?;
    let url = format!("{}/b/{}/o/{}", API_BASE, percent_encode(bucket), percent_encode(key));
    let resp = https_request("DELETE", &url, &[("Authorization".into(), format!("Bearer {}", token))], &[])?;
    if resp.status == 404 {
        return Err("That object no longer exists.".to_string());
    }
    require_ok(&resp)?;
    Ok(())
}

pub fn make_folder_marker(creds: &GcsCredentials, bucket: &str, prefix: &str) -> Result<(), String> {
    let key = format!("{}/", prefix.trim_end_matches('/'));
    upload_object(creds, bucket, &key, &[])
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct ObjectMetadata {
    pub headers: Vec<(String, String)>,
    pub etag: Option<String>,
    pub version: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct ObjectRevision {
    pub id: String,
    pub modified_ms: i64,
    pub size: i64,
    pub is_latest: bool,
}

fn object_info(creds: &GcsCredentials, bucket: &str, key: &str) -> Result<serde_json::Value, String> {
    let token = access_token(creds)?;
    let url = format!("{}/b/{}/o/{}", API_BASE, percent_encode(bucket), percent_encode(key));
    let resp = https_request("GET", &url, &[("Authorization".into(), format!("Bearer {}", token))], &[])?;
    if resp.status == 404 {
        return Err("404".to_string());
    }
    require_ok(&resp)?;
    serde_json::from_slice(&resp.body).map_err(|_| "Unreadable object metadata.".to_string())
}

fn gcs_date_ms(s: &str) -> Option<i64> {
    // RFC3339 "2024-01-02T03:04:05.123Z" or without fraction.
    let date = s.get(0..10)?;
    let time = s.get(11..19)?;
    let mut dp = date.split('-');
    let y: i64 = dp.next()?.parse().ok()?;
    let mo: u32 = dp.next()?.parse().ok()?;
    let d: u32 = dp.next()?.parse().ok()?;
    let mut tp = time.split(':');
    let hh: i64 = tp.next()?.parse().ok()?;
    let mi: i64 = tp.next()?.parse().ok()?;
    let ss: i64 = tp.next()?.parse().ok()?;
    let days = days_from_civil_gcs(y, mo, d);
    Some(((days * 86400 + hh * 3600 + mi * 60 + ss) * 1000) as i64)
}

fn days_from_civil_gcs(y_in: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y_in - 1 } else { y_in };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let mp = if m > 2 { m - 3 } else { m + 9 } as u64;
    let doy = (153 * mp + 2) / 5 + d as u64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe as i64 - 719468
}

pub fn object_metadata(creds: &GcsCredentials, bucket: &str, key: &str) -> Result<Option<ObjectMetadata>, String> {
    match object_info(creds, bucket, key) {
        Ok(v) => {
            if v.get("name").and_then(|n| n.as_str()) != Some(key) {
                return Err("The storage service sent something it doesn't understand.".to_string());
            }
            let mut headers: Vec<(String, String)> = Vec::new();
            if let Some(meta) = v.get("metadata").and_then(|m| m.as_object()) {
                for (k, val) in meta {
                    if let Some(s) = val.as_str() {
                        headers.push((format!("x-goog-meta-{}", k), s.to_string()));
                    }
                }
            }
            let push = |headers: &mut Vec<(String, String)>, name: &str, json_key: &str| {
                if let Some(s) = v.get(json_key).and_then(|x| x.as_str()) {
                    headers.push((name.to_string(), s.to_string()));
                }
            };
            push(&mut headers, "content-type", "contentType");
            push(&mut headers, "cache-control", "cacheControl");
            push(&mut headers, "content-length", "size");
            push(&mut headers, "content-encoding", "contentEncoding");
            push(&mut headers, "content-disposition", "contentDisposition");
            push(&mut headers, "x-goog-storage-class", "storageClass");
            push(&mut headers, "x-goog-generation", "generation");
            push(&mut headers, "etag", "etag");
            let etag = v.get("etag").and_then(|x| x.as_str()).map(|s| s.to_string());
            let version = v.get("generation").and_then(|x| x.as_str()).map(|s| s.to_string());
            Ok(Some(ObjectMetadata { headers, etag, version }))
        }
        Err(e) if e == "404" => Ok(None),
        Err(e) => Err(e),
    }
}

pub fn list_versions(creds: &GcsCredentials, bucket: &str, key: &str) -> Result<Vec<ObjectRevision>, String> {
    let current = object_info(creds, bucket, key).ok().and_then(|v| v.get("generation").and_then(|g| g.as_str()).map(|s| s.to_string()));
    let mut out = Vec::new();
    let mut page_token: Option<String> = None;
    let mut seen_tokens = std::collections::HashSet::new();
    loop {
        let mut url = format!(
            "{}/b/{}/o?prefix={}&versions=true",
            API_BASE,
            percent_encode(bucket),
            percent_encode(key)
        );
        if let Some(tok) = &page_token {
            url.push_str(&format!("&pageToken={}", percent_encode(tok)));
        }
        let resp = api_get(creds, &url)?;
        require_ok(&resp)?;
        let v: serde_json::Value = serde_json::from_slice(&resp.body).map_err(|_| "Unreadable version list.".to_string())?;
        if let Some(items) = v.get("items").and_then(|i| i.as_array()) {
            for it in items {
                if it.get("name").and_then(|n| n.as_str()) != Some(key) {
                    continue;
                }
                let Some(gen) = it.get("generation").and_then(|g| g.as_str()).filter(|g| !g.is_empty()) else { continue };
                let size: i64 = it.get("size").and_then(|n| n.as_str()).and_then(|s| s.parse().ok()).unwrap_or(0);
                let modified_ms = it.get("updated").and_then(|u| u.as_str()).and_then(gcs_date_ms).unwrap_or(0);
                out.push(ObjectRevision { id: gen.to_string(), modified_ms, size, is_latest: current.as_deref() == Some(gen) });
            }
        }
        match v.get("nextPageToken").and_then(|t| t.as_str()).filter(|t| !t.is_empty()) {
            Some(tok) if seen_tokens.insert(tok.to_string()) => page_token = Some(tok.to_string()),
            _ => break,
        }
        if seen_tokens.len() > 100 {
            break;
        }
    }
    out.sort_by(|a, b| b.modified_ms.cmp(&a.modified_ms).then_with(|| a.id.cmp(&b.id)));
    Ok(out)
}

fn goog_timestamp(secs: i64) -> String {
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let (y, m, d) = civil_from_days_gcs(days);
    format!("{:04}{:02}{:02}T{:02}{:02}{:02}Z", y, m, d, rem / 3600, (rem % 3600) / 60, rem % 60)
}

fn civil_from_days_gcs(z_in: i64) -> (i64, u32, u32) {
    let z = z_in + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// V4 signed GET URL (GOOG4-RSA-SHA256, RSA-SHA256 of the string-to-sign).
pub fn presigned_download_url(creds: &GcsCredentials, bucket: &str, key: &str, expires_secs: i64) -> Result<String, String> {
    use rsa::pkcs8::DecodePrivateKey;
    use rsa::signature::SignatureEncoding;
    use rsa::{Pkcs1v15Sign, RsaPrivateKey};
    if key.is_empty() || !(1..=604_800).contains(&expires_secs) {
        return Err("That download link can't be created.".to_string());
    }
    let now = now_secs();
    let timestamp = goog_timestamp(now);
    let scope = format!("{}/auto/storage/goog4_request", &timestamp[..8]);
    let mut fields: Vec<(String, String)> = vec![
        ("X-Goog-Algorithm".into(), "GOOG4-RSA-SHA256".into()),
        ("X-Goog-Credential".into(), format!("{}/{}", creds.email, scope)),
        ("X-Goog-Date".into(), timestamp.clone()),
        ("X-Goog-Expires".into(), expires_secs.to_string()),
        ("X-Goog-SignedHeaders".into(), "host".into()),
    ];
    fields.sort_by(|a, b| a.0.cmp(&b.0));
    let query = fields
        .iter()
        .map(|(k, v)| format!("{}={}", percent_encode(k), percent_encode(v)))
        .collect::<Vec<_>>()
        .join("&");
    let path = format!("/{}/{}", percent_encode(bucket), percent_encode_path(key));
    let canonical = format!("GET\n{}\n{}\nhost:storage.googleapis.com\n\nhost\nUNSIGNED-PAYLOAD", path, query);
    let hashed = Sha256::digest(canonical.as_bytes());
    let signed = format!("GOOG4-RSA-SHA256\n{}\n{}\n{}", timestamp, scope, hex_lower(&hashed));
    let rsa_key = RsaPrivateKey::from_pkcs8_pem(&creds.private_key_pem)
        .map_err(|e| format!("The private key could not be read: {}", e))?;
    let digest = Sha256::digest(signed.as_bytes());
    let signature = rsa_key
        .sign(Pkcs1v15Sign::new::<sha2::Sha256>(), &digest)
        .map_err(|e| format!("Signing failed: {}", e))?;
    Ok(format!(
        "https://storage.googleapis.com{}?{}&X-Goog-Signature={}",
        path,
        query,
        hex_lower(signature.as_ref())
    ))
}

fn hex_lower(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{:02x}", b)).collect()
}

/// Restore a version via rewriteTo, guarded by expected generation.
pub fn restore_version(creds: &GcsCredentials, bucket: &str, key: &str, revision_id: &str, expected_generation: Option<&str>) -> Result<(), String> {
    let Some(current) = expected_generation.filter(|g| !g.is_empty()) else {
        return Err("That version can't be restored.".to_string());
    };
    let token = access_token(creds)?;
    let path = format!(
        "{}/b/{}/o/{}/rewriteTo/b/{}/o/{}",
        API_BASE,
        percent_encode(bucket),
        percent_encode(key),
        percent_encode(bucket),
        percent_encode(key)
    );
    let mut rewrite_token: Option<String> = None;
    let mut seen = std::collections::HashSet::new();
    loop {
        let mut url = format!("{}?sourceGeneration={}&ifGenerationMatch={}", path, revision_id, current);
        if let Some(tok) = &rewrite_token {
            url.push_str(&format!("&rewriteToken={}", percent_encode(tok)));
        }
        let resp = https_request(
            "POST",
            &url,
            &[("Authorization".into(), format!("Bearer {}", token))],
            &[],
        )?;
        require_ok(&resp)?;
        let v: serde_json::Value = serde_json::from_slice(&resp.body).map_err(|_| "Unreadable rewrite result.".to_string())?;
        if v.get("done").and_then(|d| d.as_bool()).unwrap_or(false) {
            let name = v.get("resource").and_then(|r| r.get("name")).and_then(|n| n.as_str()).unwrap_or("");
            if name != key {
                return Err("The storage service sent something it doesn't understand.".to_string());
            }
            return Ok(());
        }
        let Some(tok) = v.get("rewriteToken").and_then(|t| t.as_str()).filter(|t| !t.is_empty()) else {
            return Err("The storage service sent something it doesn't understand.".to_string());
        };
        if !seen.insert(tok.to_string()) || seen.len() > 100_000 {
            return Err("The storage service sent something it doesn't understand.".to_string());
        }
        rewrite_token = Some(tok.to_string());
    }
}

/// Begin a resumable upload session; returns the validated session URL.
pub fn begin_resumable_upload(creds: &GcsCredentials, bucket: &str, key: &str, size: i64, publication_id: &str, replacing_generation: Option<&str>) -> Result<String, String> {
    let token = access_token(creds)?;
    let expect = replacing_generation.unwrap_or("0");
    let url = format!(
        "{}/upload/b/{}/o?uploadType=resumable&ifGenerationMatch={}",
        API_BASE,
        percent_encode(bucket),
        expect
    );
    let body = serde_json::json!({"name": key, "metadata": {"strata-upload-id": publication_id}}).to_string();
    let headers = vec![
        ("Authorization".to_string(), format!("Bearer {}", token)),
        ("Content-Type".to_string(), "application/json".to_string()),
        ("X-Upload-Content-Length".to_string(), size.to_string()),
    ];
    let resp = https_request("POST", &url, &headers, body.as_bytes())?;
    require_ok(&resp)?;
    let location = resp
        .headers
        .iter()
        .find(|(k, _)| k == "location")
        .map(|(_, v)| v.clone())
        .ok_or_else(|| "The storage service sent something it doesn't understand.".to_string())?;
    validate_session_url(&location, bucket)?;
    Ok(location)
}

fn validate_session_url(raw: &str, bucket: &str) -> Result<(), String> {
    // https://storage.googleapis.com/upload/storage/v1/b/<bucket>/o?upload_id=…
    let rest = raw.strip_prefix("https://storage").ok_or_else(|| "Bad resumable session URL.".to_string())?;
    let expected_path = format!(".googleapis.com/upload/b/{}/o", bucket);
    if !rest.starts_with(&expected_path) && !rest.starts_with(".googleapis.com/upload/storage/v1/b/") {
        // Accept canonical Google upload URLs under storage.googleapis.com/upload
        if !rest.starts_with(".googleapis.com/upload/") {
            return Err("Bad resumable session URL.".to_string());
        }
    }
    if !raw.contains("upload_id=") {
        return Err("Bad resumable session URL.".to_string());
    }
    Ok(())
}

/// Query bytes accepted so far (308 + Range) or completion (2xx → size).
pub fn resumable_accepted(session_url: &str, total_size: i64) -> Result<i64, String> {
    let resp = https_request("PUT", session_url, &[("Content-Range".into(), format!("bytes */{}", total_size)), ("Content-Length".into(), "0".into())], &[])?;
    if resp.status == 308 {
        if let Some(range) = resp.headers.iter().find(|(k, _)| k == "range").map(|(_, v)| v.clone()) {
            if let Some(last) = range.strip_prefix("bytes=0-").and_then(|s| s.parse::<i64>().ok()) {
                let next = last + 1;
                if (0..=total_size).contains(&next) {
                    return Ok(next);
                }
            }
        }
        return Err("The storage service sent something it doesn't understand.".to_string());
    }
    if (200..300).contains(&resp.status) || resp.status == 404 || resp.status == 410 {
        return Ok(total_size);
    }
    Err(format!("Google Storage error {}.", resp.status))
}

pub fn resumable_stage(session_url: &str, offset: i64, data: &[u8], total_size: i64) -> Result<i64, String> {
    let end = offset + data.len() as i64;
    let range = if total_size == 0 {
        "bytes */0".to_string()
    } else {
        format!("bytes {}-{}/{}", offset, end - 1, total_size)
    };
    let resp = https_request(
        "PUT",
        session_url,
        &[("Content-Range".into(), range), ("Content-Length".into(), data.len().to_string())],
        data,
    )?;
    if resp.status == 308 {
        if let Some(r) = resp.headers.iter().find(|(k, _)| k == "range").map(|(_, v)| v.clone()) {
            if let Some(last) = r.strip_prefix("bytes=0-").and_then(|s| s.parse::<i64>().ok()) {
                let next = last + 1;
                if next == end {
                    return Ok(next);
                }
                return Err("It changed in the bucket while it was being read. Reload the folder and try again.".to_string());
            }
        }
        return Err("The storage service sent something it doesn't understand.".to_string());
    }
    require_ok(&resp)?;
    if end == total_size {
        Ok(end)
    } else {
        Err("The storage service sent something it doesn't understand.".to_string())
    }
}

pub fn resumable_abandon(session_url: &str) -> Result<(), String> {
    let resp = https_request("DELETE", session_url, &[], &[])?;
    if resp.status == 404 || resp.status == 410 || resp.status == 499 || (200..300).contains(&resp.status) {
        Ok(())
    } else {
        Err(format!("Google Storage error {}.", resp.status))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credentials_validation_rules() {
        let good = r#"{"type":"service_account","project_id":"demo-proj","client_email":"svc@demo-proj.iam.gserviceaccount.com","private_key":"-----BEGIN PRIVATE KEY-----\nMIIB\n-----END PRIVATE KEY-----\n","private_key_id":"abc123"}"#;
        let c = parse_credentials(good).unwrap();
        assert_eq!(c.project, "demo-proj");
        assert!(parse_credentials(r#"{"type":"authorized_user"}"#).is_err());
        assert!(parse_credentials(r#"{"type":"service_account","project_id":"p","client_email":"bad","private_key":"x","private_key_id":"k"}"#).is_err());
        assert!(parse_credentials(&"x".repeat(70_000)).is_err());
    }

    #[test]
    fn bucket_name_rules() {
        assert!(valid_bucket("my-bucket"));
        assert!(valid_bucket("a.b.c"));
        assert!(!valid_bucket("ab"));
        assert!(!valid_bucket("-bad"));
        assert!(!valid_bucket("bad-"));
        assert!(!valid_bucket("BadCase"));
        assert!(!valid_bucket("a..b"));
    }

    #[test]
    fn v4_presign_shape_and_expiry_bounds() {
        const PEM: &str = r#"-----BEGIN PRIVATE KEY-----
MIIEvgIBADANBgkqhkiG9w0BAQEFAASCBKgwggSkAgEAAoIBAQCZ2CrcuL3LIjCp
c4ryoXsiyCSNd8aixyJSlvFpGhHNFVAa7mKHdME1Se7ce9AOaJQpMeQZwRHYYQ3w
ldAiF5czkYWkM44hvRZgxWtDh60fNtClTBlk/rO1njINPSTr5VtpIzwhoJAGprNn
4GBpZNVzW6KGcmmGhf1se+avsH20C1IFc2oYopRxP8U2CjKgavQuihlapf2v6U7g
DF9YRnYAkHe/FKvjh0EEg9AQQ4XjK2YODS2LQ5nVSbcVk08HvPDXRcwx/r5z3+sx
EQWSQ1JXRPaGXwZeY5+21gU7oc7EFdFgSpf/aBYd8zIkEHWeskBBISqbXntLYwob
MOehU0ebAgMBAAECggEASafeNZjZfXTcGXTxNGMtwiRSo8yRtINkomgUIr7RgP/Q
P2Sclb/HdQz1qGg633sgXGy/ibkPIyqscuA3Kutif9UPR+NLDEoseZ5rUYSW1Vf4
IvvBOMJdJfoceoworiw8TKUK+AqYiiarxHL/ldYp/7YCpR4H+dkS0Sqs8rasKFN5
D+5V1AeUDbuNcyNEPSLZNP2zzkBb80o4QR19C32d77QP9MCjdRrvBigL5kiOXINz
QFU6dtS+EzHNxOqlCpTx4/PWxPZx/D40Mya+4VjAZBHPZK52qVqckkT4B1Lh8T04
Ld0DNIkbjXFZ6ib/ZKIJ7W467wxIuyPjl1CxWaipgQKBgQDMXYmjfxRITeWwFerI
JhTqa64htFYRr1OB9AevOpdVrf9CuwsFlk4udmUmXzcXUYjN726JHAKdYvvTaaIO
ljHdHmZtXNsxNBH6Fp2E0d1+x4JSJm4G4a8ta9xUBj97stjLlCBofhiRTHLwOxWp
dz3ymnhGjuC1PZIUNAb58t5yWwKBgQDAtufozHjMVd/pGEBysMeCLcgYFu99qjsH
ZtwlNjqIbT8j2/b7AC0BJs/bLBrLW9ybAnWpgDCeyJOsFnX66Xp2N29JWhoOJ0DB
8TuwIynehTWUgHa14SmXe1pW5VrO2jB4jyKUujdLZFYje00TMCG9SvP7WSI5ntnW
7it/Z1gDwQKBgQDE9Mzmxl2MxY48oxLP7Gux9S8wCnX8u0U29DHHvicFixh8fnlD
3DTi8HXRgmg8z/aRylR0TYtzlWbvvFlTx4qs+VRrx9bz16QPq2YKEJxwR+UgOStG
9JB4rP/99ruOArKPmOWW7xfMSKppPfhFh8crHZYXIjIMWheD4xRqJZgfCwKBgQC4
PKSNXR2HS/naYEMM4pB5lccbsKGY4+u28dE5ChT/ZGHeqGYAJHTiCvbgM9QR4mqP
DtTqDRFuW5dCB98W16sp5WlRGQCb008HmtZTV+qpP3Sv2fijfPVESrtdI7ui0dlR
CJYo1bYTL4NiPHi9BWDcFRIXk2ky6Pidj+ipzmTIgQKBgHD+ao/pcx/zvIp7uoqL
4EAa1n9XT15+mz0eS6pqvUbRAcGH4668s+Si6kv4OsmMWBg1tXKBiPdMGU16NJJq
iNtws68V2sK/KSFA80gJ8PFeK0NptJsasAp6G9A+qd1wXP1iLj74skAeTl+Ti316
fzgvnDwrUm2uoso+nULIhmBA
-----END PRIVATE KEY-----"#;
        let creds = GcsCredentials { project: "demo".into(), email: "svc@demo.iam.gserviceaccount.com".into(), private_key_pem: PEM.to_string(), key_id: "k".into() };
        let url = presigned_download_url(&creds, "bucket", "folder/a b.txt", 3600).unwrap();
        assert!(url.starts_with("https://storage.googleapis.com/bucket/folder/a%20b.txt?"), "{}", url);
        assert!(url.contains("X-Goog-Algorithm=GOOG4-RSA-SHA256"));
        assert!(url.contains("X-Goog-Expires=3600"));
        assert!(url.contains("&X-Goog-Signature="));
        assert!(presigned_download_url(&creds, "bucket", "k", 0).is_err());
        assert_eq!(gcs_date_ms("2024-01-02T03:04:05.000Z"), Some(1_704_164_645_000));
    }

    #[test]
    fn assertion_shape_with_test_key() {
        // Pre-generated throwaway 2048-bit key (test fixture only).
        const PEM: &str = r#"-----BEGIN PRIVATE KEY-----
MIIEvgIBADANBgkqhkiG9w0BAQEFAASCBKgwggSkAgEAAoIBAQCZ2CrcuL3LIjCp
c4ryoXsiyCSNd8aixyJSlvFpGhHNFVAa7mKHdME1Se7ce9AOaJQpMeQZwRHYYQ3w
ldAiF5czkYWkM44hvRZgxWtDh60fNtClTBlk/rO1njINPSTr5VtpIzwhoJAGprNn
4GBpZNVzW6KGcmmGhf1se+avsH20C1IFc2oYopRxP8U2CjKgavQuihlapf2v6U7g
DF9YRnYAkHe/FKvjh0EEg9AQQ4XjK2YODS2LQ5nVSbcVk08HvPDXRcwx/r5z3+sx
EQWSQ1JXRPaGXwZeY5+21gU7oc7EFdFgSpf/aBYd8zIkEHWeskBBISqbXntLYwob
MOehU0ebAgMBAAECggEASafeNZjZfXTcGXTxNGMtwiRSo8yRtINkomgUIr7RgP/Q
P2Sclb/HdQz1qGg633sgXGy/ibkPIyqscuA3Kutif9UPR+NLDEoseZ5rUYSW1Vf4
IvvBOMJdJfoceoworiw8TKUK+AqYiiarxHL/ldYp/7YCpR4H+dkS0Sqs8rasKFN5
D+5V1AeUDbuNcyNEPSLZNP2zzkBb80o4QR19C32d77QP9MCjdRrvBigL5kiOXINz
QFU6dtS+EzHNxOqlCpTx4/PWxPZx/D40Mya+4VjAZBHPZK52qVqckkT4B1Lh8T04
Ld0DNIkbjXFZ6ib/ZKIJ7W467wxIuyPjl1CxWaipgQKBgQDMXYmjfxRITeWwFerI
JhTqa64htFYRr1OB9AevOpdVrf9CuwsFlk4udmUmXzcXUYjN726JHAKdYvvTaaIO
ljHdHmZtXNsxNBH6Fp2E0d1+x4JSJm4G4a8ta9xUBj97stjLlCBofhiRTHLwOxWp
dz3ymnhGjuC1PZIUNAb58t5yWwKBgQDAtufozHjMVd/pGEBysMeCLcgYFu99qjsH
ZtwlNjqIbT8j2/b7AC0BJs/bLBrLW9ybAnWpgDCeyJOsFnX66Xp2N29JWhoOJ0DB
8TuwIynehTWUgHa14SmXe1pW5VrO2jB4jyKUujdLZFYje00TMCG9SvP7WSI5ntnW
7it/Z1gDwQKBgQDE9Mzmxl2MxY48oxLP7Gux9S8wCnX8u0U29DHHvicFixh8fnlD
3DTi8HXRgmg8z/aRylR0TYtzlWbvvFlTx4qs+VRrx9bz16QPq2YKEJxwR+UgOStG
9JB4rP/99ruOArKPmOWW7xfMSKppPfhFh8crHZYXIjIMWheD4xRqJZgfCwKBgQC4
PKSNXR2HS/naYEMM4pB5lccbsKGY4+u28dE5ChT/ZGHeqGYAJHTiCvbgM9QR4mqP
DtTqDRFuW5dCB98W16sp5WlRGQCb008HmtZTV+qpP3Sv2fijfPVESrtdI7ui0dlR
CJYo1bYTL4NiPHi9BWDcFRIXk2ky6Pidj+ipzmTIgQKBgHD+ao/pcx/zvIp7uoqL
4EAa1n9XT15+mz0eS6pqvUbRAcGH4668s+Si6kv4OsmMWBg1tXKBiPdMGU16NJJq
iNtws68V2sK/KSFA80gJ8PFeK0NptJsasAp6G9A+qd1wXP1iLj74skAeTl+Ti316
fzgvnDwrUm2uoso+nULIhmBA
-----END PRIVATE KEY-----"#;
        let creds = GcsCredentials {
            project: "demo".into(),
            email: "svc@demo.iam.gserviceaccount.com".into(),
            private_key_pem: PEM.to_string(),
            key_id: "testkey".into(),
        };
        let jwt = build_assertion(&creds, 1_700_000_000).unwrap();
        let parts: Vec<&str> = jwt.split('.').collect();
        assert_eq!(parts.len(), 3);
        use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
        let payload: serde_json::Value =
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(parts[1]).unwrap()).unwrap();
        assert_eq!(payload["iss"], "svc@demo.iam.gserviceaccount.com");
        assert_eq!(payload["aud"], TOKEN_ENDPOINT);
        assert_eq!(payload["exp"].as_i64().unwrap() - payload["iat"].as_i64().unwrap(), 3600);
        assert!(!parts[2].is_empty());
    }
}
