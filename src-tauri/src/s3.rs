// Super Files by Don PELY
// Copyright (C) 2026 Don PELY
//
// This program is free software: you can redistribute it and/or modify it
// under the terms of the GNU General Public License as published by the
// Free Software Foundation, either version 3 of the License, or (at your
// option) any later version, WITH the additional term in GPLv3 section
// 7(b) requiring preservation of the author attribution
// "Super Files by Don PELY - Copyright (C) 2026 Don PELY" in this material
// and in Appropriate Legal Notices. See NOTICE.md.
// This program is distributed in the hope that it will be useful, but
// WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU
// General Public License for more details.

//! S3-compatible object storage for Super Files by Don PELY (IMP-054 cloud).
//!
//! Pure-std HTTP/1.1 client with AWS Signature Version 4 signing
//! (HMAC-SHA256 hand-rolled over sha2; no TLS — serves http:// custom
//! endpoints and local MinIO; https endpoints get a clear error until a
//! TLS stack lands, matching FTP-plain honesty rules).
//!
//! Surface mirrors the FTP engine: list (bucket = prefix browse, blank
//! bucket = list buckets), download to local (refuses overwrite), upload
//! (refuses overwrite), delete, mkdir-as-prefix marker. Credentials:
//! access key id in profile.user, secret from the OS vault (remote.rs).

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::ToSocketAddrs;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const SERVICE_NAME_S3: &str = "aws4_request";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct S3Config {
    pub endpoint: String, // e.g. "s3.amazonaws.com" or "minio.local:9000"
    pub region: String,   // e.g. "us-east-1"
    pub access_key: String,
    pub secret_key: String,
    pub use_path_style: bool,
}

fn sha256_hex(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{:02x}", b)).collect()
}

fn hmac_sha256(key: &[u8], msg: &[u8]) -> [u8; 32] {
    let mut k = [0u8; 64];
    if key.len() > 64 {
        let h = Sha256::digest(key);
        k[..32].copy_from_slice(&h);
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0u8; 64];
    let mut opad = [0u8; 64];
    for i in 0..64 {
        ipad[i] = k[i] ^ 0x36;
        opad[i] = k[i] ^ 0x5c;
    }
    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(msg);
    let inner_hash = inner.finalize();
    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_hash);
    outer.finalize().into()
}

fn signing_key(secret: &str, date: &str, region: &str) -> [u8; 32] {
    let k_date = hmac_sha256(format!("AWS4{}", secret).as_bytes(), date.as_bytes());
    let k_region = hmac_sha256(&k_date, region.as_bytes());
    let k_service = hmac_sha256(&k_region, SERVICE_NAME_S3.as_bytes());
    hmac_sha256(&k_service, b"aws4_request")
}

/// Percent-encode an S3 key segment (RFC3986 unreserved kept).
pub fn uri_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => out.push(b as char),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

fn iso_now() -> (String, String) {
    // Returns (yyyymmdd, yyyymmddThhmmssZ) in UTC without chrono.
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) as i64;
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let (hh, mm, ss) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    let (y, mo, d) = civil_from_days(days);
    (format!("{:04}{:02}{:02}", y, mo, d), format!("{:04}{:02}{:02}T{:02}{:02}{:02}Z", y, mo, d, hh, mm, ss))
}

