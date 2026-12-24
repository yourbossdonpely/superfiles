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

//! SSH agent authentication for SFTP (IMP-054, slice 3).
//!
//! When a profile allows it, login offers the running SSH agent's keys after
//! an explicit key file and before password auth (OpenSSH's order). Unix uses
//! `SSH_AUTH_SOCK`; Windows tries `SSH_AUTH_SOCK` as a pipe path, then the
//! default OpenSSH pipe, then Pageant. Certificate identities are skipped —
//! only plain keys are offered. A missing agent is a silent skip (login falls
//! through to password); an agent whose keys are all refused is reported.

use russh::keys::agent::client::{AgentClient, AgentStream};
use russh::keys::agent::AgentIdentity;
use std::time::Duration;

pub(crate) type DynAgent = AgentClient<Box<dyn AgentStream + Send + Unpin + 'static>>;

/// Cap a whole agent attempt so a wedged agent can't stall login.
const AGENT_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug)]
pub(crate) enum AgentError {
    Agent(russh::keys::Error),
    Send(russh::SendError),
}

impl From<russh::SendError> for AgentError {
    fn from(e: russh::SendError) -> Self {
        AgentError::Send(e)
    }
}

impl std::fmt::Display for AgentError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AgentError::Agent(e) => write!(f, "agent failed ({})", e),
            AgentError::Send(_) => write!(f, "agent failed (connection broke)"),
        }
    }
}

pub(crate) struct AgentSigner {
    agent: DynAgent,
}

fn put_str(out: &mut Vec<u8>, s: &[u8]) {
    out.extend_from_slice(&(s.len() as u32).to_be_bytes());
    out.extend_from_slice(s);
}

/// SSH wire encoding of a signature: string algorithm + string raw bytes.
fn encode_signature(sig: &ssh_key::Signature) -> Vec<u8> {
    let mut out = Vec::new();
    put_str(&mut out, sig.algorithm().as_str().as_bytes());
    put_str(&mut out, sig.as_bytes());
    out
}

impl russh::Signer for AgentSigner {
    type Error = AgentError;

    async fn auth_sign(
        &mut self,
        key: &AgentIdentity,
        hash_alg: Option<ssh_key::HashAlg>,
        to_sign: Vec<u8>,
    ) -> Result<Vec<u8>, AgentError> {
        let public = key.public_key();
        let sig = self
            .agent
            .sign_request_signature(&*public, hash_alg, &to_sign)
            .await
            .map_err(AgentError::Agent)?;
        // russh replaces its packet buffer with our return, so we append the
        // full `string signature` field: the outer string wraps the inner
        // string-alg + string-bytes blob (same as direct-key auth, which
        // gets the outer layer from Vec::encode).
        let mut out = to_sign;
        put_str(&mut out, &encode_signature(&sig));
        Ok(out)
    }
}

#[cfg(test)]
static TEST_AGENT: std::sync::Mutex<Option<tokio::io::DuplexStream>> = std::sync::Mutex::new(None);

/// Test seam: stash a pre-connected agent stream for the next `connect_agent`.
/// Every login test runs under the shared servers-file lock, so a stashed
/// stream can't leak into a neighbouring test.
#[cfg(test)]
pub(crate) fn stash_test_agent(stream: tokio::io::DuplexStream) {
    *TEST_AGENT.lock().unwrap() = Some(stream);
}

pub(crate) async fn connect_agent() -> Result<DynAgent, String> {
    #[cfg(test)]
    if let Some(stream) = TEST_AGENT.lock().unwrap().take() {
        return Ok(AgentClient::connect(stream).dynamic());
    }
    dial_agent().await
}

#[cfg(unix)]
async fn dial_agent() -> Result<DynAgent, String> {
    AgentClient::connect_env()
        .await
        .map(|c| c.dynamic())
        .map_err(|e| format!("no SSH agent found ({})", e))
}

