// SPDX-License-Identifier: Apache-2.0
//! Clock rollback guard.
//!
//! The anchor stores the highest time this device has ever believed. A reading
//! that is earlier than that by more than `MAX_BACKWARD_SKEW_SECS` is a
//! rollback. The anchor only ever moves forward.
//!
//! Trust order: NTP consensus when available, otherwise the local wall clock.
//! Untrusted forward jumps are capped so one bad read cannot push the anchor
//! far into the future.

use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::process;

pub const MAX_BACKWARD_SKEW_SECS: i64 = 300;
pub const UNTRUSTED_MAX_ADVANCE_SECS: i64 = 2 * 86_400;
const MAX_ANCHOR_BYTES: u64 = 4096;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Anchor {
    pub high_water: i64,
    pub last_trusted_sync: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClockVerdict {
    Ok,
    RollbackDetected {
        high_water: i64,
        observed: i64,
    },
    /// The anchor exists but failed integrity or ownership checks.
    Tampered,
}

/// Update `anchor` for one observation and return the verdict.
///
/// `trusted_now` is an NTP consensus time when the device is online.
/// `None` means offline or before the first successful sync.
pub fn check_and_advance(
    anchor: &mut Anchor,
    wall_now: i64,
    trusted_now: Option<i64>,
) -> ClockVerdict {
    if let Some(trusted) = trusted_now {
        if anchor.high_water != 0
            && trusted.saturating_add(MAX_BACKWARD_SKEW_SECS) < anchor.high_water
        {
            return ClockVerdict::RollbackDetected {
                high_water: anchor.high_water,
                observed: trusted,
            };
        }
        anchor.high_water = anchor.high_water.max(trusted);
        anchor.last_trusted_sync = Some(trusted);
        return ClockVerdict::Ok;
    }

    if anchor.high_water != 0 && wall_now.saturating_add(MAX_BACKWARD_SKEW_SECS) < anchor.high_water
    {
        return ClockVerdict::RollbackDetected {
            high_water: anchor.high_water,
            observed: wall_now,
        };
    }
    // First boot may record the wall clock. Later offline advances are capped.
    let ceiling = if anchor.high_water == 0 {
        wall_now
    } else {
        anchor.high_water.saturating_add(UNTRUSTED_MAX_ADVANCE_SECS)
    };
    anchor.high_water = anchor.high_water.max(wall_now.min(ceiling));
    ClockVerdict::Ok
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnchorPolicy {
    /// Owner must be root or the running daemon's own uid, and mode must be 0600 or stricter.
    RootOnly,
    /// Only symlink and file-type checks. For tests and unprivileged tooling.
    Relaxed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClockError {
    Io(String),
    Tampered,
    UnsafePath(String),
    UnsafeAnchor(String),
}

impl std::fmt::Display for ClockError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "clock anchor I/O error: {e}"),
            Self::Tampered => write!(f, "clock anchor failed its integrity check"),
            Self::UnsafePath(why) => write!(f, "clock anchor path is unsafe: {why}"),
            Self::UnsafeAnchor(why) => write!(f, "clock anchor is not protected: {why}"),
        }
    }
}

impl std::error::Error for ClockError {}

pub struct AnchorStore {
    path: PathBuf,
    policy: AnchorPolicy,
}

impl AnchorStore {
    pub fn new(path: PathBuf, policy: AnchorPolicy) -> Self {
        Self { path, policy }
    }

