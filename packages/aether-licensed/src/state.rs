// SPDX-License-Identifier: Apache-2.0
//! Licence state machine: grace period, degradation and local-access policy.
//!
//! Rules:
//! * `local_access` is always true. Nothing here blocks files or login.
//! * A licence problem only changes which paid `features` are enabled.
//! * Expiry starts a 14-day grace period with features still enabled.
//! * After grace, paid features are withdrawn. Base functions remain.

use crate::clock::ClockVerdict;
use crate::license::{LicenseError, Payload};

pub const GRACE_SECS: i64 = 14 * 86_400;
const DAY_SECS: i64 = 86_400;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    NoLicense,
    BadSignature,
    InvalidLicense,
    Expired,
    ClockRollback,
    ClockTampered,
    HardwareMismatch,
    FingerprintUnavailable,
}

impl Reason {
    pub fn code(self) -> &'static str {
        match self {
            Self::NoLicense => "no_license",
            Self::BadSignature => "bad_signature",
            Self::InvalidLicense => "invalid_license",
            Self::Expired => "expired",
            Self::ClockRollback => "clock_rollback",
            Self::ClockTampered => "clock_tampered",
            Self::HardwareMismatch => "hardware_mismatch",
            Self::FingerprintUnavailable => "fingerprint_unavailable",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Licensed,
    Grace,
    Degraded(Reason),
    Unlicensed(Reason),
}

impl Status {
    pub fn code(self) -> &'static str {
        match self {
            Self::Licensed => "licensed",
            Self::Grace => "grace",
            Self::Degraded(_) => "degraded",
            Self::Unlicensed(_) => "unlicensed",
        }
    }
}

/// What the service found on disk before policy is applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LicenseState {
    Absent,
    Invalid(LicenseError),
    Valid(Payload),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Evaluation {
    pub status: Status,
    pub features: Vec<String>,
    pub local_access: bool,
    pub grace_days_left: Option<i64>,
    pub max_seats: Option<u32>,
    pub oem_slug: Option<String>,
}

impl Evaluation {
    fn bare(status: Status, features: Vec<String>) -> Self {
        Self {
            status,
            features,
            local_access: true,
            grace_days_left: None,
            max_seats: None,
            oem_slug: None,
        }
    }
}

fn reason_for(error: &LicenseError) -> Reason {
    match error {
        LicenseError::SignatureInvalid => Reason::BadSignature,
        _ => Reason::InvalidLicense,
    }
}

/// Apply policy to the licence, clock and hardware observations.
///
/// `hwid` is the SHA-256 fingerprint of this machine, or `None` if it could not be read.
pub fn evaluate(
    license: LicenseState,
    now: i64,
    clock: &ClockVerdict,
    hwid: Option<&str>,
) -> Evaluation {
    let payload = match license {
        LicenseState::Absent => {
            return Evaluation::bare(Status::Unlicensed(Reason::NoLicense), Vec::new());
        }
        LicenseState::Invalid(error) => {
            return Evaluation::bare(Status::Unlicensed(reason_for(&error)), Vec::new());
        }
        LicenseState::Valid(payload) => payload,
    };

    let mut eval = Evaluation::bare(Status::Licensed, payload.feature_flags.clone());
    eval.max_seats = Some(payload.max_seats);
    eval.oem_slug = Some(payload.oem_slug.clone());

    match clock {
        ClockVerdict::RollbackDetected { .. } => return degrade(eval, Reason::ClockRollback),
        ClockVerdict::Tampered => return degrade(eval, Reason::ClockTampered),
        ClockVerdict::Ok => {}
    }
    if let Some(expected) = &payload.hardware_hash {
        match hwid {
            None => return degrade(eval, Reason::FingerprintUnavailable),
            Some(actual) if actual != expected => return degrade(eval, Reason::HardwareMismatch),
            Some(_) => {}
        }
    }

    if now < payload.expires_at {
        return eval;
    }
    let grace_end = payload.expires_at.saturating_add(GRACE_SECS);
    if now < grace_end {
        let remaining = grace_end.saturating_sub(now);
        eval.status = Status::Grace;
        eval.grace_days_left = Some((remaining + DAY_SECS - 1) / DAY_SECS);
        return eval;
    }
    degrade(eval, Reason::Expired)
}

fn degrade(mut eval: Evaluation, reason: Reason) -> Evaluation {
    eval.status = Status::Degraded(reason);
    eval.features.clear();
    eval
}