#[cfg(windows)]
async fn dial_agent() -> Result<DynAgent, String> {
    if let Ok(sock) = std::env::var("SSH_AUTH_SOCK") {
        if !sock.trim().is_empty() {
            if let Ok(c) = AgentClient::connect_named_pipe(&sock).await {
                return Ok(c.dynamic());
            }
        }
    }
    if let Ok(c) = AgentClient::connect_named_pipe(r"\\.\pipe\openssh-ssh-agent").await {
        return Ok(c.dynamic());
    }
    if let Ok(c) = AgentClient::connect_pageant().await {
        return Ok(c.dynamic());
    }
    Err("no SSH agent found (tried SSH_AUTH_SOCK, the OpenSSH pipe and Pageant)".to_string())
}

/// Try every plain key the agent holds, in order.
/// `Ok(None)` = no agent (caller skips silently); `Ok(Some(_))` = an agent
/// answered; `Err` = an agent answered then broke mid-auth.
pub(crate) async fn try_agent_auth(
    session: &mut russh::client::Handle<crate::sftp::TrustHandler>,
    user: &str,
) -> Result<Option<bool>, String> {
    match tokio::time::timeout(AGENT_TIMEOUT, try_agent_auth_inner(session, user)).await {
        Err(_) => Err("the SSH agent stopped answering (timed out)".to_string()),
        Ok(out) => out,
    }
}

async fn try_agent_auth_inner(
    session: &mut russh::client::Handle<crate::sftp::TrustHandler>,
    user: &str,
) -> Result<Option<bool>, String> {
    let mut agent = match connect_agent().await {
        Ok(agent) => agent,
        Err(_) => return Ok(None),
    };
    let identities = agent.request_identities().await.map_err(|e| format!("agent failed ({})", e))?;
    let mut signer = AgentSigner { agent };
    let mut offered = 0;
    for id in &identities {
        let russh::keys::agent::AgentIdentity::PublicKey { key, .. } = id else {
            continue; // OpenSSH certificates aren't offered yet.
        };
        offered += 1;
        let hash_alg = if key.algorithm().is_rsa() {
            session.best_supported_rsa_hash().await.ok().flatten().flatten()
        } else {
            None
        };
        match session.authenticate_publickey_with(user, key.clone(), hash_alg, &mut signer).await {
            Ok(r) if r.success() => return Ok(Some(true)),
            Ok(_) => continue,
            Err(e) => return Err(format!("agent failed ({})", e)),
        }
    }
    if offered == 0 {
        return Err("the SSH agent holds no plain keys".to_string());
    }
    Ok(Some(false))
}

/// Minimal fake agent over one stream (test-only): answers identity listings
/// and signs with the given keys. Login tests in `sftp.rs` reuse it.
#[cfg(test)]
pub(crate) async fn run_fake_agent(stream: tokio::io::DuplexStream, keys: Vec<ssh_key::PrivateKey>) {
    use signature::Signer as _;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let (mut rd, mut wr) = tokio::io::split(stream);
    let mut len_buf = [0u8; 4];
    loop {
        if rd.read_exact(&mut len_buf).await.is_err() {
            break;
        }
        let len = u32::from_be_bytes(len_buf) as usize;
        if len == 0 || len > 1024 * 1024 {
            break;
        }
        let mut body = vec![0u8; len];
        if rd.read_exact(&mut body).await.is_err() {
            break;
        }
        let mut reply = Vec::new();
        match body.first() {
            Some(11) => {
                reply.push(12u8);
                reply.extend_from_slice(&(keys.len() as u32).to_be_bytes());
                for (i, k) in keys.iter().enumerate() {
                    put_str(&mut reply, &k.public_key().to_bytes().unwrap());
                    put_str(&mut reply, format!("toy-{}", i).as_bytes());
                }
            }
            Some(13) => {
                let mut done = false;
                if let Some((blob, rest)) = get_str(&body[1..]) {
                    if let Some((data, _)) = get_str(rest) {
                        if let Some(k) =
                            keys.iter().find(|k| k.public_key().to_bytes().unwrap() == blob)
                        {
                            if let Ok(sig) = k.try_sign(data) {
                                reply.push(14u8);
                                put_str(&mut reply, &encode_signature(&sig));
                                done = true;
                            }
                        }
                    }
                }
                if !done {
                    reply.push(5u8);
                }
            }
            _ => reply.push(5u8),
        }
        if wr.write_u32(reply.len() as u32).await.is_err() {
            break;
        }
        if wr.write_all(&reply).await.is_err() {
            break;
        }
        if wr.flush().await.is_err() {
            break;
        }
    }
}

