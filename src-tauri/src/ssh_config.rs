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

//! `~/.ssh/config` import for SFTP profiles (IMP-054, slice 4).
//!
//! Reads the user's OpenSSH client config and answers two questions: which
//! literal Host aliases exist (for suggestions), and what a given alias
//! resolves to (first-match-wins over HostName/User/Port/IdentityFile, the
//! way OpenSSH itself merges blocks). `Match` blocks and `Include` lines are
//! skipped; `%` tokens in IdentityFile expand for `%%`, `%d` (home), `%h`
//! (resolved host) and `%r` (resolved user), anything else stays literal.

use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SshHostHit {
    pub host: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key_path: Option<String>,
}

#[derive(Debug, Default)]
struct HostBlock {
    patterns: Vec<String>,
    hostname: Option<String>,
    user: Option<String>,
    ports: Vec<String>,
    identity_files: Vec<String>,
}

/// Parse the text of an OpenSSH client config into its Host blocks. Keyword
/// matching is case-insensitive; `Match` blocks and `Include` lines are
/// skipped (documented pending work).
fn parse_blocks(text: &str) -> Vec<HostBlock> {
    let mut blocks: Vec<HostBlock> = Vec::new();
    let mut current: Option<HostBlock> = None;
    let mut in_match = false;
    for raw_line in text.lines() {
        let line = strip_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        let (keyword, value) = split_keyword(line);
        if keyword.eq_ignore_ascii_case("host") {
            if let Some(done) = current.take() {
                blocks.push(done);
            }
            in_match = false;
            current = Some(HostBlock {
                patterns: value.split_whitespace().map(|s| s.to_string()).collect(),
                ..Default::default()
            });
        } else if keyword.eq_ignore_ascii_case("match") {
            if let Some(done) = current.take() {
                blocks.push(done);
            }
            in_match = true;
        } else if in_match || keyword.eq_ignore_ascii_case("include") {
            continue;
        } else if let Some(block) = current.as_mut() {
            let value = unquote(value);
            if keyword.eq_ignore_ascii_case("hostname") && block.hostname.is_none() {
                block.hostname = Some(value.to_string());
            } else if keyword.eq_ignore_ascii_case("user") && block.user.is_none() {
                block.user = Some(value.to_string());
            } else if keyword.eq_ignore_ascii_case("port") {
                block.ports.push(value.to_string());
            } else if keyword.eq_ignore_ascii_case("identityfile") {
                block.identity_files.push(value.to_string());
            }
        }
    }
    if let Some(done) = current.take() {
        blocks.push(done);
    }
    blocks
}

/// Cut a `#` comment: full-line always, trailing only after whitespace.
fn strip_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut i = 0;
    while let Some(pos) = line[i..].find('#') {
        let at = i + pos;
        if at == 0 || bytes[at - 1].is_ascii_whitespace() {
            return line[..at].trim_end();
        }
        i = at + 1;
    }
    line
}

/// Split `Keyword value` or `Keyword=value` (at most one `=`).
fn split_keyword(line: &str) -> (&str, &str) {
    let line = line.trim();
    if let Some(eq) = line.find('=') {
        let (k, v) = line.split_at(eq);
        let k = k.trim();
        if !k.is_empty() && !k.contains(char::is_whitespace) {
            return (k, v[1..].trim());
        }
    }
    match line.find(char::is_whitespace) {
        Some(i) => (line[..i].trim(), line[i..].trim()),
        None => (line, ""),
    }
}

fn unquote(value: &str) -> &str {
    let value = value.trim();
    if value.len() >= 2 && value.starts_with('"') && value.ends_with('"') {
        &value[1..value.len() - 1]
    } else {
        value
    }
}

/// OpenSSH Host pattern match: `*` spans anything, `?` one char, `!` negates
/// (a block matches when a non-negated pattern matches and none negated does).
fn host_matches(patterns: &[String], alias: &str) -> bool {
    let mut positive = false;
    for pattern in patterns {
        let (negated, body) = match pattern.strip_prefix('!') {
            Some(rest) => (true, rest),
            None => (false, pattern.as_str()),
        };
        if wildcard_match(body, alias) {
            if negated {
                return false;
            }
            positive = true;
        }
    }
    positive
}

