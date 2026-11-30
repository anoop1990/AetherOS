// SPDX-License-Identifier: Apache-2.0
//! The heartbeat payload: a closed set of fields, each validated before it can be sent.

use serde::{Deserialize, Serialize};

/// The complete allowlist, in serialisation order. Adding a field is a server-side change too.
pub const FIELDS: [&str; 11] = [
    "device_fingerprint_hash",
    "license_id",
    "os_version",
    "oem_slug",
    "apt_channel",
    "uptime_sec",
    "cpu_load_avg",
    "ram_used_pct",
    "disk_used_pct",
    "license_status",
    "last_apt_update",
];

const MAX_UPTIME_SEC: u64 = 10 * 365 * 86_400;
const MAX_TIMESTAMP: u64 = 4_102_444_800; // 2100-01-01
const LICENSE_STATUSES: [&str; 4] = ["licensed", "grace", "degraded", "unlicensed"];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HeartbeatPayload {
    pub device_fingerprint_hash: String,
    pub license_id: Option<String>,
    pub os_version: String,
    pub oem_slug: Option<String>,
    pub apt_channel: String,
    pub uptime_sec: u64,
    pub cpu_load_avg: f64,
    pub ram_used_pct: u8,
    pub disk_used_pct: u8,
    pub license_status: String,
    pub last_apt_update: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PayloadError {
    /// The named field failed validation.
    Field(&'static str),
    /// The JSON was not exactly the allowlisted shape.
    Shape(String),
}

impl std::fmt::Display for PayloadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Field(name) => write!(f, "payload field {name} is invalid"),
            Self::Shape(e) => write!(f, "payload shape is invalid: {e}"),
        }
    }
}

impl std::error::Error for PayloadError {}

impl HeartbeatPayload {
    /// Build and validate a payload. Every argument is checked against its rule.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        device_fingerprint_hash: String,
        license_id: Option<String>,
        os_version: String,
        oem_slug: Option<String>,
        apt_channel: String,
        uptime_sec: u64,
        cpu_load_avg: f64,
        ram_used_pct: u8,
        disk_used_pct: u8,
        license_status: String,
        last_apt_update: Option<u64>,
    ) -> Result<Self, PayloadError> {
        let p = Self {
            device_fingerprint_hash,
            license_id,
            os_version,
            oem_slug,
            apt_channel,
            uptime_sec,
            cpu_load_avg,
            ram_used_pct,
            disk_used_pct,
            license_status,
            last_apt_update,
        };
        p.validate()?;
        Ok(p)
    }

    /// Parse a payload from JSON. Unknown fields are refused, so smuggled data cannot pass.
    pub fn from_json(text: &str) -> Result<Self, PayloadError> {
        let p: Self = serde_json::from_str(text).map_err(|e| PayloadError::Shape(e.to_string()))?;
        p.validate()?;
        Ok(p)
    }

    pub fn validate(&self) -> Result<(), PayloadError> {
        if !is_hex64(&self.device_fingerprint_hash) {
            return Err(PayloadError::Field("device_fingerprint_hash"));
        }
        if let Some(id) = &self.license_id
            && !is_identifier(id, 64)
        {
            return Err(PayloadError::Field("license_id"));
        }
        if !is_identifier(&self.os_version, 32) {
            return Err(PayloadError::Field("os_version"));
        }
        if let Some(slug) = &self.oem_slug
            && !is_slug(slug)
        {
            return Err(PayloadError::Field("oem_slug"));
        }
        if !is_channel(&self.apt_channel) {
            return Err(PayloadError::Field("apt_channel"));
        }
        if self.uptime_sec > MAX_UPTIME_SEC {
            return Err(PayloadError::Field("uptime_sec"));
        }
        if !self.cpu_load_avg.is_finite() || !(0.0..=1024.0).contains(&self.cpu_load_avg) {
            return Err(PayloadError::Field("cpu_load_avg"));
        }
        if self.ram_used_pct > 100 {
            return Err(PayloadError::Field("ram_used_pct"));
        }
        if self.disk_used_pct > 100 {
            return Err(PayloadError::Field("disk_used_pct"));
        }
        if !LICENSE_STATUSES.contains(&self.license_status.as_str()) {
            return Err(PayloadError::Field("license_status"));
        }
        if self.last_apt_update.is_some_and(|t| t > MAX_TIMESTAMP) {
            return Err(PayloadError::Field("last_apt_update"));
        }
        Ok(())
    }
}

fn is_hex64(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Letters, digits, `.`, `_`, `-`; must start with a letter or digit.
fn is_identifier(s: &str, max: usize) -> bool {
    (1..=max).contains(&s.len())
        && s.bytes().next().is_some_and(|b| b.is_ascii_alphanumeric())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// OEM slug: 2 to 32 characters, lowercase, no leading, trailing or doubled hyphens.
pub fn is_slug(s: &str) -> bool {
    (2..=32).contains(&s.len())
        && s.as_bytes()[0].is_ascii_lowercase()
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !s.ends_with('-')
        && !s.contains("--")
}

fn is_channel(s: &str) -> bool {
    matches!(s, "canary" | "stable" | "unset") || s.strip_prefix("oem-").is_some_and(is_slug)
}
