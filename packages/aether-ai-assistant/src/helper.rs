// SPDX-License-Identifier: Apache-2.0
//! Root-only application of an allowlisted setting. Launched by polkit through `aether-ai-helper`.
//!
//! The helper trusts nothing from its caller. It re-validates the action, checks
//! for root, refuses symlinked drop-ins, and runs only fixed programs.

use std::fs;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use crate::actions::{ApplyAction, Setting};
use crate::tools::CommandRunner;

pub const HELPER_PATH: &str = "/usr/libexec/aetheros/aether-ai-helper";
pub const PKEXEC: &str = "/usr/bin/pkexec";
pub const SYSCTL: &str = "/usr/sbin/sysctl";
pub const JOURNALCTL_BIN: &str = "/usr/bin/journalctl";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelperPaths {
    pub sysctl_dir: PathBuf,
    pub journald_dir: PathBuf,
}

impl HelperPaths {
    pub fn system() -> Self {
        Self {
            sysctl_dir: PathBuf::from("/etc/sysctl.d"),
            journald_dir: PathBuf::from("/etc/systemd/journald.conf.d"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HelperError {
    NotRoot,
    Io(String),
    Refused(String),
    Command(String),
}

impl std::fmt::Display for HelperError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotRoot => write!(f, "must run as root through polkit"),
            Self::Io(e) => write!(f, "I/O error: {e}"),
            Self::Refused(w) => write!(f, "refused: {w}"),
            Self::Command(w) => write!(f, "command failed: {w}"),
        }
    }
}

impl std::error::Error for HelperError {}

/// Write `content` to `path` atomically with mode 0644. Never follows a symlink at `path`.
fn write_drop_in(path: &Path, content: &str) -> Result<(), HelperError> {
    if let Ok(meta) = fs::symlink_metadata(path) {
        if meta.file_type().is_symlink() || !meta.is_file() {
            return Err(HelperError::Refused(format!(
                "{} is not a regular file",
                path.display()
            )));
        }
    }
    let dir = path
        .parent()
        .ok_or_else(|| HelperError::Refused("no parent directory".into()))?;
    fs::create_dir_all(dir).map_err(|e| HelperError::Io(e.to_string()))?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| HelperError::Refused("bad file name".into()))?;
    let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    options.mode(0o644);
    let mut file = options
        .open(&tmp)
        .map_err(|e| HelperError::Io(e.to_string()))?;
    let result = file
        .write_all(content.as_bytes())
        .and_then(|()| file.sync_all())
        .and_then(|()| fs::rename(&tmp, path));
    if let Err(e) = result {
        let _ = fs::remove_file(&tmp);
        return Err(HelperError::Io(e.to_string()));
    }
    Ok(())
}

/// Apply `action` as root. `euid` is the effective uid of the caller.
pub fn apply_setting(
    action: &ApplyAction,
    euid: u32,
    paths: &HelperPaths,
    cmd: &dyn CommandRunner,
) -> Result<String, HelperError> {
    if euid != 0 {
        return Err(HelperError::NotRoot);
    }
    match action.setting {
        Setting::VmSwappiness => {
            let file = paths.sysctl_dir.join("99-aetheros-swappiness.conf");
            write_drop_in(&file, &format!("vm.swappiness = {}\n", action.value))?;
            let argv = vec!["-p".to_string(), file.display().to_string()];
            let out = cmd
                .run(SYSCTL, &argv)
                .map_err(|e| HelperError::Command(e.to_string()))?;
            if !out.success {
                return Err(HelperError::Command("sysctl rejected the value".into()));
            }
        }
        Setting::JournalRetentionDays => {
            let file = paths.journald_dir.join("50-aetheros-retention.conf");
            write_drop_in(
                &file,
                &format!("[Journal]\nMaxRetentionSec={}day\n", action.value),
            )?;
            let argv = vec![format!("--vacuum-time={}d", action.value)];
            let out = cmd
                .run(JOURNALCTL_BIN, &argv)
                .map_err(|e| HelperError::Command(e.to_string()))?;
            if !out.success {
                return Err(HelperError::Command("journalctl could not vacuum".into()));
            }
        }
    }
    Ok(action.describe())
}
