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

//! SFTP remote servers for Super Files by Don PELY (IMP-054, slice 2).
//!
//! Same op surface as FTP (`remote.rs` dispatches by profile kind): browse,
//! mkdir/delete/rename/move, streaming up/download. Auth order: explicit
//! private-key file, then password, then keyboard-interactive answering with
//! the password. Host keys are trust-on-first-use in our own data dir — a
//! changed key is a hard error naming a possible attack. SSH agent,
//! ProxyJump and `~/.ssh/known_hosts` integration are future work.

use russh::client::{self, Handle};
use russh::keys::PrivateKeyWithHashAlg;
use russh_sftp::client::SftpSession;
use std::fs;
use std::net::{SocketAddr, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, UNIX_EPOCH};

use crate::remote::RemoteEntry;

pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

pub(crate) fn runtime() -> &'static tokio::runtime::Runtime {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("tokio runtime")
    })
}

pub(crate) fn block_on<F: std::future::Future>(f: F) -> F::Output {
    runtime().block_on(f)
}

// ---------------- trust on first use ----------------

/// Host keys verified against the user's own `~/.ssh/known_hosts`, learned on
/// first sight (message surfaces through `note`). A changed key is a hard
/// refusal. Certificate host keys aren't supported yet.
#[derive(Clone)]
pub(crate) struct TrustHandler {
    host: String,
    port: u16,
    note: Arc<std::sync::Mutex<Option<String>>>,
}

impl client::Handler for TrustHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        key: &russh::keys::PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let russh::keys::PublicKeyOrCertificate::PublicKey { key, .. } = key else {
            *self.note.lock().unwrap() = Some("This server presented a certificate host key, which isn’t supported yet.".to_string());
            return Ok(false);
        };
        // Test seam: the toy-server suite points trust at a scratch file so the
        // real ~/.ssh/known_hosts is never touched. Production never sets it.
        let scratch = std::env::var("SUPERFILES_TEST_KNOWN_HOSTS").ok().filter(|s| !s.is_empty());
        let known = match scratch.as_deref() {
            Some(path) => russh::keys::known_hosts::check_known_hosts_path(&self.host, self.port, key, path),
            None => russh::keys::known_hosts::check_known_hosts(&self.host, self.port, key),
        };
        match known {
            Ok(true) => Ok(true),
            Ok(false) => {
                let learned = match scratch.as_deref() {
                    Some(path) => russh::keys::known_hosts::learn_known_hosts_path(&self.host, self.port, key, path),
                    None => russh::keys::known_hosts::learn_known_hosts(&self.host, self.port, key),
                };
                match learned {
                    Ok(()) => {
                        let fp = key.fingerprint(ssh_key::HashAlg::Sha256);
                        *self.note.lock().unwrap() = Some(format!("New host key trusted ({}).", fp));
                        Ok(true)
                    }
                    Err(e) => {
                        *self.note.lock().unwrap() = Some(format!("Could not record the new host key: {}", e));
                        Ok(false)
                    }
                }
            }
            Err(e) => {
                *self.note.lock().unwrap() = Some(format!(
                    "HOST KEY MISMATCH for {} — refusing to connect (possible attack). {}",
                    self.host, e
                ));
                Ok(false)
            }
        }
    }
}

// ---------------- connect + auth ----------------

pub(crate) struct SftpConn {
    pub ssh: SshConn,
    pub sftp: SftpSession,
}

/// Jump chain of a profile as (host, user, port, key file) legs. Each hop's
/// user/key falls back to the profile's own; the key passphrase and password
/// resolve per leg (explicit, else vault, else the shared one).
fn jump_chain(profile: &crate::remote::ServerProfile) -> Vec<(String, String, u16, Option<String>)> {
    profile
        .jumps
        .iter()
        .filter_map(|hop| {
            let host = hop.host.trim();
            if host.is_empty() {
                return None;
            }
            let user = hop
                .user
                .clone()
                .filter(|u| !u.trim().is_empty())
                .or_else(|| profile.user.clone())
                .unwrap_or_else(whoami_fallback);
            let key = hop
                .key_path
                .clone()
                .filter(|k| !k.trim().is_empty())
                .or_else(|| profile.key_path.clone());
            Some((host.to_string(), user, hop.port.unwrap_or(22), key))
        })
        .collect()
}

/// An authenticated SSH connection without any subsystem: shared by SFTP
/// (`connect_async`) and the remote shell (`terminal.rs`).
pub(crate) struct SshConn {
    pub session: Handle<TrustHandler>,
    pub jumps: Vec<Handle<TrustHandler>>,
    pub trust_note: Option<String>,
}

impl SshConn {
    pub(crate) async fn disconnect(self) {
        let _ = self.session.disconnect(russh::Disconnect::ByApplication, "", "").await;
        for jump in self.jumps.into_iter().rev() {
            let _ = jump.disconnect(russh::Disconnect::ByApplication, "", "").await;
        }
    }
}

async fn connect_async(
    profile: &crate::remote::ServerProfile,
    password: &str,
    key_passphrase: Option<&str>,
    jump_passwords: &[Option<String>],
    jump_key_passphrases: &[Option<String>],
) -> Result<SftpConn, String> {
    let ssh = connect_ssh(profile, password, key_passphrase, jump_passwords, jump_key_passphrases).await?;
    let sftp = open_sftp(&ssh.session).await?;
    Ok(SftpConn { ssh, sftp })
}

pub(crate) async fn connect_ssh(
    profile: &crate::remote::ServerProfile,
    password: &str,
    key_passphrase: Option<&str>,
    jump_passwords: &[Option<String>],
    jump_key_passphrases: &[Option<String>],
) -> Result<SshConn, String> {
    let port = profile.port.unwrap_or(22);
    let user = profile.user.clone().unwrap_or_else(whoami_fallback);
    let key_path = profile.key_path.clone();
    let use_agent = profile.agent;
    let chain = jump_chain(profile);
    if chain.is_empty() {
        let stream = dial_tcp(&profile.host, port, &profile.host).await?;
        let (mut session, trust_note) = handshake(stream, &profile.host, port, &profile.host).await?;
        authenticate(&mut session, &user, password, key_path.as_deref(), key_passphrase, use_agent, None).await?;
        return Ok(SshConn { session, jumps: Vec::new(), trust_note });
    }
    // Fold the chain: the first hop dials TCP, every later leg tunnels
    // through the previous leg's session. All sessions stay alive in SftpConn.
    let mut sessions: Vec<Handle<TrustHandler>> = Vec::with_capacity(chain.len());
    let mut notes: Vec<String> = Vec::new();
    for (i, (hop_host, hop_user, hop_port, hop_key)) in chain.iter().enumerate() {
        let display = format!("jump host {}", hop_host);
        let leg = format!("jump host '{}'", hop_host);
        // Per-hop secrets when set (explicit, else vault); otherwise the
        // shared ones. A wrong hop secret fails the leg (no silent retry
        // with the shared one) so typos surface instead of masking.
        let hop_password = jump_passwords
            .get(i)
            .and_then(|p| p.clone())
            .or_else(|| crate::remote::vault_get(&crate::remote::jump_vault_id(&profile.id, i)))
            .unwrap_or_else(|| password.to_string());
        let hop_key_passphrase = jump_key_passphrases
            .get(i)
            .and_then(|p| p.clone())
            .or_else(|| crate::remote::vault_get(&crate::remote::jump_key_vault_id(&profile.id, i)))
            .or_else(|| key_passphrase.map(|s| s.to_string()));
        if sessions.is_empty() {
            let stream = dial_tcp(hop_host, *hop_port, &display).await?;
            let (mut session, note) = handshake(stream, hop_host, *hop_port, hop_host)
                .await
                .map_err(|e| format!("{}: {}", display, e))?;
            authenticate(&mut session, hop_user, &hop_password, hop_key.as_deref(), hop_key_passphrase.as_deref(), use_agent, Some(&leg)).await?;
            notes.extend(note);
            sessions.push(session);
        } else {
            let through = sessions.last().unwrap();
            let channel = through
                .channel_open_direct_tcpip(hop_host, *hop_port as u32, "127.0.0.1", 0)
                .await
                .map_err(|e| format!("The jump host refused the tunnel to {}:{} ({}).", hop_host, hop_port, e))?;
            let (mut session, note) = handshake(channel.into_stream(), hop_host, *hop_port, hop_host)
                .await
                .map_err(|e| format!("{}: {}", display, e))?;
            authenticate(&mut session, hop_user, &hop_password, hop_key.as_deref(), hop_key_passphrase.as_deref(), use_agent, Some(&leg)).await?;
            notes.extend(note);
            sessions.push(session);
        }
    }
    let through = sessions.last().unwrap();
    let channel = through
        .channel_open_direct_tcpip(&profile.host, port as u32, "127.0.0.1", 0)
        .await
        .map_err(|e| format!("The jump host refused the tunnel to {}:{} ({}).", profile.host, port, e))?;
    let (mut session, trust_note) = handshake(channel.into_stream(), &profile.host, port, &profile.host).await?;
    authenticate(&mut session, &user, password, key_path.as_deref(), key_passphrase, use_agent, None).await?;
    notes.extend(trust_note);
    let joined = notes.join(" ");
    Ok(SshConn {
        session,
        jumps: sessions,
        trust_note: if joined.is_empty() { None } else { Some(joined) },
    })
}