fn wildcard_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let mut px = 0usize;
    let mut tx = 0usize;
    let mut star = None::<usize>;
    let mut mark = 0usize;
    while tx < t.len() {
        if px < p.len() && (p[px] == '?' || p[px] == t[tx]) {
            px += 1;
            tx += 1;
        } else if px < p.len() && p[px] == '*' {
            star = Some(px);
            mark = tx;
            px += 1;
        } else if let Some(s) = star {
            px = s + 1;
            mark += 1;
            tx = mark;
        } else {
            return false;
        }
    }
    while px < p.len() && p[px] == '*' {
        px += 1;
    }
    px == p.len()
}

fn expand_tokens(value: &str, home: &str, host: &str, user: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('%') => out.push('%'),
            Some('d') => out.push_str(home),
            Some('h') => out.push_str(host),
            Some('r') => out.push_str(user),
            Some(other) => {
                out.push('%');
                out.push(other);
            }
            None => out.push('%'),
        }
    }
    out
}

/// Resolve one alias against parsed config text (pure; file IO lives in the
/// caller so tests don't touch the real home directory).
fn lookup_in_text(alias: &str, text: &str, home: &str) -> Result<SshHostHit, String> {
    let alias = alias.trim();
    if alias.is_empty() {
        return Err("Enter an SSH alias first.".to_string());
    }
    let mut host: Option<String> = None;
    let mut user: Option<String> = None;
    let mut port: Option<u16> = None;
    let mut key_path: Option<String> = None;
    let mut matched = false;
    for block in parse_blocks(text) {
        if !host_matches(&block.patterns, alias) {
            continue;
        }
        matched = true;
        if host.is_none() {
            host = block.hostname.clone();
        }
        if user.is_none() {
            user = block.user.clone();
        }
        if port.is_none() {
            for raw in &block.ports {
                if let Ok(p) = raw.parse::<u16>() {
                    if p != 0 {
                        port = Some(p);
                        break;
                    }
                }
            }
        }
        if key_path.is_none() {
            key_path = block.identity_files.first().cloned();
        }
        if host.is_some() && user.is_some() && port.is_some() && key_path.is_some() {
            break;
        }
    }
    if !matched {
        return Err(format!("No Host '{}' in ~/.ssh/config.", alias));
    }
    let host = host.unwrap_or_else(|| alias.to_string());
    let user_value = user.clone().unwrap_or_default();
    let key_path = key_path.map(|k| expand_tokens(&k, home, &host, &user_value));
    Ok(SshHostHit { host, user, port, key_path })
}

/// Literal (non-wildcard, non-negated) Host aliases, in file order.
fn hosts_in_text(text: &str) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for block in parse_blocks(text) {
        for pattern in &block.patterns {
            if pattern.starts_with('!') || pattern.contains(['*', '?']) {
                continue;
            }
            if seen.insert(pattern.clone()) {
                out.push(pattern.clone());
            }
        }
    }
    out
}

fn config_path() -> Option<PathBuf> {
    dirs::home_dir().map(|h| h.join(".ssh").join("config"))
}

/// Resolve `alias` through the user's real `~/.ssh/config`.
pub fn lookup_ssh_host(alias: &str) -> Result<SshHostHit, String> {
    let path = config_path().ok_or_else(|| "Could not find your home folder.".to_string())?;
    lookup_ssh_host_in_file(alias, &path)
}

pub(crate) fn lookup_ssh_host_in_file(alias: &str, path: &Path) -> Result<SshHostHit, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|_| format!("Could not read '{}'.", path.display()))?;
    let home = path
        .parent()
        .and_then(|ssh| ssh.parent())
        .map(|h| h.to_string_lossy().into_owned())
        .unwrap_or_default();
    lookup_in_text(alias, &text, &home)
}

