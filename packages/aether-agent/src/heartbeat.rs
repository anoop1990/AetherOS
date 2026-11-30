// SPDX-License-Identifier: Apache-2.0
//! Heartbeat transport.
//!
//! Endpoints must be `https`, or `http` to a loopback address for local testing.
//! The seat token is stored in a private file and sent as a bearer token. A licence
//! token, when present, goes in its own header, so the JSON body remains exactly the
//! allowlisted payload.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::time::Duration;

use serde::Deserialize;

use crate::payload::HeartbeatPayload;

const MAX_REPLY_BYTES: u64 = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HeartbeatError {
    Endpoint(String),
    Transport(String),
    Unauthorised,
    SeatLimit,
    Server(u16),
    BadReply(String),
    Token(String),
}

impl std::fmt::Display for HeartbeatError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Endpoint(e) => write!(f, "heartbeat endpoint refused: {e}"),
            Self::Transport(e) => write!(f, "heartbeat could not be sent: {e}"),
            Self::Unauthorised => write!(f, "server rejected this device's credentials"),
            Self::SeatLimit => write!(f, "the licence's seat limit is reached"),
            Self::Server(code) => write!(f, "server error {code}"),
            Self::BadReply(e) => write!(f, "unexpected server reply: {e}"),
            Self::Token(e) => write!(f, "seat token file: {e}"),
        }
    }
}

impl std::error::Error for HeartbeatError {}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
pub struct Reply {
    #[serde(default)]
    pub license_status: Option<String>,
    #[serde(default)]
    pub desired_apt_channel: Option<String>,
    #[serde(default)]
    pub seat_token: Option<String>,
}

/// Accept `https://<host>/...` with a plain host, or `http://` to a loopback IP literal.
pub fn validate_endpoint(url: &str) -> Result<(), HeartbeatError> {
    let bad = |why: &str| HeartbeatError::Endpoint(why.to_string());
    let (scheme, rest) = if let Some(r) = url.strip_prefix("https://") {
        ("https", r)
    } else if let Some(r) = url.strip_prefix("http://") {
        ("http", r)
    } else {
        return Err(bad("scheme must be https"));
    };
    let authority = rest.split('/').next().unwrap_or("");
    if authority.contains('@') || rest.bytes().any(|b| b.is_ascii_whitespace() || b == b'\\') {
        return Err(bad("userinfo or whitespace is not allowed"));
    }
    if rest.contains("/../") || rest.ends_with("/..") {
        return Err(bad("path traversal is not allowed"));
    }
    let host = authority.rsplit_once(':').map_or(authority, |(h, _)| h);
    let host = host.trim_start_matches('[').trim_end_matches(']');
    if scheme == "https" {
        if host.is_empty() {
            return Err(bad("host is empty"));
        }
        return Ok(());
    }
    match host.parse::<std::net::IpAddr>() {
        Ok(ip) if ip.is_loopback() => Ok(()),
        _ => Err(bad("plain http is allowed only to a loopback address")),
    }
}

fn read_token(path: &Path) -> Result<Option<String>, HeartbeatError> {
    match fs::read_to_string(path) {
        Ok(t) => Ok(Some(t.trim().to_string())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(HeartbeatError::Token(e.to_string())),
    }
}

fn write_token(path: &Path, token: &str) -> Result<(), HeartbeatError> {
    let dir = path
        .parent()
        .ok_or_else(|| HeartbeatError::Token("no directory".into()))?;
    fs::create_dir_all(dir).map_err(|e| HeartbeatError::Token(e.to_string()))?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("seat.token");
    let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)
        .map_err(|e| HeartbeatError::Token(e.to_string()))?;
    let written = file
        .write_all(token.as_bytes())
        .and_then(|()| file.sync_all());
    if let Err(e) = written {
        let _ = fs::remove_file(&tmp);
        return Err(HeartbeatError::Token(e.to_string()));
    }
    fs::rename(&tmp, path).map_err(|e| HeartbeatError::Token(e.to_string()))
}

/// Send one heartbeat. `license_token` is supplied on activation. `token_path` holds the seat token.
pub fn send(
    url: &str,
    payload: &HeartbeatPayload,
    license_token: Option<&str>,
    timeout: Duration,
    token_path: Option<&Path>,
) -> Result<Reply, HeartbeatError> {
    validate_endpoint(url)?;
    let body =
        serde_json::to_string(payload).map_err(|e| HeartbeatError::BadReply(e.to_string()))?;
    let seat = match token_path {
        Some(p) => read_token(p)?,
        None => None,
    };

    let config = ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .http_status_as_error(false)
        .build();
    let agent: ureq::Agent = config.into();
    let mut request = agent.post(url).header("Content-Type", "application/json");
    if let Some(token) = &seat {
        request = request.header("Authorization", &format!("Bearer {token}"));
    }
    if let Some(lic) = license_token {
        request = request.header("X-Aether-License", lic);
    }
    let response = request
        .send(body.as_str())
        .map_err(|e| HeartbeatError::Transport(e.to_string()))?;
    let status = response.status().as_u16();
    let text = response
        .into_body()
        .with_config()
        .limit(MAX_REPLY_BYTES)
        .read_to_string()
        .map_err(|e| HeartbeatError::Transport(e.to_string()))?;

    match status {
        200 => {}
        401 => return Err(HeartbeatError::Unauthorised),
        409 => return Err(HeartbeatError::SeatLimit),
        other => return Err(HeartbeatError::Server(other)),
    }
    let reply: Reply =
        serde_json::from_str(&text).map_err(|e| HeartbeatError::BadReply(e.to_string()))?;
    if let (Some(new_token), Some(path)) = (reply.seat_token.as_deref(), token_path) {
        write_token(path, new_token)?;
    }
    Ok(reply)
}