async fn dial_tcp(host: &str, port: u16, display: &str) -> Result<tokio::net::TcpStream, String> {
    let addr: SocketAddr = format!("{}:{}", host, port)
        .parse()
        .map_err(|_| format!("Could not resolve '{}'.", display))
        .or_else(|_| {
            format!("{}:{}", host, port)
                .to_socket_addrs()
                .map_err(|_| format!("Could not resolve '{}'.", display))?
                .next()
                .ok_or_else(|| format!("Could not resolve '{}'.", display))
        })?;
    match tokio::time::timeout(CONNECT_TIMEOUT, tokio::net::TcpStream::connect(addr)).await {
        Err(_) => Err(format!("Could not reach {}:{} (timed out).", display, port)),
        Ok(Err(e)) => Err(format!("Could not reach {}:{} ({}).", display, port, e)),
        Ok(Ok(stream)) => Ok(stream),
    }
}

async fn handshake<S>(
    stream: S,
    host: &str,
    port: u16,
    display: &str,
) -> Result<(Handle<TrustHandler>, Option<String>), String>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let mut config = client::Config::default();
    config.inactivity_timeout = Some(Duration::from_secs(120));
    let note = Arc::new(std::sync::Mutex::new(None));
    let handler = TrustHandler { host: host.to_string(), port, note: Arc::clone(&note) };
    let session = match tokio::time::timeout(CONNECT_TIMEOUT, client::connect_stream(Arc::new(config), stream, handler)).await {
        Err(_) => return Err(format!("Could not reach {}:{} (timed out).", display, port)),
        Ok(Err(e)) => {
            if let Some(n) = note.lock().unwrap().clone() {
                return Err(n);
            }
            return Err(format!("Could not reach {}:{} ({}).", display, port, e));
        }
        Ok(Ok(session)) => session,
    };
    let trust_note = note.lock().unwrap().clone();
    Ok((session, trust_note))
}

/// Run the full auth order on one leg. `leg` names a jump leg in errors;
/// None keeps the direct-login wording.
async fn authenticate(
    session: &mut Handle<TrustHandler>,
    user: &str,
    password: &str,
    key_path: Option<&str>,
    key_passphrase: Option<&str>,
    use_agent: bool,
    leg: Option<&str>,
) -> Result<(), String> {
    let mut errors: Vec<String> = Vec::new();
    let mut authed = false;
    // 1) Explicit private-key file.
    if let Some(key_path) = key_path.filter(|s| !s.trim().is_empty()) {
        match load_key_expanded(key_path, key_passphrase) {
            Ok(key) => {
                let hash_alg = if key.algorithm().is_rsa() {
                    session.best_supported_rsa_hash().await.ok().flatten().flatten()
                } else {
                    None
                };
                match session.authenticate_publickey(user, PrivateKeyWithHashAlg::new(Arc::new(key), hash_alg)).await {
                    Ok(r) if r.success() => authed = true,
                    Ok(r) => errors.push(format!("key file refused ({:?})", r)),
                    Err(e) => errors.push(format!("key file failed ({})", e)),
                }
            }
            Err(e) => errors.push(e),
        }
    }
    // 1b) SSH agent (when the profile allows it).
    if !authed && use_agent {
        match crate::agent::try_agent_auth(session, user).await {
            Ok(Some(true)) => authed = true,
            Ok(Some(false)) => errors.push("agent keys refused".to_string()),
            Ok(None) => {}
            Err(e) => errors.push(e),
        }
    }
    // 2) Password.
    if !authed && !password.is_empty() {
        match session.authenticate_password(user, password).await {
            Ok(r) if r.success() => authed = true,
            Ok(_) => errors.push("password refused".to_string()),
            Err(e) => errors.push(format!("password failed ({})", e)),
        }
    }
    // 3) Keyboard-interactive, answering prompts with the password.
    if !authed && !password.is_empty() {
        match keyboard_interactive_password(session, user, password).await {
            Ok(true) => authed = true,
            Ok(false) => errors.push("keyboard-interactive refused".to_string()),
            Err(e) => errors.push(e),
        }
    }
    if !authed {
        let detail = if errors.is_empty() {
            "no usable credential".to_string()
        } else {
            errors.join("; ")
        };
        return Err(match leg {
            Some(leg) => format!("Login failed for '{}' on {} ({}).", user, leg, detail),
            None => format!("Login failed for '{}' ({}).", user, detail),
        });
    }
    Ok(())
}

async fn open_sftp(session: &Handle<TrustHandler>) -> Result<SftpSession, String> {
    let channel = session.channel_open_session().await.map_err(|e| format!("Could not open a session: {}", e))?;
    channel.request_subsystem(true, "sftp").await.map_err(|e| format!("Server refused the SFTP subsystem: {}", e))?;
    SftpSession::new(channel.into_stream()).await.map_err(|e| format!("Could not start SFTP: {}", e))
}

fn whoami_fallback() -> String {
    std::env::var("USER").or_else(|_| std::env::var("USERNAME")).unwrap_or_else(|_| "anonymous".to_string())
}

fn load_key_expanded(path: &str, passphrase: Option<&str>) -> Result<russh::keys::PrivateKey, String> {
    let expanded = if let Some(rest) = path.strip_prefix("~/").or_else(|| path.strip_prefix("~\\")) {
        match dirs::home_dir() {
            Some(h) => h.join(rest),
            None => return Err("Could not resolve '~' for the key file.".to_string()),
        }
    } else {
        PathBuf::from(path)
    };
    russh::keys::load_secret_key(&expanded, passphrase)
        .map_err(|e| format!("Could not read the key file '{}': {}", expanded.display(), e))
}

async fn keyboard_interactive_password(
    session: &mut Handle<TrustHandler>,
    user: &str,
    password: &str,
) -> Result<bool, String> {
    use russh::client::KeyboardInteractiveAuthResponse;
    let mut response = session
        .authenticate_keyboard_interactive_start(user, None)
        .await
        .map_err(|e| format!("keyboard-interactive failed ({})", e))?;
    for _ in 0..5 {
        match response {
            KeyboardInteractiveAuthResponse::Success => return Ok(true),
            KeyboardInteractiveAuthResponse::Failure { .. } => return Ok(false),
            KeyboardInteractiveAuthResponse::InfoRequest { ref prompts, .. } => {
                let answers = prompts.iter().map(|_| password.to_string()).collect();
                response = session
                    .authenticate_keyboard_interactive_respond(answers)
                    .await
                    .map_err(|e| format!("keyboard-interactive failed ({})", e))?;
            }
        }
    }
    Err("keyboard-interactive asked too many questions".to_string())
}

pub fn test_connection(
    profile: &crate::remote::ServerProfile,
    password: &str,
    key_passphrase: Option<&str>,
    jump_passwords: &[Option<String>],
    jump_key_passphrases: &[Option<String>],
) -> Result<String, String> {
    crate::remote::validate_profile(profile)?;
    let conn = block_on(connect_async(profile, password, key_passphrase, jump_passwords, jump_key_passphrases))?;
    let home: String = block_on(conn.sftp.canonicalize("."))
        .map(|s| s.to_string())
        .unwrap_or_else(|_| "/".to_string());
    let mut msg = format!("Connected to {} (at {}).", profile.host, home);
    if let Some(n) = conn.ssh.trust_note.clone() {
        msg.push_str(&format!(" {}", n));
    }
    block_on(conn.ssh.disconnect());
    Ok(msg)
}

// ---------------- ops (same surface as FTP) ----------------

fn entry_from_name(server_id: &str, dir: &str, name: &str, meta: &FileMeta) -> RemoteEntry {
    let clean = format!("sftp://{}/{}", server_id, format!("{}/{}", dir.trim_end_matches('/'), name).trim_start_matches('/'));
    RemoteEntry {
        name: name.to_string(),
        path: clean,
        is_dir: meta.is_dir,
        is_symlink: meta.is_symlink,
        size: meta.size,
        modified_ms: meta.modified_ms,
        extension: (!meta.is_dir)
            .then(|| name.rsplit('.').next().filter(|_| name.contains('.')).map(|s| s.to_lowercase()))
            .flatten(),
        version_id: None,
    }
}

struct FileMeta {
    is_dir: bool,
    is_symlink: bool,
    size: Option<u64>,
    modified_ms: Option<i128>,
}

fn sftp_error(op: &str, path: &str, e: russh_sftp::client::error::Error) -> String {
    format!("Could not {} '{}': {}", op, path, e)
}

pub fn list_sftp(server_id: &str, dir: &str, password: &str, key_passphrase: Option<&str>) -> Result<Vec<RemoteEntry>, String> {
    crate::remote::check_remote_path(dir)?;
    let profile = crate::remote::find_server(server_id)?;
    let conn = block_on(connect_async(&profile, password, key_passphrase, &[], &[]))?;
    let result = block_on(list_inner(&conn.sftp, server_id, dir));
    block_on(conn.ssh.disconnect());
    result
}

async fn list_inner(sftp: &SftpSession, server_id: &str, dir: &str) -> Result<Vec<RemoteEntry>, String> {
    let mut out = Vec::new();
    for entry in sftp.read_dir(dir).await.map_err(|e| sftp_error("list", dir, e))? {
        let name = entry.file_name().to_string();
        if name == "." || name == ".." {
            continue;
        }
        let meta = entry.metadata();
        out.push(entry_from_name(
            server_id,
            dir,
            &name,
            &FileMeta {
                is_dir: meta.is_dir(),
                is_symlink: meta.is_symlink(),
                size: Some(meta.len()),
                modified_ms: meta.modified().ok().and_then(|t| {
                    t.duration_since(UNIX_EPOCH).ok().map(|d| d.as_millis() as i128)
                }),
            },
        ));
    }
    out.sort_by(|a, b| (!a.is_dir, a.name.to_lowercase()).cmp(&(!b.is_dir, b.name.to_lowercase())));
    Ok(out)
}