    /// Load the anchor. A missing file is the default (first boot), not an error.
    pub fn load(&self) -> Result<Anchor, ClockError> {
        let meta = match fs::symlink_metadata(&self.path) {
            Ok(meta) => meta,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Anchor::default()),
            Err(e) => return Err(ClockError::Io(e.to_string())),
        };
        if !meta.file_type().is_file() {
            return Err(ClockError::UnsafePath(
                "anchor must be a regular file".into(),
            ));
        }
        self.check_owner_and_mode(&meta)?;
        if meta.len() > MAX_ANCHOR_BYTES {
            return Err(ClockError::Tampered);
        }
        let text = fs::read_to_string(&self.path).map_err(|e| ClockError::Io(e.to_string()))?;
        parse(&text)
    }

    /// Persist the anchor atomically with mode 0600.
    pub fn save(&self, anchor: &Anchor) -> Result<(), ClockError> {
        if let Ok(meta) = fs::symlink_metadata(&self.path) {
            if !meta.file_type().is_file() {
                return Err(ClockError::UnsafePath(
                    "anchor must be a regular file".into(),
                ));
            }
        }
        let parent = self
            .path
            .parent()
            .ok_or_else(|| ClockError::UnsafePath("anchor has no parent directory".into()))?;
        let parent_is_link = fs::symlink_metadata(parent).is_ok_and(|m| m.file_type().is_symlink());
        if parent_is_link {
            return Err(ClockError::UnsafePath(
                "anchor directory is a symlink".into(),
            ));
        }
        let name = self
            .path
            .file_name()
            .ok_or_else(|| ClockError::UnsafePath("anchor has no file name".into()))?
            .to_string_lossy()
            .into_owned();
        let tmp = parent.join(format!(".{name}.{}.tmp", std::process::id()));

        // create_new fails on any existing entry, including a planted symlink.
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)
            .map_err(|e| ClockError::Io(e.to_string()))?;
        let body = render(anchor);
        let result = file
            .write_all(body.as_bytes())
            .and_then(|()| file.sync_all())
            .and_then(|()| fs::rename(&tmp, &self.path));
        if let Err(e) = result {
            let _ = fs::remove_file(&tmp);
            return Err(ClockError::Io(e.to_string()));
        }
        if let Ok(dir) = File::open(parent) {
            let _ = dir.sync_all();
        }
        Ok(())
    }

    fn check_owner_and_mode(&self, meta: &fs::Metadata) -> Result<(), ClockError> {
        if self.policy == AnchorPolicy::Relaxed {
            return Ok(());
        }
        let me = process::effective_uid()
            .ok_or_else(|| ClockError::Io("cannot read process uid".into()))?;
        let owner = meta.uid();
        if owner != 0 && owner != me {
            return Err(ClockError::UnsafeAnchor(
                "owner is neither root nor the daemon".into(),
            ));
        }
        if meta.mode() & 0o077 != 0 {
            return Err(ClockError::UnsafeAnchor(
                "mode must be 0600 or stricter".into(),
            ));
        }
        Ok(())
    }
}

fn digest(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .fold(String::new(), |mut hex, b| {
            let _ = write!(hex, "{b:02x}");
            hex
        })
}

fn render(anchor: &Anchor) -> String {
    let sync = anchor
        .last_trusted_sync
        .map_or_else(|| "-".to_string(), |t| t.to_string());
    let body = format!(
        "v1\nhigh_water={}\nlast_trusted_sync={sync}\n",
        anchor.high_water
    );
    format!("{body}checksum={}\n", digest(&body))
}

fn parse(text: &str) -> Result<Anchor, ClockError> {
    let lines: Vec<&str> = text.lines().collect();
    let [version, high, sync, checksum] = lines.as_slice() else {
        return Err(ClockError::Tampered);
    };
    if *version != "v1" {
        return Err(ClockError::Tampered);
    }
    let body = format!("{version}\n{high}\n{sync}\n");
    if checksum.strip_prefix("checksum=") != Some(digest(&body).as_str()) {
        return Err(ClockError::Tampered);
    }
    let high_water = high
        .strip_prefix("high_water=")
        .and_then(|v| v.parse::<i64>().ok())
        .ok_or(ClockError::Tampered)?;
    let last_trusted_sync = match sync.strip_prefix("last_trusted_sync=") {
        Some("-") => None,
        Some(v) => Some(v.parse::<i64>().map_err(|_| ClockError::Tampered)?),
        None => return Err(ClockError::Tampered),
    };
    Ok(Anchor {
        high_water,
        last_trusted_sync,
    })
}

/// Helper for callers that want to show where the anchor lives.
pub fn default_anchor_path() -> &'static Path {
    Path::new("/var/lib/aetheros/.clock_anchor")
}
