// SPDX-License-Identifier: Apache-2.0
//! Daemon configuration with loopback enforcement.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::hardware::HardwareProfile;

pub const IDLE_MIN: Duration = Duration::from_secs(60);
pub const IDLE_MAX: Duration = Duration::from_secs(86_400);
pub const DEFAULT_IDLE_UNLOAD: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub listen: SocketAddr,
    pub llama_port: u16,
    pub llama_bin: PathBuf,
    pub models_dir: PathBuf,
    pub docs_root: PathBuf,
    pub idle_unload: Duration,
    pub ctx_size: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigError {
    NotLoopback(SocketAddr),
    IdleOutOfRange,
    NotAbsolute(PathBuf),
    ZeroPort,
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotLoopback(a) => write!(
                f,
                "listen address {a} is not loopback; only 127.0.0.1 and ::1 are allowed"
            ),
            Self::IdleOutOfRange => {
                write!(f, "idle unload must be between 60 seconds and 24 hours")
            }
            Self::NotAbsolute(p) => write!(f, "path {} must be absolute", p.display()),
            Self::ZeroPort => write!(f, "model server port must not be zero"),
        }
    }
}

impl std::error::Error for ConfigError {}

impl Config {
    pub fn for_home(home: &Path) -> Self {
        Self {
            listen: SocketAddr::from(([127, 0, 0, 1], 8765)),
            llama_port: 8181,
            llama_bin: PathBuf::from("/usr/bin/llama-server"),
            models_dir: PathBuf::from("/var/lib/aetheros/models"),
            docs_root: home.join("Documents"),
            idle_unload: DEFAULT_IDLE_UNLOAD,
            ctx_size: 4096,
        }
    }

    pub fn validate(&self) -> Result<(), ConfigError> {
        if !is_loopback_addr(&self.listen) {
            return Err(ConfigError::NotLoopback(self.listen));
        }
        if self.llama_port == 0 {
            return Err(ConfigError::ZeroPort);
        }
        if self.idle_unload < IDLE_MIN || self.idle_unload > IDLE_MAX {
            return Err(ConfigError::IdleOutOfRange);
        }
        for path in [&self.llama_bin, &self.models_dir, &self.docs_root] {
            if !path.is_absolute() {
                return Err(ConfigError::NotAbsolute(path.clone()));
            }
        }
        Ok(())
    }
}

pub fn is_loopback_addr(addr: &SocketAddr) -> bool {
    addr.ip().is_loopback()
}

/// Arguments for `llama-server`. The host is fixed to loopback and never comes from input.
pub fn llama_argv(
    model: &Path,
    threads: u32,
    gpu_layers: u32,
    ctx_size: u32,
    port: u16,
) -> Vec<String> {
    vec![
        "-m".into(),
        model.display().to_string(),
        "--host".into(),
        "127.0.0.1".into(),
        "--port".into(),
        port.to_string(),
        "-t".into(),
        threads.to_string(),
        "-ngl".into(),
        gpu_layers.to_string(),
        "-c".into(),
        ctx_size.to_string(),
    ]
}

pub fn llama_server_args(
    _cfg: &Config,
    model: &Path,
    hw: &HardwareProfile,
    gpu_layers: u32,
    ctx_size: u32,
    port: u16,
) -> Vec<String> {
    llama_argv(model, hw.cpu_threads, gpu_layers, ctx_size, port)
}