pub fn mkdir_sftp(server_id: &str, path: &str, password: &str, key_passphrase: Option<&str>) -> Result<(), String> {
    crate::remote::check_remote_path(path)?;
    let profile = crate::remote::find_server(server_id)?;
    let conn = block_on(connect_async(&profile, password, key_passphrase, &[], &[]))?;
    let result = block_on(conn.sftp.create_dir(path))
        .map(|_| ())
        .map_err(|e| sftp_error("create", path, e));
    block_on(conn.ssh.disconnect());
    result
}

pub fn delete_sftp(server_id: &str, path: &str, is_dir: bool, password: &str, key_passphrase: Option<&str>) -> Result<(), String> {
    crate::remote::check_remote_path(path)?;
    if path == "/" {
        return Err("The server’s root folder can’t be deleted.".to_string());
    }
    let profile = crate::remote::find_server(server_id)?;
    let conn = block_on(connect_async(&profile, password, key_passphrase, &[], &[]))?;
    let fut = async {
        if is_dir {
            conn.sftp.remove_dir(path).await
        } else {
            conn.sftp.remove_file(path).await
        }
    };
    let result = block_on(fut).map(|_| ()).map_err(|e| sftp_error("delete", path, e));
    block_on(conn.ssh.disconnect());
    result
}

pub fn rename_sftp(server_id: &str, from: &str, to_name: &str, password: &str, key_passphrase: Option<&str>) -> Result<(), String> {
    crate::remote::check_remote_path(from)?;
    if to_name.is_empty() || to_name.contains(['/', '\0', '\r', '\n']) || to_name == "." || to_name == ".." {
        return Err("That name isn’t valid.".to_string());
    }
    if from == "/" {
        return Err("The server’s root folder can’t be renamed.".to_string());
    }
    let parent = from.rsplit_once('/').map(|(p, _)| if p.is_empty() { "/" } else { p }).unwrap_or("/");
    let to = format!("{}/{}", parent.trim_end_matches('/'), to_name);
    let profile = crate::remote::find_server(server_id)?;
    let conn = block_on(connect_async(&profile, password, key_passphrase, &[], &[]))?;
    // NB3 fix (judge): never overwrite on the server without a decision —
    // refuse when the target name already exists (case-only self-rename ok).
    if to != from && block_on(conn.sftp.symlink_metadata(&to)).is_ok() {
        block_on(conn.ssh.disconnect());
        return Err(format!("“{}” already exists there. Nothing was changed.", to_name));
    }
    let result = block_on(conn.sftp.rename(from, &to))
        .map(|_| ())
        .map_err(|e| sftp_error("rename", from, e));
    block_on(conn.ssh.disconnect());
    result
}

pub fn move_sftp(server_id: &str, from: &str, dest_dir: &str, password: &str, key_passphrase: Option<&str>) -> Result<String, String> {
    crate::remote::check_remote_path(from)?;
    crate::remote::check_remote_path(dest_dir)?;
    let name = from.rsplit('/').next().filter(|s| !s.is_empty()).ok_or_else(|| "That path isn’t valid.".to_string())?;
    let to = format!("{}/{}", dest_dir.trim_end_matches('/'), name);
    if to == from {
        return Ok(format!("sftp://{}/{}", server_id, to.trim_start_matches('/')));
    }
    let profile = crate::remote::find_server(server_id)?;
    let conn = block_on(connect_async(&profile, password, key_passphrase, &[], &[]))?;
    // NB3 fix: refuse moving onto an existing remote item without a decision.
    if block_on(conn.sftp.symlink_metadata(&to)).is_ok() {
        block_on(conn.ssh.disconnect());
        return Err(format!("“{}” already exists at the destination. Nothing was moved.", name));
    }
    let result = block_on(conn.sftp.rename(from, &to))
        .map(|_| format!("sftp://{}/{}", server_id, to.trim_start_matches('/')))
        .map_err(|e| sftp_error("move", from, e));
    block_on(conn.ssh.disconnect());
    result
}

/// Download to an explicit destination (lazy-cache temp sibling).
pub fn download_to_sftp(server_id: &str, remote_path: &str, dest: &Path, password: &str, key_passphrase: Option<&str>) -> Result<(), String> {
    crate::remote::check_remote_path(remote_path)?;
    let profile = crate::remote::find_server(server_id)?;
    let conn = block_on(connect_async(&profile, password, key_passphrase, &[], &[]))?;
    let result = block_on(async {
        let mut remote = conn.sftp.open(remote_path).await.map_err(|e| sftp_error("download", remote_path, e))?;
        let mut out = tokio::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(dest)
            .await
            .map_err(|e| format!("Could not write '{}': {}", dest.display(), e))?;
        tokio::io::copy(&mut remote, &mut out).await.map_err(|e| format!("Could not download '{}': {}", remote_path, e))?;
        use tokio::io::AsyncWriteExt as _;
        out.shutdown().await.map_err(|e| format!("Could not download '{}': {}", remote_path, e))?;
        Ok::<(), String>(())
    });
    block_on(conn.ssh.disconnect());
    result
}

pub fn download_temp_sftp(server_id: &str, remote_path: &str, password: &str, key_passphrase: Option<&str>) -> Result<String, String> {
    crate::remote::check_remote_path(remote_path)?;
    let profile = crate::remote::find_server(server_id)?;
    let name = remote_path.rsplit('/').next().filter(|s| !s.is_empty()).ok_or_else(|| "That path isn’t valid.".to_string())?;
    let conn = block_on(connect_async(&profile, password, key_passphrase, &[], &[]))?;
    let result = block_on(download_one(&conn.sftp, remote_path, None, name));
    block_on(conn.ssh.disconnect());
    result
}

async fn download_one(sftp: &SftpSession, remote_path: &str, dest_dir: Option<&Path>, name: &str) -> Result<String, String> {
    use tokio::io::AsyncWriteExt;
    let dest = match dest_dir {
        Some(dir) => dir.join(crate::remote::sanitize_local_name(name)),
        None => {
            let nanos = std::time::SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
            let dir = std::env::temp_dir().join(format!("superfiles-remote-{}-{}", std::process::id(), nanos));
            tokio::fs::create_dir_all(&dir).await.map_err(|e| format!("Could not stage the download: {}", e))?;
            dir.join(crate::remote::sanitize_local_name(name))
        }
    };
    if dest_dir.is_some() && dest.exists() {
        // NB3 fix: never truncate an existing local file on download without a decision.
        if dest.is_file() {
            return Err(format!("“{}” already exists there. Nothing was overwritten.", name));
        }
    }
    let mut remote = sftp.open(remote_path).await.map_err(|e| sftp_error("download", remote_path, e))?;
    let mut out = tokio::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&dest)
        .await
        .map_err(|e| format!("Could not write '{}' (it may already exist): {}", dest.display(), e))?;
    tokio::io::copy(&mut remote, &mut out).await.map_err(|e| format!("Could not download '{}': {}", remote_path, e))?;
    out.shutdown().await.map_err(|e| format!("Could not download '{}': {}", remote_path, e))?;
    Ok(dest.to_string_lossy().into_owned())
}

pub fn download_into_sftp(
    server_id: &str,
    remote_paths: &[String],
    dest_dir: &Path,
    password: &str,
    key_passphrase: Option<&str>,
) -> Result<Vec<String>, String> {
    let meta = fs::symlink_metadata(dest_dir).map_err(|_| format!("'{}' is not a folder.", dest_dir.display()))?;
    if !meta.is_dir() {
        return Err(format!("'{}' is not a folder.", dest_dir.display()));
    }
    let profile = crate::remote::find_server(server_id)?;
    let conn = block_on(connect_async(&profile, password, key_passphrase, &[], &[]))?;
    let result = block_on(download_many(&conn.sftp, remote_paths, dest_dir));
    block_on(conn.ssh.disconnect());
    result
}

async fn download_many(sftp: &SftpSession, remote_paths: &[String], dest_dir: &Path) -> Result<Vec<String>, String> {
    let mut landed = Vec::new();
    for remote in remote_paths {
        crate::remote::check_remote_path(remote)?;
        let name = remote.rsplit('/').next().filter(|s| !s.is_empty()).ok_or_else(|| "That path isn’t valid.".to_string())?;
        let meta = sftp.symlink_metadata(remote).await.map_err(|e| sftp_error("download", remote, e))?;
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.file_type().is_dir() {
            let dir = dest_dir.join(crate::remote::sanitize_local_name(name));
            tokio::fs::create_dir_all(&dir).await.map_err(|e| format!("Could not create '{}': {}", dir.display(), e))?;
            download_tree(sftp, remote, &dir).await?;
            landed.push(dir.to_string_lossy().into_owned());
        } else {
            landed.push(download_one(sftp, remote, Some(dest_dir), name).await?);
        }
    }
    Ok(landed)
}

