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

//! X.509 certificate preview (.cer/.crt/.der/.pem).
//!
//! Parses PEM bundles and raw DER with x509-parser (display only — no chain
//! building, no signature verification). Each certificate reports identity,
//! issuer, serial, validity, algorithms, SANs and a SHA-256 fingerprint.
//! Apple provisioning profiles (.mobileprovision) are a different format and
//! stay pending.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const CERT_BYTE_LIMIT: u64 = 16 * 1024 * 1024;
pub const CERT_COUNT_LIMIT: usize = 64;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CertInfo {
    pub subject: String,
    pub issuer: String,
    pub serial_hex: String,
    pub not_before_ms: i64,
    pub not_after_ms: i64,
    pub is_expired: bool,
    pub is_self_signed: bool,
    pub sig_alg: String,
    pub key_alg: String,
    pub fingerprint_sha256: String,
    pub san_dns: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CertPreview {
    pub format: String,
    pub certs: Vec<CertInfo>,
}

fn hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0xf) as usize] as char);
    }
    out
}

/// Friendly name for a signature/key algorithm OID, else the dotted form.
fn alg_name(dotted: &str) -> String {
    match dotted {
        "1.2.840.113549.1.1.1" => "RSA".to_string(),
        "1.2.840.10045.2.1" => "EC".to_string(),
        "1.2.840.10040.4.1" => "DSA".to_string(),
        "1.3.101.112" => "Ed25519".to_string(),
        "1.3.101.113" => "Ed448".to_string(),
        "1.2.840.113549.1.1.5" => "sha1WithRSA".to_string(),
        "1.2.840.113549.1.1.11" => "sha256WithRSA".to_string(),
        "1.2.840.113549.1.1.12" => "sha384WithRSA".to_string(),
        "1.2.840.113549.1.1.13" => "sha512WithRSA".to_string(),
        "1.2.840.10045.4.1" => "ecdsa-with-SHA1".to_string(),
        "1.2.840.10045.4.3.2" => "ecdsa-with-SHA256".to_string(),
        "1.2.840.10045.4.3.3" => "ecdsa-with-SHA384".to_string(),
        "1.2.840.10045.4.3.4" => "ecdsa-with-SHA512".to_string(),
        other => other.to_string(),
    }
}

fn san_names(cert: &x509_parser::certificate::X509Certificate) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(Some(san)) = cert.subject_alternative_name() else {
        return out;
    };
    for name in &san.value.general_names {
        match name {
            x509_parser::extensions::GeneralName::DNSName(s) => out.push(s.to_string()),
            x509_parser::extensions::GeneralName::RFC822Name(s) => out.push(s.to_string()),
            x509_parser::extensions::GeneralName::IPAddress(bytes) => {
                if bytes.len() == 4 {
                    out.push(format!("{}.{}.{}.{}", bytes[0], bytes[1], bytes[2], bytes[3]));
                } else if bytes.len() == 16 {
                    let mut groups = Vec::with_capacity(8);
                    for chunk in bytes.chunks_exact(2) {
                        groups.push(format!("{:x}", u16::from_be_bytes([chunk[0], chunk[1]])));
                    }
                    out.push(groups.join(":"));
                }
            }
            _ => {}
        }
    }
    out
}

