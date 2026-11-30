// SPDX-License-Identifier: Apache-2.0
//! Builds the payload from a fixed set of local sources. Nothing else is read.

use std::fs;
use std::io;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::UNIX_EPOCH;

use aether_licensed::hwid;
use aether_licensed::license::parse_and_verify;
use aether_licensed::service::{Paths, read_status};
use ed25519_dalek::VerifyingKey;

use crate::channel::current_suite_from_text;
use crate::payload::{HeartbeatPayload, PayloadError};

/// The one external command the collector needs. It runs with fixed arguments.
pub trait CommandRunner {
    fn df_root(&self) -> io::Result<String>;
}

pub struct SystemCommands;

impl CommandRunner for SystemCommands {
    fn df_root(&self) -> io::Result<String> {
        let out = Command::new("/usr/bin/df")
            .args(["-P", "/"])
            .env_clear()
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .output()?;
        if !out.status.success() {
            return Err(io::Error::other("df failed"));
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }
}

pub struct Inputs {
    pub sysroot: PathBuf,
    pub license: PathBuf,
    pub anchor: PathBuf,
    pub channel_file: PathBuf,
    pub apt_stamp: PathBuf,
    pub key: VerifyingKey,
    pub now: i64,
    pub commands: Box<dyn CommandRunner>,
}

#[derive(Debug)]
pub enum CollectError {
    Io(String),
    Parse(&'static str),
    Hardware(String),
    Payload(PayloadError),
}

impl std::fmt::Display for CollectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "cannot read a required source: {e}"),
            Self::Parse(what) => write!(f, "cannot parse {what}"),
            Self::Hardware(e) => write!(f, "cannot read the device fingerprint: {e}"),
            Self::Payload(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for CollectError {}

impl From<PayloadError> for CollectError {
    fn from(e: PayloadError) -> Self {
        Self::Payload(e)
    }
}

fn read(path: &std::path::Path) -> Result<String, CollectError> {
    fs::read_to_string(path).map_err(|e| CollectError::Io(format!("{}: {e}", path.display())))
}

fn os_version(text: &str) -> Result<String, CollectError> {
    text.lines()
        .find_map(|l| l.strip_prefix("VERSION_ID="))
        .map(|v| v.trim().trim_matches('"').to_string())
        .ok_or(CollectError::Parse("os-release VERSION_ID"))
}

fn mem_used_pct(text: &str) -> Result<u8, CollectError> {
    // Integer arithmetic only: meminfo reports whole kilobytes.
    let field = |key: &str| -> Result<u64, CollectError> {
        text.lines()
            .find(|l| l.starts_with(key))
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|v| v.parse::<u64>().ok())
            .ok_or(CollectError::Parse("meminfo"))
    };
    let total = field("MemTotal:")?;
    let available = field("MemAvailable:")?.min(total);
    if total == 0 {
        return Err(CollectError::Parse("meminfo MemTotal"));
    }
    let used = total - available;
    // Round half up, then clamp into the payload's 0..=100 range.
    let pct = (used * 100 + total / 2) / total;
    Ok(u8::try_from(pct.min(100)).unwrap_or(100))
}

fn disk_used_pct(df: &str) -> Result<u8, CollectError> {
    let line = df.lines().nth(1).ok_or(CollectError::Parse("df output"))?;
    line.split_whitespace()
        .find(|t| t.ends_with('%'))
        .and_then(|t| t.trim_end_matches('%').parse::<u8>().ok())
        .filter(|p| *p <= 100)
        .ok_or(CollectError::Parse("df capacity"))
}

/// Collect the heartbeat payload from the configured sources.
pub fn collect(inputs: &Inputs) -> Result<HeartbeatPayload, CollectError> {
    let fingerprint = hwid::collect(&inputs.sysroot)
        .map_err(|e| CollectError::Hardware(e.to_string()))?
        .hash_hex;

    let uptime_text = read(&inputs.sysroot.join("proc/uptime"))?;
    // Whole seconds: the fractional part of /proc/uptime is not needed.
    let uptime_secs = uptime_text
        .split_whitespace()
        .next()
        .and_then(|v| v.split('.').next())
        .and_then(|v| v.parse::<u64>().ok())
        .ok_or(CollectError::Parse("uptime"))?;
    let load_text = read(&inputs.sysroot.join("proc/loadavg"))?;
    let load: f64 = load_text
        .split_whitespace()
        .next()
        .and_then(|v| v.parse().ok())
        .ok_or(CollectError::Parse("loadavg"))?;
    let mem_pct = mem_used_pct(&read(&inputs.sysroot.join("proc/meminfo"))?)?;
    let disk_pct = disk_used_pct(
        &inputs
            .commands
            .df_root()
            .map_err(|e| CollectError::Io(e.to_string()))?,
    )?;
    let os = os_version(&read(&inputs.sysroot.join("etc/os-release"))?)?;

    let paths = Paths {
        license: inputs.license.clone(),
        anchor: inputs.anchor.clone(),
        sysroot: inputs.sysroot.clone(),
    };
    let status = read_status(&paths, &inputs.key, inputs.now)
        .map_err(|e| CollectError::Io(e.to_string()))?
        .status
        .code()
        .to_string();

    let (license_id, oem_slug) = match fs::read_to_string(&inputs.license) {
        Ok(token) => match parse_and_verify(token.trim(), &inputs.key) {
            Ok(p) => (Some(p.license_id), Some(p.oem_slug)),
            Err(_) => (None, None),
        },
        Err(_) => (None, None),
    };

    let channel = fs::read_to_string(&inputs.channel_file)
        .ok()
        .and_then(|t| current_suite_from_text(&t))
        .filter(|s| crate::channel::Channel::parse(s).is_ok())
        .unwrap_or_else(|| "unset".into());

    let last_apt_update = fs::metadata(&inputs.apt_stamp)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs());

    Ok(HeartbeatPayload::new(
        fingerprint,
        license_id,
        os,
        oem_slug,
        channel,
        uptime_secs,
        load,
        mem_pct,
        disk_pct,
        status,
        last_apt_update,
    )?)
}