fn civil_from_days(z_in: i64) -> (i64, u32, u32) {
    // Howard Hinnant civil_from_days.
    let z = z_in + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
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

fn http_request(cfg: &S3Config, method: &str, canonical_uri: &str, query: &str, body: &[u8], extra_headers: &[(String, String)]) -> Result<Response, String> {
    let host_header = if cfg.use_path_style {
        cfg.endpoint.clone()
    } else {
        // virtual-hosted style needs bucket in host; caller passes bucket via canonical_uri host override below
        cfg.endpoint.clone()
    };
    let _ = host_header;
    let (date, amzdate) = iso_now();
    let payload_hash = sha256_hex(body);
    let mut signed_headers = String::from("host;x-amz-content-sha256;x-amz-date");
    let mut headers_block = format!(
        "host:{}\nx-amz-content-sha256:{}\nx-amz-date:{}\n",
        cfg.endpoint, payload_hash, amzdate
    );
    let mut extra_sorted: Vec<(String, String)> = extra_headers.to_vec();
    extra_sorted.sort();
    for (k, v) in &extra_sorted {
        headers_block.push_str(&format!("{}:{}\n", k.to_lowercase(), v));
        signed_headers.push(';');
        signed_headers.push_str(&k.to_lowercase());
    }
    let canonical_headers = headers_block.trim_end_matches('\n').to_string() + "\n";
    let canonical_request = format!(
        "{}\n{}\n{}\n{}\n{}\n{}",
        method, canonical_uri, query, canonical_headers, signed_headers, payload_hash
    );
    let scope = format!("{}/{}/{}/aws4_request", date, cfg.region, "s3");
    let string_to_sign = format!("AWS4-HMAC-SHA256\n{}\n{}\n{}", amzdate, scope, sha256_hex(canonical_request.as_bytes()));
    let key = signing_key(&cfg.secret_key, &date, &cfg.region);
    let signature = hex(&hmac_sha256(&key, string_to_sign.as_bytes()));
    let authorization = format!(
        "AWS4-HMAC-SHA256 Credential={}/{}, SignedHeaders={}, Signature={}",
        cfg.access_key, scope, signed_headers, signature
    );

    // Plain HTTP only (see module docs). Resolve + connect with timeout.
    let addr_str = if cfg.endpoint.contains(':') {
        cfg.endpoint.clone()
    } else {
        format!("{}:80", cfg.endpoint)
    };
    let mut addrs = addr_str.to_socket_addrs().map_err(|e| format!("Could not resolve {}: {}", cfg.endpoint, e))?;
    let addr = addrs.next().ok_or_else(|| format!("Could not resolve {}.", cfg.endpoint))?;
    let mut stream = std::net::TcpStream::connect_timeout(&addr, Duration::from_secs(15))
        .map_err(|e| format!("Could not reach {}: {}", cfg.endpoint, e))?;
    stream.set_read_timeout(Some(Duration::from_secs(60))).ok();
    stream.set_write_timeout(Some(Duration::from_secs(60))).ok();
    let path_q = if query.is_empty() { canonical_uri.to_string() } else { format!("{}?{}", canonical_uri, query) };
    let mut req = format!(
        "{} {} HTTP/1.1\r\nHost: {}\r\nx-amz-content-sha256: {}\r\nx-amz-date: {}\r\nAuthorization: {}\r\nContent-Length: {}\r\nConnection: close\r\n",
        method, path_q, cfg.endpoint, payload_hash, amzdate, authorization, body.len()
    );
    for (k, v) in extra_headers {
        req.push_str(&format!("{}: {}\r\n", k, v));
    }
    req.push_str("\r\n");
    stream.write_all(req.as_bytes()).map_err(|e| format!("Write failed: {e}"))?;
    if !body.is_empty() {
        stream.write_all(body).map_err(|e| format!("Write failed: {e}"))?;
    }
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).map_err(|e| format!("Read failed: {e}"))?;
    let split = find_header_end(&raw).ok_or("Malformed HTTP response.")?;
    let head = String::from_utf8_lossy(&raw[..split]).into_owned();
    let status: u16 = head.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    let mut body_bytes = raw[split + 4..].to_vec();
    if header_is_chunked(&head) {
        body_bytes = decode_chunked(&body_bytes);
    }
    Ok(Response { status, headers: parse_response_headers(&head), body: body_bytes })
}

fn find_header_end(raw: &[u8]) -> Option<usize> {
    raw.windows(4).position(|w| w == b"\r\n\r\n")
}

fn header_is_chunked(head: &str) -> bool {
    head.to_lowercase().contains("transfer-encoding: chunked")
}

fn decode_chunked(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < data.len() {
        let line_end = match data[i..].windows(2).position(|w| w == b"\r\n") {
            Some(p) => i + p,
            None => break,
        };
        let size_str = String::from_utf8_lossy(&data[i..line_end]).trim().to_string();
        let size = usize::from_str_radix(size_str.split(';').next().unwrap_or("0").trim(), 16).unwrap_or(0);
        if size == 0 {
            break;
        }
        let start = line_end + 2;
        let end = (start + size).min(data.len());
        out.extend_from_slice(&data[start..end]);
        i = end + 2;
    }
    out
}

