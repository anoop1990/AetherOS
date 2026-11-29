// SPDX-License-Identifier: Apache-2.0
//! One service cycle: read licence, advance clock anchor, fingerprint, evaluate.
//!
//! Also holds the licence installer and the `sd_notify` readiness signal.

use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::UnixDatagram;
use std::path::{Path, PathBuf};

use ed25519_dalek::VerifyingKey;

use crate::clock::{AnchorPolicy, AnchorStore, ClockError, ClockVerdict, check_and_advance};
use crate::hwid;
use crate::license::{LicenseError, MAX_TOKEN_BYTES, Payload, parse_and_verify};
use crate::state::{Evaluation, LicenseState, evaluate};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    pub license: PathBuf,
    pub anchor: PathBuf,
    pub sysroot: PathBuf,
}

impl Paths {
    pub fn production() -> Self {
        Self {
            license: PathBuf::from("/etc/aetheros/license.lic"),
            anchor: PathBuf::from("/var/lib/aetheros/.clock_anchor"),
            sysroot: PathBuf::from("/"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServiceError {
    Io(String),
    Clock(ClockError),
    License(LicenseError),
    Refused(String),
}

impl std::fmt::Display for ServiceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "I/O error: {e}"),
            Self::Clock(e) => write!(f, "{e}"),
            Self::License(e) => write!(f, "{e}"),
            Self::Refused(why) => write!(f, "refused: {why}"),
        }
    }
}

impl std::error::Error for ServiceError {}

impl From<ClockError> for ServiceError {
    fn from(e: ClockError) -> Self {
        Self::Clock(e)
    }
}

impl From<LicenseError> for ServiceError {
    fn from(e: LicenseError) -> Self {
        Self::License(e)
    }
}

fn load_license(paths: &Paths, key: &VerifyingKey) -> LicenseState {
    let meta = match fs::symlink_metadata(&paths.license) {
        Ok(meta) => meta,
        Err(e) if e.kind() == ErrorKind::NotFound => return LicenseState::Absent,
        Err(_) => return LicenseState::Invalid(LicenseError::Malformed("unreadable")),
    };
    if !meta.file_type().is_file() {
        return LicenseState::Invalid(LicenseError::Malformed("not a regular file"));
    }
    if meta.len() > MAX_TOKEN_BYTES as u64 {
        return LicenseState::Invalid(LicenseError::TooLarge);
    }
    match fs::read_to_string(&paths.license) {
        Ok(text) => match parse_and_verify(text.trim(), key) {
            Ok(payload) => LicenseState::Valid(payload),
            Err(e) => LicenseState::Invalid(e),
        },
        Err(_) => LicenseState::Invalid(LicenseError::Malformed("unreadable")),
    }
}

fn fingerprint(paths: &Paths) -> Option<String> {
    hwid::collect(&paths.sysroot).ok().map(|f| f.hash_hex)
}

/// Read-only evaluation for status queries. Never writes the anchor.
pub fn read_status(
    paths: &Paths,
    key: &VerifyingKey,
    now: i64,
) -> Result<Evaluation, ServiceError> {
    let verdict = match AnchorStore::new(paths.anchor.clone(), AnchorPolicy::RootOnly).load() {
        Ok(mut anchor) => check_and_advance(&mut anchor, now, None),
        Err(ClockError::Io(e)) => return Err(ServiceError::Io(e)),
        Err(_) => ClockVerdict::Tampered,
    };
    Ok(evaluate(
        load_license(paths, key),
        now,
        &verdict,
        fingerprint(paths).as_deref(),
    ))
}

/// One daemon cycle. Advances and persists the clock anchor, then evaluates.
///
/// A tampered anchor is never reset automatically. It stays tampered until an
/// administrator removes it, and the device runs in degraded mode meanwhile.
pub fn run_once(
    paths: &Paths,
    key: &VerifyingKey,
    now: i64,
    trusted: Option<i64>,
) -> Result<Evaluation, ServiceError> {
    let store = AnchorStore::new(paths.anchor.clone(), AnchorPolicy::RootOnly);
    let verdict = match store.load() {
        Ok(mut anchor) => {
            let verdict = check_and_advance(&mut anchor, now, trusted);
            store.save(&anchor)?;
            verdict
        }
        Err(ClockError::Io(e)) => return Err(ServiceError::Io(e)),
        Err(_) => ClockVerdict::Tampered,
    };
    Ok(evaluate(
        load_license(paths, key),
        now,
        &verdict,
        fingerprint(paths).as_deref(),
    ))
}

/// Verify `token` under `key`, then atomically install it at `dest` with mode 0644.
///
/// Nothing is written unless the signature verifies.
pub fn install_license(
    token: &str,
    key: &VerifyingKey,
    dest: &Path,
) -> Result<Payload, ServiceError> {
    let token = token.trim();
    let payload = parse_and_verify(token, key)?;

    if let Ok(meta) = fs::symlink_metadata(dest) {
        if !meta.file_type().is_file() {
            return Err(ServiceError::Refused(
                "destination is not a regular file".into(),
            ));
        }
    }
    let parent = dest
        .parent()
        .ok_or_else(|| ServiceError::Refused("destination has no directory".into()))?;
    fs::create_dir_all(parent).map_err(|e| ServiceError::Io(e.to_string()))?;
    let name = dest
        .file_name()
        .ok_or_else(|| ServiceError::Refused("destination has no file name".into()))?
        .to_string_lossy()
        .into_owned();
    let tmp = parent.join(format!(".{name}.{}.tmp", std::process::id()));

    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o644)
        .open(&tmp)
        .map_err(|e| ServiceError::Io(e.to_string()))?;
    let written = file
        .write_all(token.as_bytes())
        .and_then(|()| file.sync_all());
    if let Err(e) = written {
        let _ = fs::remove_file(&tmp);
        return Err(ServiceError::Io(e.to_string()));
    }
    if let Err(e) = fs::rename(&tmp, dest) {
        let _ = fs::remove_file(&tmp);
        return Err(ServiceError::Io(e.to_string()));
    }
    Ok(payload)
}

/// Send READY=1 to the systemd notification socket at `socket`.
pub fn notify_ready_to(socket: &Path) -> std::io::Result<()> {
    let sender = UnixDatagram::unbound()?;
    sender.send_to(b"READY=1", socket)?;
    Ok(())
}

/// Send READY=1 if systemd gave us a notification socket. Abstract sockets are not used.
pub fn notify_ready() -> std::io::Result<()> {
    match std::env::var_os("NOTIFY_SOCKET") {
        Some(path) if !path.as_encoded_bytes().starts_with(b"@") => {
            notify_ready_to(Path::new(&path))
        }
        _ => Ok(()),
    }
}
