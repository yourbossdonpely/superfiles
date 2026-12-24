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

//! Remote shell for SFTP servers (IMP-054, slice 10).
//!
//! Opens a pty shell channel over the (possibly jumped) SSH connection and
//! relays bytes both ways. Output is polled rather than pushed: a reader task
//! appends channel bytes to a per-session buffer (capped at 1 MiB, oldest
//! dropped) and `poll_remote_shell` drains it as base64. Polling keeps the
//! whole flow unit-testable without a Tauri app handle.

use base64::Engine as _;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Bytes kept per shell when the UI isn't polling (oldest dropped past this).
const OUTPUT_CAP: usize = 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
pub struct ShellSession {
    pub session_id: String,
    pub server_id: String,
    pub name: String,
    pub cols: u32,
    pub rows: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct ShellPoll {
    pub data_b64: String,
    pub alive: bool,
}

struct LiveShell {
    meta: ShellSession,
    writer: Arc<russh::ChannelWriteHalf<russh::client::Msg>>,
    output: Arc<Mutex<Vec<u8>>>,
    alive: Arc<AtomicBool>,
    conn: crate::sftp::SshConn,
}

fn shells() -> &'static Mutex<HashMap<String, LiveShell>> {
    use std::sync::OnceLock;
    static MAP: OnceLock<Mutex<HashMap<String, LiveShell>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

fn next_shell_id() -> String {
    use std::sync::atomic::AtomicU64;
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    format!("sh{}-{}", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed))
}

fn clamp_size(cols: u32, rows: u32) -> (u32, u32) {
    (cols.clamp(20, 500), rows.clamp(5, 200))
}

/// Open a shell on a saved SFTP server (jump chains work: the channel opens
/// on the tunneled target session). Credentials come from the vault.
pub fn open_remote_shell(server_id: &str, cols: u32, rows: u32) -> Result<ShellSession, String> {
    let profile = crate::remote::find_server(server_id)?;
    if profile.kind != "sftp" {
        return Err("Shells need an SFTP server.".to_string());
    }
    let (cols, rows) = clamp_size(cols, rows);
    let password = crate::remote::vault_get(server_id).unwrap_or_default();
    let kp = crate::remote::vault_get(&crate::remote::key_vault_id(server_id));
    let conn = crate::sftp::block_on(crate::sftp::connect_ssh(&profile, &password, kp.as_deref(), &[], &[]))?;
    let channel = crate::sftp::block_on(conn.session.channel_open_session())
        .map_err(|e| format!("Could not open a shell: {}", e))?;
    crate::sftp::block_on(channel.request_pty(true, "xterm-256color", cols, rows, 0, 0, &[]))
        .map_err(|e| format!("The server refused the terminal: {}", e))?;
    crate::sftp::block_on(channel.request_shell(true))
        .map_err(|e| format!("The server refused the shell: {}", e))?;
    let (read_half, write_half) = channel.split();
    let output = Arc::new(Mutex::new(Vec::<u8>::new()));
    let alive = Arc::new(AtomicBool::new(true));
    let task_out = Arc::clone(&output);
    let task_alive = Arc::clone(&alive);
    crate::sftp::runtime().spawn(async move {
        let mut read_half = read_half;
        loop {
            match read_half.wait().await {
                Some(russh::ChannelMsg::Data { data }) | Some(russh::ChannelMsg::ExtendedData { data, .. }) => {
                    let mut out = task_out.lock().unwrap();
                    out.extend_from_slice(&data);
                    if out.len() > OUTPUT_CAP {
                        let drop = out.len() - OUTPUT_CAP;
                        out.drain(..drop);
                    }
                }
                Some(russh::ChannelMsg::Eof) | Some(russh::ChannelMsg::Close) | None => break,
                _ => {}
            }
        }
        task_alive.store(false, Ordering::Relaxed);
    });
    let meta = ShellSession {
        session_id: next_shell_id(),
        server_id: server_id.to_string(),
        name: profile.name.clone(),
        cols,
        rows,
    };
    shells().lock().unwrap().insert(meta.session_id.clone(), LiveShell {
        meta: meta.clone(),
        writer: Arc::new(write_half),
        output,
        alive,
        conn,
    });
    Ok(meta)
}

/// Append bytes to the shell's stdin.
pub fn write_remote_shell(session_id: &str, data: &str) -> Result<(), String> {
    let (writer, alive) = {
        let live = shells().lock().unwrap();
        let shell = live.get(session_id).ok_or_else(|| "Unknown shell session.".to_string())?;
        if !shell.alive.load(Ordering::Relaxed) {
            return Err("The shell has closed.".to_string());
        }
        (Arc::clone(&shell.writer), Arc::clone(&shell.alive))
    };
    crate::sftp::block_on(writer.data_bytes(data.as_bytes().to_vec())).map_err(|_| {
        alive.store(false, Ordering::Relaxed);
        "The shell has closed.".to_string()
    })
}

/// Drain pending output (base64) plus liveness.
pub fn poll_remote_shell(session_id: &str) -> Result<ShellPoll, String> {
    let live = shells().lock().unwrap();
    let shell = live.get(session_id).ok_or_else(|| "Unknown shell session.".to_string())?;
    let mut out = shell.output.lock().unwrap();
    let bytes: Vec<u8> = std::mem::take(&mut *out);
    Ok(ShellPoll {
        data_b64: base64::engine::general_purpose::STANDARD.encode(&bytes),
        alive: shell.alive.load(Ordering::Relaxed),
    })
}

/// Resize the remote pty.
pub fn resize_remote_shell(session_id: &str, cols: u32, rows: u32) -> Result<(), String> {
    let (writer, meta_cols_rows) = {
        let mut live = shells().lock().unwrap();
        let shell = live.get_mut(session_id).ok_or_else(|| "Unknown shell session.".to_string())?;
        let (cols, rows) = clamp_size(cols, rows);
        shell.meta.cols = cols;
        shell.meta.rows = rows;
        (Arc::clone(&shell.writer), (cols, rows))
    };
    crate::sftp::block_on(writer.window_change(meta_cols_rows.0, meta_cols_rows.1, 0, 0))
        .map_err(|_| "The shell has closed.".to_string())
}

/// Close the shell and disconnect. Unknown ids are fine (idempotent).
pub fn close_remote_shell(session_id: &str) -> Result<(), String> {
    let live = shells().lock().unwrap().remove(session_id);
    if let Some(shell) = live {
        shell.alive.store(false, Ordering::Relaxed);
        crate::sftp::block_on(shell.conn.disconnect());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_shell_ids() {
        assert!(poll_remote_shell("nope").is_err());
        assert!(write_remote_shell("nope", "x").is_err());
        assert!(resize_remote_shell("nope", 80, 24).is_err());
        assert!(close_remote_shell("nope").is_ok());
    }

    #[test]
    fn size_clamp() {
        assert_eq!(clamp_size(0, 0), (20, 5));
        assert_eq!(clamp_size(10000, 10000), (500, 200));
        assert_eq!(clamp_size(120, 40), (120, 40));
    }
}