#[cfg(test)]
fn get_str(buf: &[u8]) -> Option<(&[u8], &[u8])> {
    if buf.len() < 4 {
        return None;
    }
    let n = u32::from_be_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
    if buf.len() < 4 + n {
        return None;
    }
    Some((&buf[4..4 + n], &buf[4 + n..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
    }

    fn gen_key() -> ssh_key::PrivateKey {
        use rand::SeedableRng;
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let seed = 0x51ab3ed71f09c44bu64.wrapping_add(COUNTER.fetch_add(1, Ordering::Relaxed));
        ssh_key::PrivateKey::random(
            &mut rand::rngs::StdRng::seed_from_u64(seed),
            ssh_key::Algorithm::Ecdsa { curve: ssh_key::EcdsaCurve::NistP256 },
        )
        .unwrap()
    }

    #[test]
    fn fake_agent_lists_identities() {
        let rt = test_runtime();
        rt.block_on(async {
            let key = gen_key();
            let expected = key.public_key().to_bytes().unwrap();
            let (a, b) = tokio::io::duplex(64 * 1024);
            let task = tokio::spawn(run_fake_agent(b, vec![key]));
            let mut client = AgentClient::connect(a);
            let ids = client.request_identities().await.unwrap();
            assert_eq!(ids.len(), 1);
            assert_eq!(ids[0].comment(), "toy-0");
            match &ids[0] {
                AgentIdentity::PublicKey { key, .. } => assert_eq!(key.to_bytes().unwrap(), expected),
                AgentIdentity::Certificate { .. } => panic!("expected a plain key"),
            }
            task.abort();
        });
    }

    #[test]
    fn fake_agent_signatures_verify() {
        use signature::Verifier as _;
        let rt = test_runtime();
        rt.block_on(async {
            let key = gen_key();
            let public = key.public_key().clone();
            let (a, b) = tokio::io::duplex(64 * 1024);
            let task = tokio::spawn(run_fake_agent(b, vec![key]));
            let mut client = AgentClient::connect(a);
            let sig = client.sign_request_signature(&public, None, b"sign me").await.unwrap();
            assert_eq!(
                sig.algorithm(),
                ssh_key::Algorithm::Ecdsa { curve: ssh_key::EcdsaCurve::NistP256 }
            );
            match public.key_data() {
                ssh_key::public::KeyData::Ecdsa(k) => k.verify(b"sign me", &sig).unwrap(),
                _ => panic!("expected ECDSA"),
            }
            // The wire encoding russh gets: string alg + string raw sig bytes.
            let wire = encode_signature(&sig);
            let (alg, rest) = get_str(&wire).unwrap();
            assert_eq!(alg, b"ecdsa-sha2-nistp256");
            let (raw, rest) = get_str(rest).unwrap();
            assert_eq!(raw, sig.as_bytes());
            assert!(rest.is_empty());
            task.abort();
        });
    }

    #[test]
    fn fake_agent_refuses_unknown_keys() {
        let rt = test_runtime();
        rt.block_on(async {
            let (a, b) = tokio::io::duplex(64 * 1024);
            let task = tokio::spawn(run_fake_agent(b, vec![gen_key()]));
            let mut client = AgentClient::connect(a);
            let stranger = gen_key();
            assert!(client
                .sign_request_signature(stranger.public_key(), None, b"nope")
                .await
                .is_err());
            task.abort();
        });
    }
}
