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

//! Azure Blob Storage (GitHub #51, upstream `AzureBlobClient` +
//! `AzureBlobSigning`): connection-string credentials (account + base64
//! account key), SharedKey HMAC-SHA256 signing (x-ms-version 2023-11-03),
//! container/prefix browse, upload (no overwrite by default), download
//! (no overwrite), delete, folder markers.
//!
//! Transport: HTTPS via rustls (Azure requires TLS) — the first TLS
//! client in the app; S3 keeps its plain-HTTP honesty rule.

use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const AZURE_VERSION: &str = "2023-11-03";

#[derive(Debug, Clone)]
pub struct AzureConfig {
    pub account: String,
    pub key: Vec<u8>,
    pub endpoint: String, // host only, e.g. "mystorage.blob.core.windows.net"
}

pub fn parse_connection_string(cs: &str) -> Result<AzureConfig, String> {
    if cs.len() > 16_384 {
        return Err("That connection string is too long.".to_string());
    }
    let mut fields: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for part in cs.split(';') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        if let Some((k, v)) = part.split_once('=') {
            fields.insert(k.trim().to_lowercase(), v.trim().to_string());
        }
    }
    let account = fields.get("accountname").cloned().unwrap_or_default();
    if account.is_empty() || account.len() > 24 || !account.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()) {
        return Err("The connection string has no valid AccountName.".to_string());
    }
    let secret = fields.get("accountkey").cloned().unwrap_or_default();
    let key = engine_base64_decode(&secret).ok_or("The account key is not valid base64.")?;
    if key.len() != 64 {
        return Err("The account key must decode to 64 bytes.".to_string());
    }
    let endpoint = fields
        .get("blobendpoint")
        .map(|e| e.trim().trim_start_matches("https://").trim_start_matches("http://").trim_matches('/').to_string())
        .filter(|e| !e.is_empty())
        .unwrap_or_else(|| format!("{}.blob.core.windows.net", account));
    Ok(AzureConfig { account, key, endpoint })
}