async fn download_tree(sftp: &SftpSession, remote_dir: &str, local_dir: &Path) -> Result<(), String> {
    for entry in sftp.read_dir(remote_dir).await.map_err(|e| sftp_error("list", remote_dir, e))? {
        let name = entry.file_name().to_string();
        if name == "." || name == ".." {
            continue;
        }
        let meta = entry.metadata();
        if meta.is_symlink() {
            continue;
        }
        let remote_child = format!("{}/{}", remote_dir.trim_end_matches('/'), name);
        if meta.is_dir() {
            let local_child = local_dir.join(crate::remote::sanitize_local_name(&name));
            tokio::fs::create_dir_all(&local_child).await.map_err(|e| format!("Could not create '{}': {}", local_child.display(), e))?;
            Box::pin(download_tree(sftp, &remote_child, &local_child)).await?;
        } else {
            download_one(sftp, &remote_child, Some(local_dir), &name).await?;
        }
    }
    Ok(())
}

pub fn upload_into_sftp(
    server_id: &str,
    local_paths: &[PathBuf],
    dest_dir: &str,
    password: &str,
    key_passphrase: Option<&str>,
) -> Result<Vec<String>, String> {
    upload_into_sftp_inner(server_id, local_paths, dest_dir, password, key_passphrase, false)
}

/// Internal save-back path may overwrite its OWN staged remote file
/// (hash-guarded by remote_edit); user uploads must never overwrite (NB3).
pub(crate) fn upload_into_sftp_force(
    server_id: &str,
    local_paths: &[PathBuf],
    dest_dir: &str,
    password: &str,
    key_passphrase: Option<&str>,
) -> Result<Vec<String>, String> {
    upload_into_sftp_inner(server_id, local_paths, dest_dir, password, key_passphrase, true)
}

fn upload_into_sftp_inner(
    server_id: &str,
    local_paths: &[PathBuf],
    dest_dir: &str,
    password: &str,
    key_passphrase: Option<&str>,
    overwrite: bool,
) -> Result<Vec<String>, String> {
    crate::remote::check_remote_path(dest_dir)?;
    let profile = crate::remote::find_server(server_id)?;
    let conn = block_on(connect_async(&profile, password, key_passphrase, &[], &[]))?;
    let result = block_on(upload_many(&conn.sftp, server_id, local_paths, dest_dir, overwrite));
    block_on(conn.ssh.disconnect());
    result
}

async fn upload_many(sftp: &SftpSession, server_id: &str, local_paths: &[PathBuf], dest_dir: &str, overwrite: bool) -> Result<Vec<String>, String> {
    let mut landed = Vec::new();
    for local in local_paths {
        let meta = fs::symlink_metadata(local).map_err(|_| format!("'{}' does not exist.", local.display()))?;
        if meta.file_type().is_symlink() {
            continue;
        }
        let name = local.file_name().and_then(|s| s.to_str()).ok_or_else(|| format!("'{}' has no usable name.", local.display()))?;
        let remote = format!("{}/{}", dest_dir.trim_end_matches('/'), name);
        if meta.is_dir() {
            let _ = sftp.create_dir(&remote).await;
            upload_tree(sftp, local, &remote, overwrite).await?;
        } else if meta.is_file() {
            upload_one(sftp, local, &remote, overwrite).await?;
        }
        landed.push(format!("sftp://{}/{}", server_id, remote.trim_start_matches('/')));
    }
    Ok(landed)
}

async fn upload_one(sftp: &SftpSession, local: &Path, remote: &str, overwrite: bool) -> Result<(), String> {
    use russh_sftp::protocol::OpenFlags;
    // NB3 fix: refuse uploading onto an existing remote file without a decision
    // (upload paths pass overwrite=false; save-back passes true for its own file).
    if !overwrite && sftp.symlink_metadata(remote).await.is_ok() {
        return Err(format!("“{}” already exists on the server. Nothing was overwritten.", remote.rsplit('/').next().unwrap_or(remote)));
    }
    let mut input = tokio::fs::File::open(local).await.map_err(|e| format!("Could not read '{}': {}", local.display(), e))?;
    let flags = if overwrite {
        OpenFlags::CREATE | OpenFlags::TRUNCATE | OpenFlags::WRITE
    } else {
        OpenFlags::CREATE | OpenFlags::EXCLUDE | OpenFlags::WRITE
    };
    let mut out = sftp
        .open_with_flags(remote, flags)
        .await
        .map_err(|e| sftp_error("upload", remote, e))?;
    tokio::io::copy(&mut input, &mut out).await.map_err(|e| format!("Could not upload '{}': {}", local.display(), e))?;
    use tokio::io::AsyncWriteExt;
    out.shutdown().await.map_err(|e| format!("Could not upload '{}': {}", local.display(), e))?;
    Ok(())
}