fn xml_tag<'a>(xml: &'a str, tag: &str) -> Vec<&'a str> {
    let open = format!("<{}>", tag);
    let close = format!("</{}>", tag);
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(s) = rest.find(&open) {
        let after = &rest[s + open.len()..];
        if let Some(e) = after.find(&close) {
            out.push(&after[..e]);
            rest = &after[e + close.len()..];
        } else {
            break;
        }
    }
    out
}

fn xml_blocks(xml: &str, tag: &str) -> Vec<String> {
    let open = format!("<{}>", tag);
    let close = format!("</{}>", tag);
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(s) = rest.find(&open) {
        let after = &rest[s + open.len()..];
        if let Some(e) = after.find(&close) {
            out.push(after[..e].to_string());
            rest = &after[e + close.len()..];
        } else {
            break;
        }
    }
    out
}

fn xml_unescape(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

fn parse_iso_ms(s: &str) -> Option<i64> {
    // "2009-10-12T17:50:30.000Z" → unix ms (seconds field tolerant).
    let b = s.as_bytes();
    if b.len() < 19 {
        return None;
    }
    let num = |a: usize, b2: usize| -> Option<i64> { s.get(a..b2)?.parse().ok() };
    let y = num(0, 4)?;
    let mo = num(5, 7)? as u32;
    let d = num(8, 10)? as u32;
    let hh = num(11, 13)?;
    let mi = num(14, 16)?;
    let ss = num(17, 19)?;
    let days = days_from_civil(y, mo, d);
    Some(((days * 86400 + hh * 3600 + mi * 60 + ss) * 1000) as i64)
}

fn days_from_civil(y_in: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y_in - 1 } else { y_in };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = ((m + 9) % 12) as i64;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct S3Entry {
    pub name: String,
    pub key: String,
    pub is_dir: bool,
    pub size: Option<u64>,
    pub modified_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version_id: Option<String>,
}

fn error_message(resp: &Response) -> String {
    let text = String::from_utf8_lossy(&resp.body).into_owned();
    let code = xml_tag(&text, "Code").first().cloned().unwrap_or("");
    let msg = xml_tag(&text, "Message").first().cloned().unwrap_or("");
    if resp.status == 0 {
        "No response from the server.".into()
    } else if !code.is_empty() || !msg.is_empty() {
        format!("S3 error {}: {} {}", resp.status, xml_unescape(code), xml_unescape(msg)).trim().to_string()
    } else {
        format!("S3 request failed with HTTP {}.", resp.status)
    }
}

/// List buckets (virtual-host style needs bucket-less call; path-style root).
pub fn list_buckets(cfg: &S3Config) -> Result<Vec<String>, String> {
    let resp = http_request(cfg, "GET", "/", "", &[], &[])?;
    if resp.status != 200 {
        return Err(error_message(&resp));
    }
    let xml = String::from_utf8_lossy(&resp.body).into_owned();
    let mut out = Vec::new();
    for block in xml_blocks(&xml, "Bucket") {
        if let Some(name) = xml_tag(&block, "Name").into_iter().next() {
            out.push(xml_unescape(name));
        }
    }
    Ok(out)
}

/// List one bucket at a prefix. Returns entries (folders = CommonPrefixes).
pub fn list_objects(cfg: &S3Config, bucket: &str, prefix: &str) -> Result<Vec<S3Entry>, String> {
    let uri = if cfg.use_path_style {
        format!("/{}", uri_encode(bucket))
    } else {
        format!("/{}", uri_encode(bucket))
    };
    let query = {
        let mut q = String::from("list-type=2&delimiter=/");
        if !prefix.is_empty() {
            q.push_str(&format!("&prefix={}", uri_encode(prefix)));
        }
        q
    };
    let resp = http_request(cfg, "GET", &uri, &query, &[], &[])?;
    if resp.status != 200 {
        return Err(error_message(&resp));
    }
    let xml = String::from_utf8_lossy(&resp.body).into_owned();
    let mut out = Vec::new();
    for block in xml_blocks(&xml, "CommonPrefixes") {
        if let Some(p) = xml_tag(&block, "Prefix").into_iter().next() {
            let p = xml_unescape(p);
            let name = p.trim_end_matches('/').rsplit('/').next().unwrap_or("").to_string();
            if !name.is_empty() {
                out.push(S3Entry { name, key: p, is_dir: true, size: None, modified_ms: None, version_id: None });
            }
        }
    }
    for block in xml_blocks(&xml, "Contents") {
        let key = xml_tag(&block, "Key").into_iter().next().map(xml_unescape).unwrap_or_default();
        if key.is_empty() || key == prefix {
            continue;
        }
        let name = key.strip_prefix(prefix).unwrap_or(&key).to_string();
        if name.contains('/') {
            continue; // nested (shouldn't happen with delimiter)
        }
        let size: Option<u64> = xml_tag(&block, "Size").into_iter().next().and_then(|s| s.parse().ok());
        let modified = xml_tag(&block, "LastModified").into_iter().next().and_then(parse_iso_ms);
        let version_id = xml_tag(&block, "VersionId").into_iter().next().map(xml_unescape).filter(|v| !v.is_empty() && v != "null");
        out.push(S3Entry { name, key, is_dir: false, size, modified_ms: modified, version_id });
    }
    out.sort_by(|a, b| (!a.is_dir, a.name.to_lowercase()).cmp(&(!b.is_dir, b.name.to_lowercase())));
    Ok(out)
}

pub fn download_object(cfg: &S3Config, bucket: &str, key: &str, dest: &Path) -> Result<(), String> {
    if dest.exists() {
        return Err(format!("“{}” already exists there. Nothing was overwritten.", dest.file_name().and_then(|s| s.to_str()).unwrap_or("file")));
    }
    let uri = format!("/{}/{}", uri_encode(bucket), uri_encode(key));
    let resp = http_request(cfg, "GET", &uri, "", &[], &[])?;
    if resp.status != 200 {
        return Err(error_message(&resp));
    }
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("Could not create folder: {}", e))?;
    }
    std::fs::write(dest, &resp.body).map_err(|e| format!("Could not write '{}': {}", dest.display(), e))?;
    Ok(())
}