/// Minimal base64 decode (std alphabet, padding tolerant).
fn engine_base64_decode(s: &str) -> Option<Vec<u8>> {
    fn val(c: u8) -> Option<u32> {
        match c {
            b'A'..=b'Z' => Some((c - b'A') as u32),
            b'a'..=b'z' => Some((c - b'a' + 26) as u32),
            b'0'..=b'9' => Some((c - b'0' + 52) as u32),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let bytes: Vec<u8> = s.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    let mut out = Vec::new();
    for chunk in bytes.chunks(4) {
        let mut vals = [0u32; 4];
        let mut pad = 0usize;
        for (i, &c) in chunk.iter().enumerate() {
            if c == b'=' {
                pad += 1;
                vals[i] = 0;
            } else {
                vals[i] = val(c)?;
            }
        }
        let n = (vals[0] << 18) | (vals[1] << 12) | (vals[2] << 6) | vals[3];
        out.push((n >> 16) as u8);
        if pad < 2 {
            out.push((n >> 8) as u8);
        }
        if pad < 1 {
            out.push(n as u8);
        }
    }
    Some(out)
}

fn base64_encode(data: &[u8]) -> String {
    const ALPHA: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(ALPHA[(n >> 18) as usize & 63] as char);
        out.push(ALPHA[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { ALPHA[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { ALPHA[n as usize & 63] as char } else { '=' });
    }
    out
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

const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

fn http_date(secs: i64) -> String {
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let (hh, mm, ss) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    let (y, m, d) = civil_from_days(days);
    // 1970-01-01 was a Thursday.
    let wd = WEEKDAYS[((days % 7 + 7 + 4) % 7) as usize];
    format!("{}, {:02} {} {} {:02}:{:02}:{:02} GMT", wd, d, MONTHS[(m - 1) as usize], y, hh, mm, ss)
}

fn civil_from_days(z_in: i64) -> (i64, u32, u32) {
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

fn now_secs() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) as i64
}

/// SharedKey signature for one request (upstream `sign` string-to-sign).
fn shared_key_signature(
    cfg: &AzureConfig,
    method: &str,
    canonical_resource: &str,
    query: &BTreeMap<String, Vec<String>>,
    headers: &BTreeMap<String, String>,
    date_http: &str,
) -> String {
    let standard = [
        "Content-Encoding", "Content-Language", "Content-Length", "Content-MD5",
        "Content-Type", "Date", "If-Modified-Since", "If-Match", "If-None-Match",
        "If-Unmodified-Since", "Range",
    ];
    let mut fields: Vec<String> = vec![method.to_string()];
    for name in standard {
        let lower = name.to_lowercase();
        let value = headers.get(&lower).cloned().unwrap_or_default();
        fields.push(if lower == "content-length" && value == "0" { String::new() } else { value });
    }
    for (k, v) in headers.iter().filter(|(k, _)| k.starts_with("x-ms-")) {
        fields.push(format!("{}:{}", k, v.trim()));
    }
    let _ = date_http; // x-ms-date rides in the x-ms-* block above.
    fields.push(canonical_resource.to_string());
    for (k, values) in query {
        let mut sorted = values.clone();
        sorted.sort();
        fields.push(format!("{}:{}", k, sorted.join(",")));
    }
    base64_encode(&hmac_sha256(&cfg.key, fields.join("\n").as_bytes()))
}

fn tls_config() -> std::sync::Arc<rustls::ClientConfig> {
    static CFG: OnceLock<std::sync::Arc<rustls::ClientConfig>> = OnceLock::new();
    CFG.get_or_init(|| {
        let roots = rustls::RootCertStore {
            roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
        };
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
    body: Vec<u8>,
}

fn azure_request(
    cfg: &AzureConfig,
    method: &str,
    path: &str,
    query: &BTreeMap<String, Vec<String>>,
    extra_headers: &[(String, String)],
    body: &[u8],
) -> Result<Response, String> {
    let date = http_date(now_secs());
    let mut headers: BTreeMap<String, String> = BTreeMap::new();
    headers.insert("x-ms-version".into(), AZURE_VERSION.into());
    headers.insert("x-ms-date".into(), date.clone());
    for (k, v) in extra_headers {
        headers.insert(k.to_lowercase(), v.clone());
    }
    if !body.is_empty() || method == "PUT" {
        headers.entry("content-length".into()).or_insert_with(|| body.len().to_string());
    }
    let canonical = format!("/blob/{}{}", cfg.account, path);
    let signature = shared_key_signature(cfg, method, &canonical, query, &headers, &date);
    let authorization = format!("SharedKey {}:{}", cfg.account, signature);

    let query_str = query
        .iter()
        .flat_map(|(k, vs)| vs.iter().map(move |v| format!("{}={}", percent_encode(k), percent_encode(v))))
        .collect::<Vec<_>>()
        .join("&");
    let target = if query_str.is_empty() { path.to_string() } else { format!("{}?{}", path, query_str) };

    let addr = format!("{}:443", cfg.endpoint);
    let tcp = TcpStream::connect(&addr).map_err(|e| format!("Could not reach {}: {}", addr, e))?;
    tcp.set_read_timeout(Some(Duration::from_secs(60))).ok();
    tcp.set_write_timeout(Some(Duration::from_secs(60))).ok();
    let server_name = rustls::pki_types::ServerName::try_from(cfg.endpoint.clone())
        .map_err(|e| format!("Bad endpoint '{}': {}", cfg.endpoint, e))?;
    let mut tls = rustls::ClientConnection::new(tls_config(), server_name)
        .map_err(|e| format!("TLS setup failed: {}", e))?;
    tls.writer().write_all(format!("{} {} HTTP/1.1\r\nHost: {}\r\n", method, target, cfg.endpoint).as_bytes()).map_err(|e| e.to_string())?;
    tls.writer().write_all(format!("Authorization: {}\r\nx-ms-version: {}\r\nx-ms-date: {}\r\nConnection: close\r\n", authorization, AZURE_VERSION, date).as_bytes()).map_err(|e| e.to_string())?;
    for (k, v) in extra_headers {
        tls.writer().write_all(format!("{}: {}\r\n", k, v).as_bytes()).map_err(|e| e.to_string())?;
    }
    if !body.is_empty() || method == "PUT" {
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
    if status >= 300 {
        let msg = String::from_utf8_lossy(&body_bytes).into_owned();
        let short: String = msg.chars().take(300).collect();
        return Err(format!("Azure error {}: {}", status, short.trim()));
    }
    Ok(Response { status, body: body_bytes })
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

fn query(pairs: &[(&str, &str)]) -> BTreeMap<String, Vec<String>> {
    pairs.iter().map(|(k, v)| (k.to_string(), vec![v.to_string()])).collect()
}

/// List blobs under `prefix` in `container` (delimiter="/" for folders).
pub fn list_blobs(cfg: &AzureConfig, container: &str, prefix: &str, folders: bool) -> Result<Vec<(String, i64, bool)>, String> {
    let mut q = query(&[("restype", "container"), ("comp", "list"), ("prefix", prefix)]);
    if folders {
        q.insert("delimiter".into(), vec!["/".into()]);
    }
    let resp = azure_request(cfg, "GET", &format!("/{}", container), &q, &[], &[])?;
    let xml = String::from_utf8_lossy(&resp.body).into_owned();
    parse_blob_list(&xml, prefix)
}

fn xml_tag_all<'a>(xml: &'a str, tag: &str) -> Vec<&'a str> {
    let open = format!("<{}>", tag);
    let close = format!("</{}>", tag);
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(at) = rest.find(&open) {
        let inner = &rest[at + open.len()..];
        let Some(end) = inner.find(&close) else { break };
        out.push(&inner[..end]);
        rest = &inner[end + close.len()..];
    }
    out
}

fn parse_blob_list(xml: &str, prefix: &str) -> Result<Vec<(String, i64, bool)>, String> {
    let mut items = Vec::new();
    // Blob names first (order preserved), sizes per blob from its sibling
    // Content-Length; prefixes as folders.
    for name in xml_tag_all(xml, "Name") {
        let name = name.trim();
        if !name.starts_with(prefix) {
            continue;
        }
        items.push((name.to_string(), 0, false));
    }
    // Sizes: the Nth Content-Length belongs to the Nth Blob entry — reparse
    // per-Blob blocks for accuracy.
    let mut sized: Vec<(String, i64, bool)> = Vec::new();
    let mut rest = xml;
    while let Some(at) = rest.find("<Blob>") {
        let block_start = at;
        let Some(end_rel) = rest[at..].find("</Blob>") else { break };
        let block = &rest[block_start..block_start + end_rel];
        if let Some(name) = xml_tag_all(block, "Name").first() {
            let size: i64 = xml_tag_all(block, "Content-Length")
                .first()
                .and_then(|s| s.trim().parse().ok())
                .unwrap_or(0);
            sized.push((name.trim().to_string(), size, false));
        }
        rest = &rest[block_start + end_rel + 7..];
    }
    if !sized.is_empty() {
        items = sized;
    }
    // Prefix folders live in <BlobPrefix><Name>…</Name></BlobPrefix>.
    let mut rest2 = xml;
    while let Some(at) = rest2.find("<BlobPrefix>") {
        let Some(end_rel) = rest2[at..].find("</BlobPrefix>") else { break };
        let block = &rest2[at..at + end_rel];
        if let Some(name) = xml_tag_all(block, "Name").first() {
            let name = name.trim().to_string();
            if name.starts_with(prefix) && !items.iter().any(|(n, _, _)| n == &name) {
                items.push((name, 0, true));
            }
        }
        rest2 = &rest2[at + end_rel + 13..];
    }
    Ok(items)
}

/// Download a blob to a local path. Refuses overwrite.
pub fn download_blob(cfg: &AzureConfig, container: &str, key: &str, dest: &Path) -> Result<(), String> {
    if dest.exists() {
        return Err(format!("'{}' already exists; downloads never overwrite.", dest.display()));
    }
    let path = format!("/{}/{}", container, key);
    let resp = azure_request(cfg, "GET", &path, &BTreeMap::new(), &[], &[])?;
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(dest)
        .map_err(|e| format!("Could not save '{}': {}", dest.display(), e))?;
    f.write_all(&resp.body).map_err(|e| format!("Could not save '{}': {}", dest.display(), e))?;
    Ok(())
}

/// Upload bytes as a BlockBlob. Refuses overwrite (If-None-Match: *).
pub fn upload_blob(cfg: &AzureConfig, container: &str, key: &str, data: &[u8]) -> Result<(), String> {
    let path = format!("/{}/{}", container, key);
    let headers = [
        ("x-ms-blob-type".to_string(), "BlockBlob".to_string()),
        ("If-None-Match".to_string(), "*".to_string()),
    ];
    azure_request(cfg, "PUT", &path, &BTreeMap::new(), &headers, data)?;
    Ok(())
}

pub fn delete_blob(cfg: &AzureConfig, container: &str, key: &str) -> Result<(), String> {
    let path = format!("/{}/{}", container, key);
    azure_request(cfg, "DELETE", &path, &BTreeMap::new(), &[], &[])?;
    Ok(())
}

pub fn make_folder_marker(cfg: &AzureConfig, container: &str, prefix: &str) -> Result<(), String> {
    upload_blob(cfg, container, prefix, &[])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connection_string_parses_and_defaults_endpoint() {
        let key = base64_encode(&[7u8; 64]);
        let cs = format!("DefaultEndpointsProtocol=https;AccountName=mystorage;AccountKey={};EndpointSuffix=core.windows.net", key);
        let cfg = parse_connection_string(&cs).unwrap();
        assert_eq!(cfg.account, "mystorage");
        assert_eq!(cfg.key.len(), 64);
        assert_eq!(cfg.endpoint, "mystorage.blob.core.windows.net");
        let cs2 = format!("AccountName=devstore;AccountKey={};BlobEndpoint=http://127.0.0.1:10000/devstore;", key);
        let cfg2 = parse_connection_string(&cs2).unwrap();
        assert_eq!(cfg2.endpoint, "127.0.0.1:10000/devstore");
        assert!(parse_connection_string("AccountName=mystorage").is_err());
        assert!(parse_connection_string(&format!("AccountName=UPPER;AccountKey={}", key)).is_err());
    }

    #[test]
    fn base64_roundtrip() {
        for data in [&b""[..], b"f", b"fo", b"foo", b"foob", &[7u8; 64][..]] {
            assert_eq!(engine_base64_decode(&base64_encode(data)).unwrap(), data.to_vec());
        }
    }

    #[test]
    fn shared_key_string_shape() {
        let cfg = AzureConfig { account: "mystorage".into(), key: vec![7u8; 64], endpoint: "mystorage.blob.core.windows.net".into() };
        let mut headers: BTreeMap<String, String> = BTreeMap::new();
        headers.insert("x-ms-version".into(), AZURE_VERSION.into());
        headers.insert("x-ms-date".into(), "Mon, 01 Jan 2024 00:00:00 GMT".into());
        let q = query(&[("restype", "container"), ("comp", "list")]);
        let sig = shared_key_signature(&cfg, "GET", "/blob/mystorage/photos", &q, &headers, "");
        assert_eq!(sig.len(), 44, "base64 HMAC-SHA256 length");
        assert!(sig.ends_with('='));
    }

    #[test]
    fn http_date_format() {
        assert_eq!(http_date(0), "Thu, 01 Jan 1970 00:00:00 GMT");
        assert!(http_date(1_700_000_000).ends_with("GMT"));
    }

    #[test]
    fn blob_list_xml_parses_names_sizes_prefixes() {
        let xml = r#"<?xml version="1.0"?><EnumerationResults><Blobs><Blob><Name>photos/a.jpg</Name><Properties><Content-Length>123</Content-Length></Properties></Blob><Blob><Name>photos/b.jpg</Name><Properties><Content-Length>45</Content-Length></Properties></Blob><BlobPrefix><Name>photos/2024/</Name></BlobPrefix></Blobs></EnumerationResults>"#;
        let items = parse_blob_list(&xml, "photos/").unwrap();
        assert_eq!(items.len(), 3);
        assert_eq!(items[0], ("photos/a.jpg".to_string(), 123, false));
        assert_eq!(items[2], ("photos/2024/".to_string(), 0, true));
    }
}