fn cert_info(der: &[u8], now_secs: i64) -> Result<CertInfo, String> {
    let (_, cert) = x509_parser::parse_x509_certificate(der).map_err(|_| "This file is not a certificate.".to_string())?;
    let validity = cert.validity();
    let not_before = validity.not_before.timestamp();
    let not_after = validity.not_after.timestamp();
    let subject = cert.subject().to_string();
    let issuer = cert.issuer().to_string();
    let serial_hex = hex_lower(&cert.serial.to_bytes_be()).to_uppercase();
    let fingerprint_sha256 = hex_lower(&Sha256::digest(cert.as_raw()));
    let sig_alg = alg_name(&cert.signature_algorithm.algorithm.to_string());
    let key_alg = alg_name(&cert.public_key().algorithm.algorithm.to_string());
    Ok(CertInfo {
        is_expired: now_secs > not_after,
        is_self_signed: subject == issuer,
        subject,
        issuer,
        serial_hex,
        not_before_ms: not_before.saturating_mul(1000),
        not_after_ms: not_after.saturating_mul(1000),
        sig_alg,
        key_alg,
        fingerprint_sha256,
        san_dns: san_names(&cert),
    })
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Parse certificate bytes (PEM bundle or raw DER) into a preview.
pub fn preview_cert_bytes(data: &[u8]) -> Result<CertPreview, String> {
    let mut blobs: Vec<Vec<u8>> = Vec::new();
    let mut is_pem = false;
    if data.windows(11).any(|w| w == b"-----BEGIN ") {
        is_pem = true;
        for block in x509_parser::pem::Pem::iter_from_buffer(data) {
            let Ok(pem) = block else { continue };
            if pem.label == "CERTIFICATE" || pem.label == "TRUSTED CERTIFICATE" {
                blobs.push(pem.contents);
            }
        }
        if blobs.is_empty() {
            return Err("This file holds no certificates.".to_string());
        }
    } else {
        blobs.push(data.to_vec());
    }
    if blobs.len() > CERT_COUNT_LIMIT {
        return Err("This file holds too many certificates to preview.".to_string());
    }
    let now = now_secs();
    let mut certs = Vec::with_capacity(blobs.len());
    for (i, blob) in blobs.iter().enumerate() {
        match cert_info(blob, now) {
            Ok(info) => certs.push(info),
            Err(e) if blobs.len() == 1 => return Err(e),
            Err(_) => {
                return Err(format!("Certificate {} in this file is damaged.", i + 1));
            }
        }
    }
    Ok(CertPreview { format: if is_pem { "PEM".to_string() } else { "DER".to_string() }, certs })
}

pub fn preview_cert(path: &std::path::Path) -> Result<CertPreview, String> {
    let meta = std::fs::symlink_metadata(path).map_err(|e| format!("Could not read '{}': {}", path.display(), e))?;
    if !meta.is_file() {
        return Err(format!("'{}' is not a file.", path.display()));
    }
    let mut f = std::fs::File::open(path).map_err(|e| format!("Could not read '{}': {}", path.display(), e))?;
    let mut data = Vec::new();
    use std::io::Read as _;
    f.by_ref()
        .take(CERT_BYTE_LIMIT + 1)
        .read_to_end(&mut data)
        .map_err(|e| format!("Could not read '{}': {}", path.display(), e))?;
    if data.len() as u64 > CERT_BYTE_LIMIT {
        return Err("This certificate file is too large to preview.".to_string());
    }
    preview_cert_bytes(&data)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_cert(sans: Vec<String>) -> rcgen::Certificate {
        rcgen::generate_simple_self_signed(sans).unwrap().cert
    }

    #[test]
    fn pem_self_signed_roundtrip() {
        let pem = make_cert(vec!["example.com".to_string()]).pem();
        let preview = preview_cert_bytes(pem.as_bytes()).unwrap();
        assert_eq!(preview.format, "PEM");
        assert_eq!(preview.certs.len(), 1);
        let c = &preview.certs[0];
        assert!(c.san_dns.iter().any(|s| s == "example.com"), "sans: {:?}", c.san_dns);
        assert!(!c.is_expired);
        assert!(c.is_self_signed);
        assert!(!c.subject.is_empty() && !c.issuer.is_empty());
        assert!(!c.serial_hex.is_empty());
        assert!(!c.sig_alg.is_empty() && !c.key_alg.is_empty());
        assert_eq!(c.fingerprint_sha256.len(), 64);
        assert!(c.fingerprint_sha256.chars().all(|ch| ch.is_ascii_hexdigit()));
        assert!(c.not_before_ms < c.not_after_ms);
    }

    #[test]
    fn der_and_bundle_shapes() {
        let a = make_cert(vec!["a.example".to_string()]);
        let b = make_cert(vec!["b.example".to_string()]);
        let der: &[u8] = a.der().as_ref();
        let single = preview_cert_bytes(der).unwrap();
        assert_eq!(single.format, "DER");
        assert_eq!(single.certs.len(), 1);
        let bundle = format!("{}{}", a.pem(), b.pem());
        let both = preview_cert_bytes(bundle.as_bytes()).unwrap();
        assert_eq!(both.format, "PEM");
        assert_eq!(both.certs.len(), 2);
        assert_ne!(both.certs[0].fingerprint_sha256, both.certs[1].fingerprint_sha256);
        assert_eq!(single.certs[0].fingerprint_sha256, both.certs[0].fingerprint_sha256);
    }

    #[test]
    fn expired_flag_on_old_cert() {
        let mut params = rcgen::CertificateParams::new(vec!["old.example".to_string()]).unwrap();
        params.not_before = rcgen::date_time_ymd(2020, 1, 1);
        params.not_after = rcgen::date_time_ymd(2021, 1, 1);
        let key = rcgen::KeyPair::generate().unwrap();
        let pem = params.self_signed(&key).unwrap().pem();
        let preview = preview_cert_bytes(pem.as_bytes()).unwrap();
        assert!(preview.certs[0].is_expired);
    }

    #[test]
    fn garbage_refused() {
        assert!(preview_cert_bytes(b"not a certificate at all, just text").is_err());
        assert!(preview_cert_bytes(b"").is_err());
        assert!(preview_cert_bytes(b"\x30\x82\x01\x02garbage-der-tail").is_err());
        let not_certs = "-----BEGIN FOO-----\nQUJD\n-----END FOO-----\n";
        assert!(preview_cert_bytes(not_certs.as_bytes()).unwrap_err().contains("no certificates"));
    }

    #[test]
    fn preview_cert_file_end_to_end() {
        let dir = std::env::temp_dir().join(format!("superfiles-cert-{}-{}", std::process::id(), line!()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let pem = make_cert(vec!["file.example".to_string()]).pem();
        let path = dir.join("test.pem");
        std::fs::write(&path, &pem).unwrap();
        let preview = preview_cert(&path).unwrap();
        assert_eq!(preview.certs.len(), 1);
        assert!(preview_cert(&dir.join("missing.pem")).is_err());
        assert!(preview_cert(&dir).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