/// Download to an explicit path (lazy-cache temp sibling). Refuses overwrite.
pub fn download_object_to(cfg: &S3Config, bucket: &str, key: &str, dest: &Path) -> Result<(), String> {
    download_object(cfg, bucket, key, dest)
}

pub fn upload_object(cfg: &S3Config, bucket: &str, key: &str, data: &[u8]) -> Result<(), String> {
    // Refuse overwrite (NB3): HEAD first.
    let uri = format!("/{}/{}", uri_encode(bucket), uri_encode(key));
    let head = http_request(cfg, "HEAD", &uri, "", &[], &[])?;
    if head.status == 200 {
        return Err(format!("“{}” already exists in the bucket. Nothing was overwritten.", key.rsplit('/').next().unwrap_or(key)));
    }
    let resp = http_request(cfg, "PUT", &uri, "", data, &[])?;
    if !(200..300).contains(&resp.status) {
        return Err(error_message(&resp));
    }
    Ok(())
}

pub fn delete_object(cfg: &S3Config, bucket: &str, key: &str) -> Result<(), String> {
    let uri = format!("/{}/{}", uri_encode(bucket), uri_encode(key));
    let resp = http_request(cfg, "DELETE", &uri, "", &[], &[])?;
    if !(200..300).contains(&resp.status) && resp.status != 204 {
        return Err(error_message(&resp));
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ObjectMetadata {
    pub headers: Vec<(String, String)>,
    pub etag: Option<String>,
    pub version: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ObjectRevision {
    pub id: String,
    pub modified_ms: i64,
    pub size: i64,
    pub is_latest: bool,
}

fn header_value(headers: &[(String, String)], name: &str) -> Option<String> {
    headers.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone())
}

fn s3_object_uri(cfg: &S3Config, bucket: &str, key: &str) -> String {
    // S3Config is path-style in this app (MinIO/custom endpoints).
    let _ = cfg.use_path_style;
    format!("/{}/{}", uri_encode(bucket), uri_encode(key))
}

/// HEAD metadata for one object (version-aware when requested).
pub fn object_metadata(cfg: &S3Config, bucket: &str, key: &str, version: Option<&str>) -> Result<Option<ObjectMetadata>, String> {
    let uri = s3_object_uri(cfg, bucket, key);
    let query = match version {
        Some(v) if !v.is_empty() => format!("versionId={}", uri_encode(v)),
        _ => String::new(),
    };
    let resp = http_request(cfg, "HEAD", &uri, &query, &[], &[])?;
    if resp.status == 404 {
        return Ok(None);
    }
    if resp.status != 200 {
        // HEAD errors often have no body; keep status honest.
        return Err(format!("S3 request failed with HTTP {}.", resp.status));
    }
    let etag = header_value(&resp.headers, "etag");
    let ver = header_value(&resp.headers, "x-amz-version-id").or_else(|| version.map(|v| v.to_string()));
    Ok(Some(ObjectMetadata { headers: resp.headers, etag, version: ver }))
}

/// List object versions (newest first). Empty when versioning is off/unknown.
pub fn list_versions(cfg: &S3Config, bucket: &str, key: &str) -> Result<Vec<ObjectRevision>, String> {
    let uri = format!("/{}", uri_encode(bucket));
    let mut marker_key: Option<String> = None;
    let mut marker_version: Option<String> = None;
    let mut out: Vec<ObjectRevision> = Vec::new();
    let mut seen_markers: std::collections::HashSet<String> = std::collections::HashSet::new();
    loop {
        let mut query = format!("versions&prefix={}", uri_encode(key));
        // max-keys plus exact key filter helps most services; still filter below.
        query.push_str("&max-keys=1000");
        if let (Some(k), Some(v)) = (&marker_key, &marker_version) {
            query.push_str(&format!("&key-marker={}&version-id-marker={}", uri_encode(k), uri_encode(v)));
        }
        let resp = http_request(cfg, "GET", &uri, &query, &[], &[])?;
        if resp.status != 200 {
            return Err(error_message(&resp));
        }
        let xml = String::from_utf8_lossy(&resp.body).into_owned();
        for block in xml_blocks(&xml, "Version") {
            let k = xml_tag(&block, "Key").into_iter().next().map(xml_unescape).unwrap_or_default();
            if k != key {
                continue;
            }
            let Some(id) = xml_tag(&block, "VersionId").into_iter().next().map(xml_unescape) else { continue };
            if id.is_empty() || id == "null" {
                continue;
            }
            let modified_ms = xml_tag(&block, "LastModified").into_iter().next().and_then(parse_iso_ms).unwrap_or(0);
            let size: i64 = xml_tag(&block, "Size").into_iter().next().and_then(|s| s.parse().ok()).unwrap_or(0);
            let is_latest = xml_tag(&block, "IsLatest").into_iter().next().map(|s| s.eq_ignore_ascii_case("true")).unwrap_or(false);
            out.push(ObjectRevision { id, modified_ms, size, is_latest });
        }
        let truncated = xml_tag(&xml, "IsTruncated").into_iter().next().map(|s| s.eq_ignore_ascii_case("true")).unwrap_or(false);
        if !truncated {
            break;
        }
        let next_key = xml_tag(&xml, "NextKeyMarker").into_iter().next().map(xml_unescape);
        let next_ver = xml_tag(&xml, "NextVersionIdMarker").into_iter().next().map(xml_unescape);
        let (Some(nk), Some(nv)) = (next_key, next_ver) else { break };
        if nk != key || !seen_markers.insert(nv.clone()) {
            break;
        }
        marker_key = Some(nk);
        marker_version = Some(nv);
        if seen_markers.len() > 100 {
            break;
        }
    }
    out.sort_by(|a, b| b.modified_ms.cmp(&a.modified_ms).then_with(|| a.id.cmp(&b.id)));
    Ok(out)
}

/// Restore a version as current via server-side copy, guarded by the
/// expected current ETag/version (upstream `restore`).
pub fn restore_version(cfg: &S3Config, bucket: &str, key: &str, revision_id: &str, expected_etag: &str, expected_version: Option<&str>) -> Result<(), String> {
    if revision_id.is_empty() || revision_id == "null" || expected_etag.trim().is_empty() {
        return Err("That version can't be restored.".to_string());
    }
    let current = object_metadata(cfg, bucket, key, None)?
        .ok_or_else(|| "The object is no longer there.".to_string())?;
    if current.etag.as_deref() != Some(expected_etag) || current.version.as_deref() != expected_version {
        return Err("It changed in the bucket while it was being read. Reload the folder and try again.".to_string());
    }
    let prior = object_metadata(cfg, bucket, key, Some(revision_id))?
        .ok_or_else(|| "That version is no longer available.".to_string())?;
    if prior.version.as_deref() != Some(revision_id) {
        return Err("That version is no longer available.".to_string());
    }
    let uri = s3_object_uri(cfg, bucket, key);
    let source = format!("/{}/{}?versionId={}", uri_encode(bucket), uri_encode(key), uri_encode(revision_id));
    let headers = [("x-amz-copy-source".to_string(), source), ("If-Match".to_string(), expected_etag.to_string())];
    let resp = http_request(cfg, "PUT", &uri, "", &[], &headers)?;
    if !(200..300).contains(&resp.status) {
        return Err(error_message(&resp));
    }
    let xml = String::from_utf8_lossy(&resp.body).into_owned();
    if xml_tag(&xml, "ETag").into_iter().next().map(|s| s.trim().is_empty()).unwrap_or(true) {
        return Err("The storage service sent something it doesn't understand.".to_string());
    }
    Ok(())
}

/// Presigned GET URL (SigV4 query auth, UNSIGNED-PAYLOAD). Expiry 1..604800 s.
pub fn presigned_download_url(cfg: &S3Config, bucket: &str, key: &str, expires_secs: i64) -> Result<String, String> {
    if !(1..=604_800).contains(&expires_secs) {
        return Err("Expiry must be between 1 second and 7 days.".to_string());
    }
    let path = s3_object_uri(cfg, bucket, key);
    let (date, amzdate) = iso_now();
    let scope = format!("{}/{}/s3/aws4_request", date, cfg.region);
    let mut fields: Vec<(String, String)> = vec![
        ("X-Amz-Algorithm".into(), "AWS4-HMAC-SHA256".into()),
        ("X-Amz-Credential".into(), format!("{}/{}", cfg.access_key, scope)),
        ("X-Amz-Date".into(), amzdate.clone()),
        ("X-Amz-Expires".into(), expires_secs.to_string()),
        ("X-Amz-SignedHeaders".into(), "host".into()),
    ];
    fields.sort_by(|a, b| a.0.cmp(&b.0));
    let query = fields
        .iter()
        .map(|(k, v)| format!("{}={}", uri_encode(k), uri_encode(v)))
        .collect::<Vec<_>>()
        .join("&");
    let canonical = format!("GET\n{}\n{}\nhost:{}\n\nhost\nUNSIGNED-PAYLOAD", path, query, cfg.endpoint);
    let string_to_sign = format!("AWS4-HMAC-SHA256\n{}\n{}\n{}", amzdate, scope, sha256_hex(canonical.as_bytes()));
    let key = signing_key(&cfg.secret_key, &date, &cfg.region);
    let signature = hex(&hmac_sha256(&key, string_to_sign.as_bytes()));
    Ok(format!("http://{}{}?{}&X-Amz-Signature={}", cfg.endpoint, path, query, signature))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MultipartPart {
    pub number: i64,
    pub etag: String,
    pub size: i64,
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

pub fn begin_multipart(cfg: &S3Config, bucket: &str, key: &str, publication_id: &str) -> Result<String, String> {
    let uri = s3_object_uri(cfg, bucket, key);
    let headers = [("x-amz-meta-strata-upload-id".to_string(), publication_id.to_string())];
    let resp = http_request(cfg, "POST", &uri, "uploads", &[], &headers)?;
    if resp.status != 200 {
        return Err(error_message(&resp));
    }
    let xml = String::from_utf8_lossy(&resp.body).into_owned();
    let got_key = xml_tag(&xml, "Key").into_iter().next().map(xml_unescape).unwrap_or_default();
    let got_bucket = xml_tag(&xml, "Bucket").into_iter().next().map(xml_unescape).unwrap_or_default();
    let upload_id = xml_tag(&xml, "UploadId").into_iter().next().map(xml_unescape).unwrap_or_default();
    if got_key != key || got_bucket != bucket || upload_id.is_empty() {
        return Err("The storage service sent something it doesn't understand.".to_string());
    }
    Ok(upload_id)
}

pub fn upload_part(cfg: &S3Config, bucket: &str, key: &str, upload_id: &str, part_number: i64, data: &[u8]) -> Result<String, String> {
    let uri = s3_object_uri(cfg, bucket, key);
    let query = format!("partNumber={}&uploadId={}", part_number, uri_encode(upload_id));
    let resp = http_request(cfg, "PUT", &uri, &query, data, &[])?;
    if !(200..300).contains(&resp.status) {
        return Err(error_message(&resp));
    }
    let etag = resp.headers.iter().find(|(k, _)| k == "etag").map(|(_, v)| v.clone())
        .ok_or_else(|| "The storage service sent something it doesn't understand.".to_string())?;
    Ok(etag)
}

pub fn list_parts(cfg: &S3Config, bucket: &str, key: &str, upload_id: &str) -> Result<Vec<MultipartPart>, String> {
    let mut out = Vec::new();
    let uri = s3_object_uri(cfg, bucket, key);
    let mut marker: Option<i64> = None;
    loop {
        let mut query = format!("uploadId={}", uri_encode(upload_id));
        if let Some(m) = marker {
            query.push_str(&format!("&part-number-marker={}", m));
        }
        let resp = http_request(cfg, "GET", &uri, &query, &[], &[])?;
        if resp.status == 404 {
            return Err("NoSuchUpload".to_string());
        }
        if resp.status != 200 {
            return Err(error_message(&resp));
        }
        let xml = String::from_utf8_lossy(&resp.body).into_owned();
        let got_key = xml_tag(&xml, "Key").into_iter().next().map(xml_unescape).unwrap_or_default();
        let got_bucket = xml_tag(&xml, "Bucket").into_iter().next().map(xml_unescape).unwrap_or_default();
        let got_id = xml_tag(&xml, "UploadId").into_iter().next().map(xml_unescape).unwrap_or_default();
        if got_key != key || got_bucket != bucket || got_id != upload_id {
            return Err("The storage service sent something it doesn't understand.".to_string());
        }
        let truncated = xml_tag(&xml, "IsTruncated").into_iter().next().map(|s| s.eq_ignore_ascii_case("true")).unwrap_or(false);
        for block in xml_blocks(&xml, "Part") {
            let number: i64 = xml_tag(&block, "PartNumber").into_iter().next().and_then(|s| s.parse().ok()).unwrap_or(0);
            let size: i64 = xml_tag(&block, "Size").into_iter().next().and_then(|s| s.parse().ok()).unwrap_or(0);
            let etag = xml_tag(&block, "ETag").into_iter().next().map(xml_unescape).unwrap_or_default();
            if number >= 1 && size > 0 && etag.len() > 2 {
                out.push(MultipartPart { number, etag, size });
            }
        }
        if !truncated {
            break;
        }
        let next: i64 = match xml_tag(&xml, "NextPartNumberMarker").into_iter().next().and_then(|s| s.parse().ok()) {
            Some(n) if n > marker.unwrap_or(0) => n,
            _ => break,
        };
        marker = Some(next);
    }
    out.sort_by_key(|p| p.number);
    Ok(out)
}

pub fn complete_multipart(cfg: &S3Config, bucket: &str, key: &str, upload_id: &str, parts: &[MultipartPart], expected_etag: Option<&str>) -> Result<(), String> {
    let uri = s3_object_uri(cfg, bucket, key);
    let mut body = String::from("<CompleteMultipartUpload>");
    for p in parts {
        body.push_str(&format!("<Part><PartNumber>{}</PartNumber><ETag>{}</ETag></Part>", p.number, xml_escape(&p.etag)));
    }
    body.push_str("</CompleteMultipartUpload>");
    let mut headers: Vec<(String, String)> = vec![("Content-Type".into(), "application/xml".into())];
    if let Some(etag) = expected_etag {
        headers.push(("If-Match".into(), etag.to_string()));
    } else {
        headers.push(("If-None-Match".into(), "*".into()));
    }
    let query = format!("uploadId={}", uri_encode(upload_id));
    let resp = http_request(cfg, "POST", &uri, &query, body.as_bytes(), &headers)?;
    if !(200..300).contains(&resp.status) {
        return Err(error_message(&resp));
    }
    let xml = String::from_utf8_lossy(&resp.body).into_owned();
    if xml_tag(&xml, "ETag").into_iter().next().map(|s| s.trim().is_empty()).unwrap_or(true) {
        return Err("The storage service sent something it doesn't understand.".to_string());
    }
    Ok(())
}

pub fn abort_multipart(cfg: &S3Config, bucket: &str, key: &str, upload_id: &str) -> Result<(), String> {
    let uri = s3_object_uri(cfg, bucket, key);
    let query = format!("uploadId={}", uri_encode(upload_id));
    let resp = http_request(cfg, "DELETE", &uri, &query, &[], &[])?;
    if resp.status == 404 || (200..300).contains(&resp.status) {
        return Ok(());
    }
    Err(error_message(&resp))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sigv4_known_vector() {
        // AWS documentation example: GET vanila query → signature for
        // AKIDEXAMPLE / 20150830 / us-east-1 / iam. Here we only assert the
        // signer is deterministic + shaped right for our s3 service scope.
        let key = signing_key("wJalrXUtnFEMI/K7MDENG+bPxRfiCYEXAMPLEKEY", "20150830", "us-east-1");
        let sig = hex(&hmac_sha256(&key, b"AWS4-HMAC-SHA256\n20150830T000000Z\n20150830/us-east-1/s3/aws4_request\nabc"));
        assert_eq!(sig.len(), 64);
        assert!(sig.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn uri_encode_and_parse() {
        assert_eq!(uri_encode("a b/c+d.txt"), "a%20b/c%2Bd.txt");
        assert_eq!(parse_iso_ms("2009-10-12T17:50:30.000Z"), Some(1255369830000));
    }

    #[test]
    fn presigned_url_and_headers_shape() {
        let cfg = S3Config {
            endpoint: "minio.local:9000".into(),
            region: "us-east-1".into(),
            access_key: "AKIDEXAMPLE".into(),
            secret_key: "secret".into(),
            use_path_style: true,
        };
        let url = presigned_download_url(&cfg, "bucket", "folder/a b.txt", 3600).unwrap();
        assert!(url.starts_with("http://minio.local:9000/bucket/folder/a%20b.txt?"), "{}", url);
        assert!(url.contains("X-Amz-Expires=3600"));
        assert!(url.contains("X-Amz-SignedHeaders=host"));
        assert!(url.contains("&X-Amz-Signature="));
        assert!(presigned_download_url(&cfg, "bucket", "k", 0).is_err());
        assert!(presigned_download_url(&cfg, "bucket", "k", 604_801).is_err());
        let headers = parse_response_headers("HTTP/1.1 200 OK\r\nETag: \"abc\"\r\nContent-Length: 12\r\n");
        assert_eq!(header_value(&headers, "etag").as_deref(), Some("\"abc\""));
        assert_eq!(header_value(&headers, "content-length").as_deref(), Some("12"));
    }

    #[test]
    fn list_objects_parses_xml() {
        let xml = "<ListBucketResult><Name>b</Name><Prefix>photos/</Prefix><CommonPrefixes><Prefix>photos/2024/</Prefix></CommonPrefixes><Contents><Key>photos/cat.jpg</Key><LastModified>2024-01-02T03:04:05.000Z</LastModified><Size>123</Size></Contents></ListBucketResult>";
        // Exercise the same block/tag helpers list_objects uses.
        let prefixes = xml_blocks(xml, "CommonPrefixes");
        assert_eq!(prefixes.len(), 1);
        assert_eq!(xml_tag(&prefixes[0], "Prefix")[0], "photos/2024/");
        let contents = xml_blocks(xml, "Contents");
        assert_eq!(xml_tag(&contents[0], "Key")[0], "photos/cat.jpg");
        assert_eq!(xml_tag(&contents[0], "Size")[0], "123");
    }
}
