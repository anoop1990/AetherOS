// SPDX-License-Identifier: Apache-2.0
//! Model lifecycle: load on first use, unload after an idle period to free RAM.
//!
//! The inference process is the only holder of model memory. Stopping it is how
//! memory is released, so the idle timer kills the process rather than hiding it.

use std::fs;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::config::llama_argv;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunSpec {
    pub model_path: PathBuf,
    pub threads: u32,
    pub gpu_layers: u32,
    pub port: u16,
    pub ctx_size: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LifecycleError {
    ModelMissing(PathBuf),
    StartFailed(String),
}

impl std::fmt::Display for LifecycleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ModelMissing(p) => write!(f, "model file not installed: {}", p.display()),
            Self::StartFailed(e) => write!(f, "model server failed to start: {e}"),
        }
    }
}

impl std::error::Error for LifecycleError {}

/// Something that can run a model server process.
pub trait ModelRunner {
    fn start(&mut self, spec: &RunSpec) -> Result<(), String>;
    fn stop(&mut self);
    fn is_alive(&mut self) -> bool;
}

pub struct ModelManager {
    runner: Box<dyn ModelRunner>,
    spec: RunSpec,
    idle: Duration,
    last_used: Option<Instant>,
    loaded: bool,
}

impl ModelManager {
    pub fn new(runner: Box<dyn ModelRunner>, spec: RunSpec, idle: Duration) -> Self {
        Self {
            runner,
            spec,
            idle,
            last_used: None,
            loaded: false,
        }
    }

    pub fn is_loaded(&self) -> bool {
        self.loaded
    }

    pub fn ensure_loaded(&mut self, now: Instant) -> Result<(), LifecycleError> {
        if !self.spec.model_path.is_file() {
            return Err(LifecycleError::ModelMissing(self.spec.model_path.clone()));
        }
        if self.loaded && !self.runner.is_alive() {
            self.loaded = false; // the process crashed; restart it below
        }
        if !self.loaded {
            self.runner
                .start(&self.spec)
                .map_err(LifecycleError::StartFailed)?;
            self.loaded = true;
        }
        self.last_used = Some(now);
        Ok(())
    }

    pub fn touch(&mut self, now: Instant) {
        if self.loaded {
            self.last_used = Some(now);
        }
    }

    /// Unload if idle for at least the configured period. Returns true if it unloaded.
    pub fn tick(&mut self, now: Instant) -> bool {
        let Some(last) = self.last_used else {
            return false;
        };
        if self.loaded && now.saturating_duration_since(last) >= self.idle {
            self.unload();
            return true;
        }
        false
    }

    pub fn unload(&mut self) {
        if self.loaded {
            self.runner.stop();
            self.loaded = false;
        }
    }
}

impl Drop for ModelManager {
    fn drop(&mut self) {
        self.unload();
    }
}

/// Runs `llama-server` as a child process bound to loopback.
pub struct LlamaServerRunner {
    bin: PathBuf,
    child: Option<Child>,
}

impl LlamaServerRunner {
    pub fn new(bin: PathBuf) -> Self {
        Self { bin, child: None }
    }
}

impl ModelRunner for LlamaServerRunner {
    fn start(&mut self, spec: &RunSpec) -> Result<(), String> {
        self.stop();
        let argv = llama_argv(
            &spec.model_path,
            spec.threads,
            spec.gpu_layers,
            spec.ctx_size,
            spec.port,
        );
        let child = Command::new(&self.bin)
            .args(&argv)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("{}: {e}", self.bin.display()))?;
        self.child = Some(child);
        Ok(())
    }

    fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    fn is_alive(&mut self) -> bool {
        match self.child.as_mut() {
            Some(child) => matches!(child.try_wait(), Ok(None)),
            None => false,
        }
    }
}

impl Drop for LlamaServerRunner {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Best-effort check used by status reporting: is the model file present?
pub fn model_present(path: &std::path::Path) -> bool {
    fs::metadata(path).is_ok_and(|m| m.is_file())
}