/// Literal Host aliases from the user's real `~/.ssh/config` (empty when the
/// file is missing — suggestions are best-effort).
pub fn list_ssh_config_hosts() -> Vec<String> {
    let Some(path) = config_path() else { return Vec::new() };
    let Ok(text) = std::fs::read_to_string(&path) else { return Vec::new() };
    hosts_in_text(&text)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
# full-line comment
Host office
    HostName office.example.com
    User ada
    Port 2222
    IdentityFile ~/.ssh/office_ed25519

Host *.internal TEST
    User bob # trailing comment
    Port=2200
    IdentityFile "%d/.ssh/internal.pem"

Host test
    HostName override.example.com

Host *.internal !secret.internal
    Port 9999

Match originalhost github.com
    IdentityFile ~/.ssh/should-be-ignored

Include extra.conf
"#;

    #[test]
    fn lookup_exact_host() {
        let hit = lookup_in_text("office", SAMPLE, "/home/ada").unwrap();
        assert_eq!(hit.host, "office.example.com");
        assert_eq!(hit.user.as_deref(), Some("ada"));
        assert_eq!(hit.port, Some(2222));
        assert_eq!(hit.key_path.as_deref(), Some("~/.ssh/office_ed25519"));
    }

    #[test]
    fn first_match_wins_across_blocks() {
        // Matching is case-sensitive: "TEST" hits the `*.internal TEST` block
        // only (user bob, port 2200, token-expanded key, alias as host).
        let hit = lookup_in_text("TEST", SAMPLE, "/home/bob").unwrap();
        assert_eq!(hit.host, "TEST");
        assert_eq!(hit.user.as_deref(), Some("bob"));
        assert_eq!(hit.port, Some(2200));
        assert_eq!(hit.key_path.as_deref(), Some("/home/bob/.ssh/internal.pem"));
        // Lowercase "test" hits only its own block (hostname, nothing else).
        let hit = lookup_in_text("test", SAMPLE, "/home/bob").unwrap();
        assert_eq!(hit.host, "override.example.com");
        assert_eq!(hit.user, None);
        assert_eq!(hit.port, None);
        assert_eq!(hit.key_path, None);
        // Earlier blocks stick when several match: db.internal takes port 2200
        // from the first wildcard block, not 9999 from the later one.
        let hit = lookup_in_text("db.internal", SAMPLE, "/home/bob").unwrap();
        assert_eq!(hit.port, Some(2200));
    }

    #[test]
    fn wildcard_and_negation() {
        let hit = lookup_in_text("db.internal", SAMPLE, "/home/x").unwrap();
        assert_eq!(hit.user.as_deref(), Some("bob"));
        assert_eq!(hit.port, Some(2200));
        // Negated alias skips the second block but still matches the first.
        let hit = lookup_in_text("secret.internal", SAMPLE, "/home/x").unwrap();
        assert_eq!(hit.port, Some(2200));
    }

    #[test]
    fn match_blocks_and_missing_alias() {
        // Match-block keys never leak into lookups.
        let hit = lookup_in_text("github.com", SAMPLE, "/home/x").unwrap_err();
        assert!(hit.contains("No Host"), "got: {}", hit);
        assert!(lookup_in_text("", SAMPLE, "/home/x").is_err());
        assert!(lookup_in_text("nosuchhost", SAMPLE, "/home/x").unwrap_err().contains("No Host"));
    }

    #[test]
    fn keyword_forms_and_case() {
        let text = "HOST mixed\n\thostname = Mixed.Example.COM\n\tUSER=Zoe\n\tPort 0\n\tPort 22\n";
        let hit = lookup_in_text("mixed", text, "/h").unwrap();
        assert_eq!(hit.host, "Mixed.Example.COM");
        assert_eq!(hit.user.as_deref(), Some("Zoe"));
        // Port 0 is invalid, so scanning continues to the valid one.
        assert_eq!(hit.port, Some(22));
    }

    #[test]
    fn token_expansion() {
        let text = "Host t\n  HostName h.example\n  User u\n  IdentityFile %d/keys/%h_%r%%done\n";
        let hit = lookup_in_text("t", text, "/home/u").unwrap();
        assert_eq!(hit.key_path.as_deref(), Some("/home/u/keys/h.example_u%done"));
    }

    #[test]
    fn hosts_list_skips_wildcards() {
        assert_eq!(hosts_in_text(SAMPLE), vec!["office".to_string(), "TEST".to_string(), "test".to_string()]);
    }

    #[test]
    fn lookup_from_file() {
        let root = std::env::temp_dir().join(format!("superfiles-sshcfg-{}-{}", std::process::id(), line!()));
        let path = root.join("home").join(".ssh").join("config");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, SAMPLE).unwrap();
        let hit = lookup_ssh_host_in_file("TEST", &path).unwrap();
        let home = root.join("home").to_string_lossy().into_owned();
        assert_eq!(hit.key_path.as_deref(), Some(format!("{}/.ssh/internal.pem", home).as_str()));
        assert!(lookup_ssh_host_in_file("nope", &path).is_err());
        assert!(lookup_ssh_host_in_file("x", &root.join("missing")).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }
}
