// SPDX-License-Identifier: Apache-2.0
//! Deterministic hardware fingerprint from sysfs.
//!
//! Inputs: DMI product UUID, MAC of the first physical NIC, and the serial of
//! the first physical disk. Each input is reached through a path check that
//! confirms the real (symlink-resolved) location stays inside the sysfs or
//! dev tree it was looked up in. Values are length-limited and character-
//! validated before they are used.
//!
//! Only SHA-256 digests leave this module. Raw identifiers stay local.

use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

const MAX_ATTR_BYTES: u64 = 256;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fingerprint {
    pub product_uuid: String,
    pub mac: String,
    pub disk_serial: String,
    pub hash_hex: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HwidError {
    Unsafe(String),
    Malformed(String),
    Incomplete(String),
    Io(String),
}

impl std::fmt::Display for HwidError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsafe(w) => write!(f, "hardware path refused: {w}"),
            Self::Malformed(w) => write!(f, "hardware attribute malformed: {w}"),
            Self::Incomplete(w) => write!(f, "hardware fingerprint incomplete: {w}"),
            Self::Io(w) => write!(f, "hardware I/O error: {w}"),
        }
    }
}

impl std::error::Error for HwidError {}

/// Collect the fingerprint from a sysfs/dev root (`/` in production).
pub fn collect(sysroot: &Path) -> Result<Fingerprint, HwidError> {
    let product_uuid = read_checked(
        sysroot,
        "sys",
        Path::new("class/dmi/id/product_uuid"),
        is_uuid,
    )?
    .ok_or_else(|| HwidError::Incomplete("product_uuid is missing".into()))?;
    let mac =
        primary_mac(sysroot)?.ok_or_else(|| HwidError::Incomplete("no physical NIC MAC".into()))?;
    let disk_serial = disk_serial(sysroot)?
        .ok_or_else(|| HwidError::Incomplete("no physical disk serial".into()))?;
    let hash_hex = digest(&product_uuid, &mac, &disk_serial);
    Ok(Fingerprint {
        product_uuid,
        mac,
        disk_serial,
        hash_hex,
    })
}

/// Resolve `sysroot/top/rel` through symlinks. Returns `None` when absent.
/// Returns `Unsafe` when the real location lies outside `sysroot/top`.
fn resolve(sysroot: &Path, top: &str, rel: &Path) -> Result<Option<PathBuf>, HwidError> {
    let base = sysroot.join(top);
    let base_real = match fs::canonicalize(&base) {
        Ok(p) => p,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(HwidError::Io(e.to_string())),
    };
    match fs::canonicalize(base.join(rel)) {
        Ok(found) if found.starts_with(&base_real) => Ok(Some(found)),
        Ok(_) => Err(HwidError::Unsafe(format!(
            "{} resolves outside {top}",
            rel.display()
        ))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(HwidError::Io(e.to_string())),
    }
}

fn read_checked(
    sysroot: &Path,
    top: &str,
    rel: &Path,
    validate: fn(&str) -> bool,
) -> Result<Option<String>, HwidError> {
    let Some(found) = resolve(sysroot, top, rel)? else {
        return Ok(None);
    };
    let meta = fs::metadata(&found).map_err(|e| HwidError::Io(e.to_string()))?;
    if !meta.is_file() {
        return Err(HwidError::Malformed(format!(
            "{} is not a regular file",
            rel.display()
        )));
    }
    if meta.len() > MAX_ATTR_BYTES {
        return Err(HwidError::Malformed(format!(
            "{} is too large",
            rel.display()
        )));
    }
    let raw = fs::read_to_string(&found).map_err(|e| HwidError::Io(e.to_string()))?;
    let value = raw.trim();
    if !validate(value) {
        return Err(HwidError::Malformed(format!(
            "{} has unexpected content",
            rel.display()
        )));
    }
    Ok(Some(value.to_string()))
}

fn primary_mac(sysroot: &Path) -> Result<Option<String>, HwidError> {
    let Some(net_dir) = resolve(sysroot, "sys", Path::new("class/net"))? else {
        return Ok(None);
    };
    let mut names = sorted_names(&net_dir)?;
    names.retain(|n| n != "lo" && is_safe_name(n));
    for name in names {
        let rel = Path::new("class/net").join(&name);
        // Virtual interfaces (bridges, veth, tun) have no device/ link in sysfs.
        if !matches!(resolve(sysroot, "sys", &rel.join("device")), Ok(Some(_))) {
            continue;
        }
        if let Ok(Some(mac)) = read_checked(sysroot, "sys", &rel.join("address"), is_mac) {
            return Ok(Some(mac.to_ascii_lowercase()));
        }
    }
    Ok(None)
}

fn disk_serial(sysroot: &Path) -> Result<Option<String>, HwidError> {
    let Some(block_dir) = resolve(sysroot, "sys", Path::new("block"))? else {
        return Ok(None);
    };
    let mut names = sorted_names(&block_dir)?;
    names.retain(|n| is_safe_name(n) && !is_virtual_block(n));
    for name in names {
        // The /dev node must be a real node, not a link that could point anywhere.
        match fs::symlink_metadata(sysroot.join("dev").join(&name)) {
            Ok(meta) if !meta.file_type().is_symlink() => {}
            _ => continue,
        }
        let rel = Path::new("block").join(&name).join("device/serial");
        if let Ok(Some(serial)) = read_checked(sysroot, "sys", &rel, is_serial) {
            return Ok(Some(serial));
        }
    }
    Ok(None)
}

fn sorted_names(dir: &Path) -> Result<Vec<String>, HwidError> {
    let entries = fs::read_dir(dir).map_err(|e| HwidError::Io(e.to_string()))?;
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    names.sort();
    Ok(names)
}

fn is_safe_name(name: &str) -> bool {
    (1..=32).contains(&name.len())
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn is_virtual_block(name: &str) -> bool {
    ["loop", "ram", "zram", "dm-", "sr", "md", "nbd", "fd", "rbd"]
        .iter()
        .any(|p| name.starts_with(p))
}

fn is_uuid(value: &str) -> bool {
    (32..=36).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
}

fn is_mac(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() != 17 {
        return false;
    }
    let well_formed = bytes.iter().enumerate().all(|(i, &b)| {
        if i % 3 == 2 {
            b == b':'
        } else {
            b.is_ascii_hexdigit()
        }
    });
    well_formed
        && value
            .bytes()
            .any(|b| matches!(b, b'1'..=b'9' | b'a'..=b'f' | b'A'..=b'F'))
}

fn is_serial(value: &str) -> bool {
    (1..=128).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-'))
}

fn digest(uuid: &str, mac: &str, serial: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"aetheros-hwid-v1\0");
    hasher.update(uuid.as_bytes());
    hasher.update(b"\0");
    hasher.update(mac.as_bytes());
    hasher.update(b"\0");
    hasher.update(serial.as_bytes());
    hasher.finalize().iter().fold(String::new(), |mut hex, b| {
        let _ = write!(hex, "{b:02x}");
        hex
    })
}