async fn upload_tree(sftp: &SftpSession, local_dir: &Path, remote_dir: &str, overwrite: bool) -> Result<(), String> {
    let mut rd = tokio::fs::read_dir(local_dir).await.map_err(|e| format!("Could not read '{}': {}", local_dir.display(), e))?;
    while let Some(entry) = rd.next_entry().await.map_err(|e| format!("Could not read '{}': {}", local_dir.display(), e))? {
        let meta = fs::symlink_metadata(entry.path()).map_err(|e| format!("Could not read '{}': {}", entry.path().display(), e))?;
        if meta.file_type().is_symlink() {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(|s| s.to_string()) else { continue };
        let remote = format!("{}/{}", remote_dir.trim_end_matches('/'), name);
        if meta.is_dir() {
            let _ = sftp.create_dir(&remote).await;
            Box::pin(upload_tree(sftp, &entry.path(), &remote, overwrite)).await?;
        } else if meta.is_file() {
            upload_one(sftp, &entry.path(), &remote, overwrite).await?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use russh::server::{self, Auth, ChannelOpenHandle, Msg, Response, Session, VerifiedPublicKey};
    use russh::{Channel, ChannelId, MethodKind, MethodSet};
    use russh_sftp::protocol::{
        Attrs, Data, File, FileAttributes, Handle, Name, OpenFlags, SftpHandle, SftpString, Status,
        StatusCode,
    };
    use russh_sftp::server::Handler as SftpHandler;
    use std::collections::{HashMap, VecDeque};
    use std::io::{Read, Seek, SeekFrom, Write};
    use std::sync::Mutex;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    // ---------------- toy SFTP filesystem ----------------

    struct ToyFs {
        root: PathBuf,
        next_handle: u64,
        files: HashMap<u64, std::fs::File>,
        dirs: HashMap<u64, Option<VecDeque<File>>>,
    }

    impl ToyFs {
        fn new(root: PathBuf) -> Self {
            Self { root, next_handle: 1, files: HashMap::new(), dirs: HashMap::new() }
        }

        fn resolve(&self, path: &SftpString) -> Result<PathBuf, StatusCode> {
            let mut out = self.root.clone();
            for comp in path.split('/') {
                match comp {
                    "" | "." => {}
                    ".." => return Err(StatusCode::PermissionDenied),
                    name => out.push(name),
                }
            }
            Ok(out)
        }

        fn encode(&mut self, kind: u8) -> (SftpHandle, u64) {
            let n = self.next_handle;
            self.next_handle += 1;
            let mut raw = vec![kind];
            raw.extend_from_slice(&n.to_le_bytes());
            (SftpHandle::from(&raw), n)
        }

        fn decode(handle: &SftpHandle) -> Result<(u8, u64), StatusCode> {
            let b = handle.as_bytes();
            if b.len() != 9 || (b[0] != b'f' && b[0] != b'd') {
                return Err(StatusCode::Failure);
            }
            let mut id = [0u8; 8];
            id.copy_from_slice(&b[1..9]);
            Ok((b[0], u64::from_le_bytes(id)))
        }

        fn ok(id: u32) -> Status {
            Status { id, status_code: StatusCode::Ok, error_message: String::new(), language_tag: String::new() }
        }

        fn io_status(e: std::io::Error) -> StatusCode {
            match e.kind() {
                std::io::ErrorKind::NotFound => StatusCode::NoSuchFile,
                std::io::ErrorKind::PermissionDenied => StatusCode::PermissionDenied,
                _ => StatusCode::Failure,
            }
        }

        fn attrs_of(path: &Path, symlink: bool) -> Result<FileAttributes, StatusCode> {
            let meta = if symlink { fs::symlink_metadata(path) } else { fs::metadata(path) }.map_err(Self::io_status)?;
            Ok(FileAttributes::from(&meta))
        }
    }

    impl SftpHandler for ToyFs {
        type Error = StatusCode;

        fn unimplemented(&self) -> StatusCode {
            StatusCode::OpUnsupported
        }

        async fn open(
            &mut self,
            id: u32,
            filename: SftpString,
            pflags: OpenFlags,
            _attrs: FileAttributes,
        ) -> Result<Handle, StatusCode> {
            let path = self.resolve(&filename)?;
            let file = std::fs::OpenOptions::from(pflags).open(&path).map_err(Self::io_status)?;
            let (handle, n) = self.encode(b'f');
            self.files.insert(n, file);
            Ok(Handle { id, handle })
        }

        async fn close(&mut self, id: u32, handle: SftpHandle) -> Result<Status, StatusCode> {
            let (kind, n) = Self::decode(&handle)?;
            if kind == b'f' {
                self.files.remove(&n);
            } else {
                self.dirs.remove(&n);
            }
            Ok(Self::ok(id))
        }

        async fn read(
            &mut self,
            id: u32,
            handle: SftpHandle,
            offset: u64,
            len: u32,
        ) -> Result<Data, StatusCode> {
            let (kind, n) = Self::decode(&handle)?;
            if kind != b'f' {
                return Err(StatusCode::Failure);
            }
            let file = self.files.get_mut(&n).ok_or(StatusCode::Failure)?;
            file.seek(SeekFrom::Start(offset)).map_err(|_| StatusCode::Failure)?;
            let mut buf = vec![0u8; len.min(256 * 1024) as usize];
            let n = file.read(&mut buf).map_err(|_| StatusCode::Failure)?;
            if n == 0 {
                return Err(StatusCode::Eof);
            }
            buf.truncate(n);
            Ok(Data { id, data: buf })
        }

        async fn write(
            &mut self,
            id: u32,
            handle: SftpHandle,
            offset: u64,
            data: Vec<u8>,
        ) -> Result<Status, StatusCode> {
            let (kind, n) = Self::decode(&handle)?;
            if kind != b'f' {
                return Err(StatusCode::Failure);
            }
            let file = self.files.get_mut(&n).ok_or(StatusCode::Failure)?;
            file.seek(SeekFrom::Start(offset)).map_err(|_| StatusCode::Failure)?;
            file.write_all(&data).map_err(|_| StatusCode::Failure)?;
            file.flush().map_err(|_| StatusCode::Failure)?;
            Ok(Self::ok(id))
        }

        async fn stat(&mut self, id: u32, path: SftpString) -> Result<Attrs, StatusCode> {
            let resolved = self.resolve(&path)?;
            Ok(Attrs { id, attrs: Self::attrs_of(&resolved, false)? })
        }

        async fn lstat(&mut self, id: u32, path: SftpString) -> Result<Attrs, StatusCode> {
            let resolved = self.resolve(&path)?;
            Ok(Attrs { id, attrs: Self::attrs_of(&resolved, true)? })
        }

        async fn fstat(&mut self, id: u32, handle: SftpHandle) -> Result<Attrs, StatusCode> {
            let (kind, n) = Self::decode(&handle)?;
            if kind != b'f' {
                return Err(StatusCode::Failure);
            }
            let meta = self.files.get(&n).ok_or(StatusCode::Failure)?.metadata().map_err(Self::io_status)?;
            Ok(Attrs { id, attrs: FileAttributes::from(&meta) })
        }

        async fn setstat(&mut self, id: u32, _path: SftpString, _attrs: FileAttributes) -> Result<Status, StatusCode> {
            Ok(Self::ok(id))
        }

        async fn fsetstat(&mut self, id: u32, _handle: SftpHandle, _attrs: FileAttributes) -> Result<Status, StatusCode> {
            Ok(Self::ok(id))
        }

        async fn opendir(&mut self, id: u32, path: SftpString) -> Result<Handle, StatusCode> {
            let resolved = self.resolve(&path)?;
            let mut entries: VecDeque<File> =
                vec![File::dummy("."), File::dummy("..")].into_iter().collect();
            for entry in fs::read_dir(&resolved).map_err(Self::io_status)? {
                let entry = entry.map_err(|_| StatusCode::Failure)?;
                let name = entry.file_name().to_string_lossy().into_owned();
                let attrs = Self::attrs_of(&entry.path(), true)?;
                entries.push_back(File::new(name, attrs));
            }
            let mut rest: Vec<File> = entries.drain(2..).collect();
            rest.sort_by(|a, b| a.filename.cmp(&b.filename));
            entries.extend(rest);
            let (handle, n) = self.encode(b'd');
            self.dirs.insert(n, Some(entries));
            Ok(Handle { id, handle })
        }

        async fn readdir(&mut self, id: u32, handle: SftpHandle) -> Result<Name, StatusCode> {
            let (kind, n) = Self::decode(&handle)?;
            if kind != b'd' {
                return Err(StatusCode::Failure);
            }
            match self.dirs.get_mut(&n).and_then(|slot| slot.take()) {
                Some(entries) => Ok(Name { id, files: entries.into() }),
                None => Err(StatusCode::Eof),
            }
        }

        async fn remove(&mut self, id: u32, filename: SftpString) -> Result<Status, StatusCode> {
            let resolved = self.resolve(&filename)?;
            fs::remove_file(&resolved).map_err(Self::io_status)?;
            Ok(Self::ok(id))
        }

        async fn mkdir(&mut self, id: u32, path: SftpString, _attrs: FileAttributes) -> Result<Status, StatusCode> {
            let resolved = self.resolve(&path)?;
            fs::create_dir(&resolved).map_err(Self::io_status)?;
            Ok(Self::ok(id))
        }

        async fn rmdir(&mut self, id: u32, path: SftpString) -> Result<Status, StatusCode> {
            let resolved = self.resolve(&path)?;
            fs::remove_dir(&resolved).map_err(Self::io_status)?;
            Ok(Self::ok(id))
        }

        async fn rename(&mut self, id: u32, oldpath: SftpString, newpath: SftpString) -> Result<Status, StatusCode> {
            let from = self.resolve(&oldpath)?;
            let to = self.resolve(&newpath)?;
            fs::rename(&from, &to).map_err(Self::io_status)?;
            Ok(Self::ok(id))
        }

        async fn realpath(&mut self, id: u32, path: SftpString) -> Result<Name, StatusCode> {
            let mut parts: Vec<&str> = Vec::new();
            for comp in path.split('/') {
                match comp {
                    "" | "." => {}
                    ".." => {
                        parts.pop();
                    }
                    name => parts.push(name),
                }
            }
            Ok(Name { id, files: vec![File::dummy(format!("/{}", parts.join("/")))] })
        }
    }

    // ---------------- toy SSH server ----------------

    #[derive(Clone)]
    struct ToyAuth {
        password: String,
        allow_password: bool,
        allow_kbd: bool,
        pubkey: Option<ssh_key::PublicKey>,
    }

    fn std_auth() -> ToyAuth {
        ToyAuth { password: "secret".to_string(), allow_password: true, allow_kbd: false, pubkey: None }
    }

    struct ShellState {
        channel: Option<Channel<Msg>>,
        buf: Vec<u8>,
    }

    struct ToySsh {
        auth: ToyAuth,
        root: PathBuf,
        sftp_in: Option<tokio::io::WriteHalf<tokio::io::DuplexStream>>,
        open: Arc<Mutex<HashMap<ChannelId, Channel<Msg>>>>,
        shells: Arc<Mutex<HashMap<ChannelId, ShellState>>>,
        forwards: Arc<Mutex<HashMap<ChannelId, Arc<tokio::sync::Mutex<tokio::net::tcp::OwnedWriteHalf>>>>>,
    }

    impl server::Handler for ToySsh {
        type Error = russh::Error;

        async fn auth_password(&mut self, _user: &str, password: &str) -> Result<Auth, Self::Error> {
            if self.auth.allow_password && password == self.auth.password {
                Ok(Auth::Accept)
            } else {
                Ok(Auth::reject())
            }
        }

        async fn auth_publickey(
            &mut self,
            _user: &str,
            key: VerifiedPublicKey<'_>,
        ) -> Result<Auth, Self::Error> {
            let ok = self
                .auth
                .pubkey
                .as_ref()
                .is_some_and(|expected| expected.key_data() == key.public_key.key_data());
            Ok(if ok { Auth::Accept } else { Auth::reject() })
        }

        async fn auth_keyboard_interactive<'a>(
            &'a mut self,
            _user: &str,
            _submethods: &str,
            response: Option<Response<'a>>,
        ) -> Result<Auth, Self::Error> {
            if !self.auth.allow_kbd {
                return Ok(Auth::reject());
            }
            match response {
                None => Ok(Auth::Partial {
                    name: "toy".into(),
                    instructions: "Password please.".into(),
                    prompts: vec![("Password: ".into(), false)].into(),
                }),
                Some(mut answers) => {
                    let answer = answers.next().map(|b| b.to_vec()).unwrap_or_default();
                    if answer == self.auth.password.as_bytes() {
                        Ok(Auth::Accept)
                    } else {
                        Ok(Auth::reject())
                    }
                }
            }
        }

        async fn channel_open_session(
            &mut self,
            channel: Channel<Msg>,
            reply: ChannelOpenHandle,
            _session: &mut Session,
        ) -> Result<(), Self::Error> {
            self.open.lock().unwrap().insert(channel.id(), channel);
            reply.accept().await;
            Ok(())
        }

        async fn subsystem_request(
            &mut self,
            channel: ChannelId,
            name: &str,
            session: &mut Session,
        ) -> Result<(), Self::Error> {
            if name != "sftp" {
                let _ = session.channel_failure(channel);
                return Ok(());
            }
            let (sftp_end, pump_end) = tokio::io::duplex(512 * 1024);
            let (pump_read, pump_write) = tokio::io::split(pump_end);
            self.sftp_in = Some(pump_write);
            tokio::spawn(russh_sftp::server::run(sftp_end, ToyFs::new(self.root.clone())));
            if let Some(ch) = self.open.lock().unwrap().remove(&channel) {
                tokio::spawn(async move {
                    let mut rd = pump_read;
                    let mut buf = vec![0u8; 64 * 1024];
                    loop {
                        match rd.read(&mut buf).await {
                            Ok(0) | Err(_) => break,
                            Ok(n) => {
                                if ch.data_bytes(buf[..n].to_vec()).await.is_err() {
                                    break;
                                }
                            }
                        }
                    }
                });
            }
            let _ = session.channel_success(channel);
            Ok(())
        }

        async fn data(
            &mut self,
            channel: ChannelId,
            data: &[u8],
            _session: &mut Session,
        ) -> Result<(), Self::Error> {
            let half = self.forwards.lock().unwrap().get(&channel).cloned();
            if let Some(half) = half {
                let _ = half.lock().await.write_all(data).await;
                return Ok(());
            }
            // Fake shell: answer every completed line, then re-prompt.
            let taken = {
                let mut shells = self.shells.lock().unwrap();
                match shells.get_mut(&channel) {
                    Some(state) => {
                        state.buf.extend_from_slice(data);
                        let mut lines = Vec::new();
                        while let Some(pos) = state.buf.iter().position(|&b| b == b'\n') {
                            lines.push(state.buf.drain(..=pos).collect::<Vec<u8>>());
                        }
                        Some((state.channel.take(), lines))
                    }
                    None => None,
                }
            };
            if let Some((ch, lines)) = taken {
                if let Some(ch) = ch {
                    for line in &lines {
                        let text = String::from_utf8_lossy(line);
                        let reply = format!("got: {}\ntoy-sh$ ", text.trim_end_matches(['\r', '\n']));
                        let _ = ch.data_bytes(reply.into_bytes()).await;
                    }
                    if let Some(state) = self.shells.lock().unwrap().get_mut(&channel) {
                        state.channel = Some(ch);
                    }
                } else {
                    // Channel momentarily busy: put the lines back for later.
                    if let Some(state) = self.shells.lock().unwrap().get_mut(&channel) {
                        let mut back = lines.concat();
                        back.extend_from_slice(&state.buf);
                        state.buf = back;
                    }
                }
                return Ok(());
            }
            if let Some(w) = self.sftp_in.as_mut() {
                let _ = w.write_all(data).await;
            }
            Ok(())
        }

        async fn pty_request(
            &mut self,
            channel: ChannelId,
            _term: &str,
            _col_width: u32,
            _row_height: u32,
            _pix_width: u32,
            _pix_height: u32,
            _modes: &[(russh::Pty, u32)],
            session: &mut Session,
        ) -> Result<(), Self::Error> {
            let _ = session.channel_success(channel);
            Ok(())
        }

        async fn shell_request(
            &mut self,
            channel: ChannelId,
            session: &mut Session,
        ) -> Result<(), Self::Error> {
            let _ = session.channel_success(channel);
            let ch = self.open.lock().unwrap().remove(&channel);
            if let Some(ch) = ch {
                let _ = ch.data_bytes(b"toy-sh ready\ntoy-sh$ ".to_vec()).await;
                self.shells.lock().unwrap().insert(channel, ShellState { channel: Some(ch), buf: Vec::new() });
            }
            Ok(())
        }

        async fn channel_open_direct_tcpip(
            &mut self,
            channel: Channel<Msg>,
            host_to_connect: &str,
            port_to_connect: u32,
            _originator_address: &str,
            _originator_port: u32,
            reply: ChannelOpenHandle,
            _session: &mut Session,
        ) -> Result<(), Self::Error> {
            let addr: Option<SocketAddr> =
                format!("{}:{}", host_to_connect, port_to_connect).parse().ok();
            let tcp = match addr {
                Some(a) => tokio::net::TcpStream::connect(a).await.ok(),
                None => None,
            };
            let Some(tcp) = tcp else {
                reply.reject(russh::ChannelOpenFailure::AdministrativelyProhibited).await;
                return Ok(());
            };
            reply.accept().await;
            let (mut rd, wr) = tcp.into_split();
            self.forwards.lock().unwrap().insert(channel.id(), Arc::new(tokio::sync::Mutex::new(wr)));
            tokio::spawn(async move {
                let mut buf = vec![0u8; 64 * 1024];
                loop {
                    match rd.read(&mut buf).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            if channel.data_bytes(buf[..n].to_vec()).await.is_err() {
                                break;
                            }
                        }
                    }
                }
            });
            Ok(())
        }
    }

    struct ToySftp {
        port: u16,
        root: PathBuf,
        task: Option<tokio::task::JoinHandle<()>>,
    }

    impl ToySftp {
        fn host_key() -> ssh_key::PrivateKey {
            use rand::SeedableRng;
            static KEY: OnceLock<ssh_key::PrivateKey> = OnceLock::new();
            KEY.get_or_init(|| {
                ssh_key::PrivateKey::random(
                    &mut rand::rngs::StdRng::seed_from_u64(next_key_seed()),
                    ssh_key::Algorithm::Ecdsa { curve: ssh_key::EcdsaCurve::NistP256 },
                )
                .unwrap()
            })
            .clone()
        }

        fn start(auth: ToyAuth) -> Self {
            ensure_test_trust_env();
            let root = std::env::temp_dir().join(format!(
                "superfiles-sftp-toy-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0),
            ));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(root.join("sub")).unwrap();
            fs::write(root.join("hello.txt"), b"hello sftp").unwrap();
            fs::write(root.join("sub").join("nested.txt"), b"nested bytes").unwrap();
            let mut methods = MethodSet::empty();
            methods.push(MethodKind::Password);
            methods.push(MethodKind::PublicKey);
            methods.push(MethodKind::KeyboardInteractive);
            let mut config = server::Config::default();
            config.keys = vec![Self::host_key()];
            config.methods = methods;
            config.auth_rejection_time = Duration::from_millis(1);
            config.auth_rejection_time_initial = Some(Duration::from_millis(1));
            let config = Arc::new(config);
            let listener = block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
            let port = listener.local_addr().unwrap().port();
            let serve_root = root.clone();
            let task = runtime().spawn(async move {
                loop {
                    let Ok((stream, _)) = listener.accept().await else { break };
                    let config = Arc::clone(&config);
                    let handler = ToySsh {
                        auth: auth.clone(),
                        root: serve_root.clone(),
                        sftp_in: None,
                        open: Arc::new(Mutex::new(HashMap::new())),
                        shells: Arc::new(Mutex::new(HashMap::new())),
                        forwards: Arc::new(Mutex::new(HashMap::new())),
                    };
                    tokio::spawn(async move {
                        let _ = server::run_stream(config, stream, handler).await;
                    });
                }
            });
            Self { port, root, task: Some(task) }
        }
    }

    impl Drop for ToySftp {
        fn drop(&mut self) {
            if let Some(task) = self.task.take() {
                task.abort();
            }
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn ensure_test_trust_env() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            let path = std::env::temp_dir().join(format!("superfiles-sftp-test-{}-known-hosts", std::process::id()));
            let _ = fs::remove_file(&path);
            std::env::set_var("SUPERFILES_TEST_KNOWN_HOSTS", &path);
        });
    }

    fn toy_profile(toy: &ToySftp, key_path: Option<String>) -> crate::remote::ServerProfile {
        crate::remote::ServerProfile {
            id: format!("test-sftp-{}-{}", std::process::id(), toy.port),
            name: "Toy SFTP".to_string(),
            host: "127.0.0.1".to_string(),
            user: Some("tester".to_string()),
            port: Some(toy.port),
            protection: "sftp".to_string(),
            path: Some("/".to_string()),
            kind: "sftp".to_string(),
            key_path,
            agent: true,
            jumps: Vec::new(),
        }
    }

    /// Deterministic but unique-per-call test key seeds (toy keys only).
    fn next_key_seed() -> u64 {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        0x9e3779b97f4a7c15u64.wrapping_add(COUNTER.fetch_add(1, Ordering::Relaxed) as u64)
    }

    fn gen_key() -> ssh_key::PrivateKey {
        use rand::SeedableRng;
        ssh_key::PrivateKey::random(
            &mut rand::rngs::StdRng::seed_from_u64(next_key_seed()),
            ssh_key::Algorithm::Ecdsa { curve: ssh_key::EcdsaCurve::NistP256 },
        )
        .unwrap()
    }

    #[test]
    fn password_login_lists_files() {
        let toy = ToySftp::start(std_auth());
        crate::remote::with_saved_profile(toy_profile(&toy, None), None, |saved| {
            let entries = list_sftp(&saved.id, "/", "secret", None).unwrap();
            let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
            assert_eq!(names, vec!["sub", "hello.txt"]);
            assert!(entries[0].is_dir);
            assert!(!entries[1].is_dir);
            assert_eq!(entries[1].size, Some(10));
            assert!(entries[0].modified_ms.is_some());
            assert_eq!(entries[1].path, format!("sftp://{}/hello.txt", saved.id));
            let sub = list_sftp(&saved.id, "/sub", "secret", None).unwrap();
            assert_eq!(sub.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), vec!["nested.txt"]);
        });
    }

    #[test]
    fn first_connect_reports_trust_note() {
        let toy = ToySftp::start(std_auth());
        crate::remote::with_saved_profile(toy_profile(&toy, None), None, |saved| {
            let msg = test_connection(saved, "secret", None, &[], &[]).unwrap();
            assert!(msg.contains("Connected to 127.0.0.1"), "got: {}", msg);
            assert!(msg.contains("New host key trusted"), "got: {}", msg);
        });
    }

    #[test]
    fn keyboard_interactive_login() {
        let toy = ToySftp::start(ToyAuth {
            password: "secret".to_string(),
            allow_password: false,
            allow_kbd: true,
            pubkey: None,
        });
        crate::remote::with_saved_profile(toy_profile(&toy, None), None, |saved| {
            let msg = test_connection(saved, "secret", None, &[], &[]).unwrap();
            assert!(msg.contains("Connected to 127.0.0.1"), "got: {}", msg);
        });
    }

    #[test]
    fn key_file_login() {
        let key = gen_key();
        let toy = ToySftp::start(ToyAuth {
            password: "secret".to_string(),
            allow_password: false,
            allow_kbd: false,
            pubkey: Some(key.public_key().clone()),
        });
        let key_file = std::env::temp_dir()
            .join(format!("superfiles-sftp-testkey-{}-{}", std::process::id(), toy.port));
        let pem = key.to_openssh(ssh_key::LineEnding::LF).unwrap();
        fs::write(&key_file, pem.as_bytes()).unwrap();
        crate::remote::with_saved_profile(
            toy_profile(&toy, Some(key_file.to_string_lossy().into_owned())),
            None,
            |saved| {
                let msg = test_connection(saved, "", None, &[], &[]).unwrap();
                assert!(msg.contains("Connected to 127.0.0.1"), "got: {}", msg);
            },
        );
        let _ = fs::remove_file(&key_file);
    }

    #[test]
    fn wrong_password_fails() {
        let toy = ToySftp::start(std_auth());
        crate::remote::with_saved_profile(toy_profile(&toy, None), None, |saved| {
            let err = list_sftp(&saved.id, "/", "nope", None).unwrap_err();
            assert!(err.contains("Login failed"), "got: {}", err);
        });
    }

    #[test]
    fn host_key_mismatch_is_refused() {
        let toy = ToySftp::start(std_auth());
        crate::remote::with_saved_profile(toy_profile(&toy, None), None, |saved| {
            let rogue = gen_key();
            let line =
                format!("[127.0.0.1]:{} {}\n", toy.port, rogue.public_key().to_openssh().unwrap());
            let kh = std::env::var("SUPERFILES_TEST_KNOWN_HOSTS").unwrap();
            let mut f = fs::OpenOptions::new().create(true).append(true).open(&kh).unwrap();
            f.write_all(line.as_bytes()).unwrap();
            drop(f);
            let err = test_connection(saved, "secret", None, &[], &[]).unwrap_err();
            assert!(err.contains("MISMATCH"), "got: {}", err);
        });
    }

    #[test]
    fn mkdir_rename_move_delete_roundtrip() {
        let toy = ToySftp::start(std_auth());
        crate::remote::with_saved_profile(toy_profile(&toy, None), None, |saved| {
            mkdir_sftp(&saved.id, "/newdir", "secret", None).unwrap();
            assert!(toy.root.join("newdir").is_dir());
            rename_sftp(&saved.id, "/hello.txt", "greet.txt", "secret", None).unwrap();
            assert!(toy.root.join("greet.txt").is_file());
            let landed = move_sftp(&saved.id, "/greet.txt", "/newdir", "secret", None).unwrap();
            assert_eq!(landed, format!("sftp://{}/newdir/greet.txt", saved.id));
            assert!(toy.root.join("newdir").join("greet.txt").is_file());
            delete_sftp(&saved.id, "/newdir/greet.txt", false, "secret", None).unwrap();
            delete_sftp(&saved.id, "/newdir", true, "secret", None).unwrap();
            assert!(!toy.root.join("newdir").exists());
            assert!(delete_sftp(&saved.id, "/", true, "secret", None).is_err());
            assert!(rename_sftp(&saved.id, "/", "x", "secret", None).is_err());
            assert!(mkdir_sftp(&saved.id, "/sub", "secret", None).is_err());
        });
    }

    fn stash_agent_with(key: ssh_key::PrivateKey) {
        let (a, b) = tokio::io::duplex(64 * 1024);
        runtime().spawn(crate::agent::run_fake_agent(b, vec![key]));
        crate::agent::stash_test_agent(a);
    }


    #[test]
    fn agent_login_works() {
        let key = gen_key();
        let toy = ToySftp::start(ToyAuth {
            password: "secret".to_string(),
            allow_password: false,
            allow_kbd: false,
            pubkey: Some(key.public_key().clone()),
        });
        crate::remote::with_saved_profile(toy_profile(&toy, None), None, |saved| {
            stash_agent_with(key);
            let msg = test_connection(saved, "", None, &[], &[]).unwrap();
            assert!(msg.contains("Connected to 127.0.0.1"), "got: {}", msg);
        });
    }

    #[test]
    fn agent_falls_back_to_password() {
        let toy = ToySftp::start(std_auth());
        crate::remote::with_saved_profile(toy_profile(&toy, None), None, |saved| {
            stash_agent_with(gen_key());
            let msg = test_connection(saved, "secret", None, &[], &[]).unwrap();
            assert!(msg.contains("Connected to 127.0.0.1"), "got: {}", msg);
        });
    }

    #[test]
    fn agent_flag_off_skips_agent() {
        let key = gen_key();
        let toy = ToySftp::start(ToyAuth {
            password: "secret".to_string(),
            allow_password: false,
            allow_kbd: false,
            pubkey: Some(key.public_key().clone()),
        });
        let mut profile = toy_profile(&toy, None);
        profile.agent = false;
        crate::remote::with_saved_profile(profile, None, |saved| {
            assert!(!saved.agent);
            stash_agent_with(key);
            let err = test_connection(saved, "", None, &[], &[]).unwrap_err();
            assert!(err.contains("Login failed"), "got: {}", err);
        });
    }

    #[test]
    fn download_and_upload_roundtrip_bytes() {
        let toy = ToySftp::start(std_auth());
        crate::remote::with_saved_profile(toy_profile(&toy, None), None, |saved| {
            let tmp = download_temp_sftp(&saved.id, "/hello.txt", "secret", None).unwrap();
            assert_eq!(fs::read(&tmp).unwrap(), b"hello sftp");
            let dest = std::env::temp_dir()
                .join(format!("superfiles-sftp-dl-{}-{}", std::process::id(), toy.port));
            let _ = fs::remove_dir_all(&dest);
            fs::create_dir_all(&dest).unwrap();
            let landed =
                download_into_sftp(&saved.id, &["/sub".to_string()], &dest, "secret", None).unwrap();
            assert_eq!(landed.len(), 1);
            assert_eq!(fs::read(dest.join("sub").join("nested.txt")).unwrap(), b"nested bytes");
            let local = dest.join("up.txt");
            fs::write(&local, b"upload bytes").unwrap();
            let landed = upload_into_sftp(&saved.id, &[local], "/sub", "secret", None).unwrap();
            assert_eq!(landed, vec![format!("sftp://{}/sub/up.txt", saved.id)]);
            assert_eq!(fs::read(toy.root.join("sub").join("up.txt")).unwrap(), b"upload bytes");
            let _ = fs::remove_dir_all(&dest);
        });
    }

    use crate::remote_edit::{save_back_once, SaveOutcome};

    fn poll_until_text(session_id: &str, needle: &str) -> String {
        use base64::Engine as _;
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        let mut acc = Vec::new();
        loop {
            let poll = crate::terminal::poll_remote_shell(session_id).unwrap();
            let bytes = base64::engine::general_purpose::STANDARD.decode(&poll.data_b64).unwrap();
            acc.extend_from_slice(&bytes);
            if String::from_utf8_lossy(&acc).contains(needle) {
                return String::from_utf8_lossy(&acc).into_owned();
            }
            assert!(poll.alive, "shell died waiting for {:?}", needle);
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for {:?}; got {:?}",
                needle,
                String::from_utf8_lossy(&acc)
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    #[test]
    fn shell_roundtrip() {
        let toy = ToySftp::start(std_auth());
        crate::remote::with_saved_profile(toy_profile(&toy, None), Some("secret"), |saved| {
            let shell = crate::terminal::open_remote_shell(&saved.id, 80, 24).unwrap();
            assert_eq!((shell.cols, shell.rows), (80, 24));
            poll_until_text(&shell.session_id, "toy-sh ready");
            crate::terminal::write_remote_shell(&shell.session_id, "echo hi\n").unwrap();
            let out = poll_until_text(&shell.session_id, "got: echo hi");
            assert!(out.contains("toy-sh$ "), "got: {}", out);
            crate::terminal::resize_remote_shell(&shell.session_id, 100, 30).unwrap();
            crate::terminal::close_remote_shell(&shell.session_id).unwrap();
            assert!(crate::terminal::poll_remote_shell(&shell.session_id).is_err());
            crate::terminal::close_remote_shell(&shell.session_id).unwrap();
        });
    }

    #[test]
    fn shell_through_jump() {
        let jump = ToySftp::start(std_auth());
        let target = ToySftp::start(std_auth());
        crate::remote::with_saved_profile(toy_jump_profile(&jump, &target), Some("secret"), |saved| {
            let shell = crate::terminal::open_remote_shell(&saved.id, 80, 24).unwrap();
            poll_until_text(&shell.session_id, "toy-sh ready");
            crate::terminal::write_remote_shell(&shell.session_id, "whoami\n").unwrap();
            poll_until_text(&shell.session_id, "got: whoami");
            crate::terminal::close_remote_shell(&shell.session_id).unwrap();
        });
    }

    #[test]
    fn edit_stage_saveback_close_roundtrip() {
        let toy = ToySftp::start(std_auth());
        crate::remote::with_saved_profile(toy_profile(&toy, None), Some("secret"), |saved| {
            let session = crate::remote_edit::stage_remote_edit(&saved.id, "/hello.txt", None).unwrap();
            assert_eq!(session.name, "hello.txt");
            assert_eq!(fs::read(&session.local_path).unwrap(), b"hello sftp");
            // Staging twice returns the live session instead of duplicating it.
            let again = crate::remote_edit::stage_remote_edit(&saved.id, "/hello.txt", None).unwrap();
            assert_eq!(again.staging_id, session.staging_id);
            // No changes yet → skipped.
            assert_eq!(save_back_once(&session.staging_id, &None), SaveOutcome::Skipped);
            // Edit → saved back over the original (the live watcher may win
            // the race; either way the bytes land exactly once by content).
            fs::write(&session.local_path, b"edited bytes").unwrap();
            let outcome = save_back_once(&session.staging_id, &None);
            assert!(matches!(outcome, SaveOutcome::Saved | SaveOutcome::Skipped));
            assert_eq!(fs::read(toy.root.join("hello.txt")).unwrap(), b"edited bytes");
            // Now clean → skipped.
            assert_eq!(save_back_once(&session.staging_id, &None), SaveOutcome::Skipped);
            crate::remote_edit::close_remote_edit(&session.staging_id).unwrap();
            assert!(!PathBuf::from(&session.local_path).exists());
            crate::remote_edit::close_remote_edit(&session.staging_id).unwrap();
        });
    }

    #[test]
    fn edit_watcher_saves_back_on_change() {
        let toy = ToySftp::start(std_auth());
        crate::remote::with_saved_profile(toy_profile(&toy, None), Some("secret"), |saved| {
            let session = crate::remote_edit::stage_remote_edit(&saved.id, "/hello.txt", None).unwrap();
            fs::write(&session.local_path, b"watcher bytes").unwrap();
            // No direct save_back_once call: the watcher thread must do it.
            let deadline = std::time::Instant::now() + Duration::from_secs(15);
            loop {
                if fs::read(toy.root.join("hello.txt")).unwrap() == b"watcher bytes" {
                    break;
                }
                assert!(std::time::Instant::now() < deadline, "watcher never saved back");
                std::thread::sleep(Duration::from_millis(200));
            }
            crate::remote_edit::close_remote_edit(&session.staging_id).unwrap();
        });
    }

    #[test]
    fn edit_stage_refuses_folders() {
        let toy = ToySftp::start(std_auth());
        crate::remote::with_saved_profile(toy_profile(&toy, None), Some("secret"), |saved| {
            assert!(crate::remote_edit::stage_remote_edit(&saved.id, "/", None).is_err());
            assert!(crate::remote_edit::stage_remote_edit(&saved.id, "/sub", None).is_err());
        });
    }

    fn hop(toy: &ToySftp) -> crate::remote::JumpHop {
        crate::remote::JumpHop {
            host: "127.0.0.1".to_string(),
            user: Some("tester".to_string()),
            port: Some(toy.port),
            key_path: None,
        }
    }

    fn toy_jump_profile(jump: &ToySftp, target: &ToySftp) -> crate::remote::ServerProfile {
        let mut profile = toy_profile(target, None);
        profile.jumps = vec![hop(jump)];
        profile
    }

    #[test]
    fn jump_login_lists_through_tunnel() {
        let jump = ToySftp::start(std_auth());
        let target = ToySftp::start(std_auth());
        crate::remote::with_saved_profile(toy_jump_profile(&jump, &target), None, |saved| {
            let msg = test_connection(saved, "secret", None, &[], &[]).unwrap();
            assert!(msg.contains("Connected to 127.0.0.1"), "got: {}", msg);
            assert!(msg.contains("New host key trusted"), "got: {}", msg);
            let entries = list_sftp(&saved.id, "/", "secret", None).unwrap();
            let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
            assert_eq!(names, vec!["sub", "hello.txt"]);
        });
    }

    #[test]
    fn jump_chain_lists_through_two_hops() {
        let first = ToySftp::start(std_auth());
        let second = ToySftp::start(std_auth());
        let target = ToySftp::start(std_auth());
        let mut profile = toy_profile(&target, None);
        profile.jumps = vec![hop(&first), hop(&second)];
        crate::remote::with_saved_profile(profile, None, |saved| {
            let entries = list_sftp(&saved.id, "/sub", "secret", None).unwrap();
            let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
            assert_eq!(names, vec!["nested.txt"]);
        });
    }

    #[test]
    fn jump_chain_distinct_passwords() {
        let mk = |pw: &str| {
            ToySftp::start(ToyAuth {
                password: pw.to_string(),
                allow_password: true,
                allow_kbd: false,
                pubkey: None,
            })
        };
        let first = mk("one");
        let second = mk("two");
        let target = mk("three");
        let mut profile = toy_profile(&target, None);
        profile.jumps = vec![hop(&first), hop(&second)];
        crate::remote::with_saved_profile(profile, Some("three"), |saved| {
            crate::remote::vault_set(&crate::remote::jump_vault_id(&saved.id, 0), "one").unwrap();
            crate::remote::vault_set(&crate::remote::jump_vault_id(&saved.id, 1), "two").unwrap();
            let entries = list_sftp(&saved.id, "/sub", "three", None).unwrap();
            let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
            assert_eq!(names, vec!["nested.txt"]);
        });
    }

    fn write_key_file(tag: &str, port: u16, key: &ssh_key::PrivateKey) -> PathBuf {
        let path = std::env::temp_dir().join(format!("superfiles-sftp-{}-{}-{}", tag, std::process::id(), port));
        let pem = key.to_openssh(ssh_key::LineEnding::LF).unwrap();
        fs::write(&path, pem.as_bytes()).unwrap();
        path
    }

    #[test]
    fn jump_chain_mixed_key_credentials() {
        use rand::SeedableRng;
        let key0 = gen_key();
        let key1 = gen_key();
        let target = ToySftp::start(ToyAuth {
            password: "secret".to_string(),
            allow_password: true,
            allow_kbd: false,
            pubkey: None,
        });
        let first = ToySftp::start(ToyAuth {
            password: "secret".to_string(),
            allow_password: false,
            allow_kbd: false,
            pubkey: Some(key0.public_key().clone()),
        });
        let second = ToySftp::start(ToyAuth {
            password: "secret".to_string(),
            allow_password: false,
            allow_kbd: false,
            pubkey: Some(key1.public_key().clone()),
        });
        let file0 = write_key_file("hopkey0", first.port, &key0);
        let mut rng = rand::rngs::StdRng::seed_from_u64(next_key_seed());
        let enc1 = key1.encrypt(&mut rng, "hop-pw").unwrap();
        let file1 = write_key_file("hopkey1", second.port, &enc1);
        let mut profile = toy_profile(&target, None);
        profile.jumps = vec![
            crate::remote::JumpHop {
                host: "127.0.0.1".to_string(),
                user: Some("tester".to_string()),
                port: Some(first.port),
                key_path: Some(file0.to_string_lossy().into_owned()),
            },
            crate::remote::JumpHop {
                host: "127.0.0.1".to_string(),
                user: Some("tester".to_string()),
                port: Some(second.port),
                key_path: Some(file1.to_string_lossy().into_owned()),
            },
        ];
        crate::remote::with_saved_profile(profile, Some("secret"), |saved| {
            crate::remote::vault_set(&crate::remote::jump_key_vault_id(&saved.id, 1), "hop-pw").unwrap();
            let entries = list_sftp(&saved.id, "/sub", "secret", None).unwrap();
            let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
            assert_eq!(names, vec!["nested.txt"]);
        });
        let _ = fs::remove_file(&file0);
        let _ = fs::remove_file(&file1);
    }

    #[test]
    fn jump_hop_falls_back_to_profile_key() {
        let key = gen_key();
        let jump = ToySftp::start(ToyAuth {
            password: "secret".to_string(),
            allow_password: false,
            allow_kbd: false,
            pubkey: Some(key.public_key().clone()),
        });
        let target = ToySftp::start(std_auth());
        let file = write_key_file("profkey", jump.port, &key);
        let mut profile = toy_jump_profile(&jump, &target);
        profile.key_path = Some(file.to_string_lossy().into_owned());
        crate::remote::with_saved_profile(profile, Some("secret"), |saved| {
            let entries = list_sftp(&saved.id, "/", "secret", None).unwrap();
            assert_eq!(entries.len(), 2);
        });
        let _ = fs::remove_file(&file);
    }

    #[test]
    fn jump_wrong_hop_password_fails_leg() {
        let jump = ToySftp::start(std_auth());
        let target = ToySftp::start(std_auth());
        crate::remote::with_saved_profile(toy_jump_profile(&jump, &target), Some("secret"), |saved| {
            crate::remote::vault_set(&crate::remote::jump_vault_id(&saved.id, 0), "nope").unwrap();
            let err = list_sftp(&saved.id, "/", "secret", None).unwrap_err();
            assert!(err.contains("jump host") && err.contains("refused"), "got: {}", err);
        });
    }

    #[test]
    fn jump_auth_failure_mentions_jump() {
        let jump = ToySftp::start(ToyAuth {
            password: "jumpsecret".to_string(),
            allow_password: true,
            allow_kbd: false,
            pubkey: None,
        });
        let target = ToySftp::start(std_auth());
        crate::remote::with_saved_profile(toy_jump_profile(&jump, &target), None, |saved| {
            let err = list_sftp(&saved.id, "/", "secret", None).unwrap_err();
            assert!(err.contains("jump host"), "got: {}", err);
        });
    }
}
