// SPDX-License-Identifier: Apache-2.0
//! Licence token format, payload schema and Ed25519 verification.
//!
//! Token layout: `AETHER1.<base64url(payload JSON)>.<base64url(signature)>`.
//! The signature covers the exact payload bytes, so no JSON canonicalisation
//! is needed. The signature is checked before the payload is parsed.

use std::fmt;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::Deserialize;

pub const PREFIX: &str = "AETHER1";
pub const MAX_TOKEN_BYTES: usize = 16 * 1024;
const MAX_PAYLOAD_BYTES: usize = 8 * 1024;
const SIGNATURE_BYTES: usize = 64;
pub const MAX_SEATS: u32 = 100_000;
const MAX_FEATURES: usize = 64;

/// Licence payload. Unknown fields are rejected so a newer issuer cannot
/// silently add meaning that this client ignores.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Payload {
    pub license_id: String,
    pub tenant_id: String,
    pub oem_slug: String,
    pub max_seats: u32,
    pub issued_at: i64,
    pub expires_at: i64,
    #[serde(default)]
    pub hardware_hash: Option<String>,
    #[serde(default)]
    pub feature_flags: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LicenseError {
    TooLarge,
    Malformed(&'static str),
    UnknownPrefix,
    Encoding,
    SignatureInvalid,
    Schema(String),
}

impl fmt::Display for LicenseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge => write!(f, "licence token is too large"),
            Self::Malformed(what) => write!(f, "licence token is malformed: {what}"),
            Self::UnknownPrefix => write!(f, "licence token has an unknown format prefix"),
            Self::Encoding => write!(f, "licence token is not valid base64url"),
            Self::SignatureInvalid => write!(f, "licence signature verification failed"),
            Self::Schema(why) => write!(f, "licence payload is invalid: {why}"),
        }
    }
}

impl std::error::Error for LicenseError {}

fn schema(msg: impl Into<String>) -> LicenseError {
    LicenseError::Schema(msg.into())
}

impl Payload {
    /// Check every field against its allowlist. Runs after signature verification.
    pub fn validate(&self) -> Result<(), LicenseError> {
        check_identifier("license_id", &self.license_id)?;
        check_identifier("tenant_id", &self.tenant_id)?;
        check_slug(&self.oem_slug)?;
        if self.max_seats == 0 || self.max_seats > MAX_SEATS {
            return Err(schema("max_seats is out of range"));
        }
        if self.issued_at < 0 || self.issued_at > self.expires_at {
            return Err(schema("validity window is invalid"));
        }
        if let Some(hash) = &self.hardware_hash {
            if !is_lower_hex_64(hash) {
                return Err(schema("hardware_hash must be 64 lowercase hex digits"));
            }
        }
        if self.feature_flags.len() > MAX_FEATURES {
            return Err(schema("too many feature flags"));
        }
        self.feature_flags
            .iter()
            .try_for_each(|flag| check_flag(flag))
    }
}

fn check_identifier(field: &str, value: &str) -> Result<(), LicenseError> {
    let len_ok = (1..=64).contains(&value.len());
    let chars_ok = value.bytes().enumerate().all(|(i, b)| {
        if i == 0 {
            b.is_ascii_alphanumeric()
        } else {
            b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-')
        }
    });
    if len_ok && chars_ok {
        Ok(())
    } else {
        Err(schema(format!("{field} is not a valid identifier")))
    }
}

fn check_slug(value: &str) -> Result<(), LicenseError> {
    let ok = (2..=32).contains(&value.len())
        && value.as_bytes()[0].is_ascii_lowercase()
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !value.ends_with('-')
        && !value.contains("--");
    if ok {
        Ok(())
    } else {
        Err(schema("oem_slug is not a valid slug"))
    }
}

fn check_flag(value: &str) -> Result<(), LicenseError> {
    let ok = (1..=48).contains(&value.len())
        && value.as_bytes()[0].is_ascii_lowercase()
        && value.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'.' | b'-')
        });
    if ok {
        Ok(())
    } else {
        Err(schema(format!("feature flag {value:?} is not valid")))
    }
}

fn is_lower_hex_64(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Issuer side: produce a token for `payload_json` signed with `key`.
pub fn sign_payload(payload_json: &[u8], key: &SigningKey) -> String {
    let signature = key.sign(payload_json);
    format!(
        "{PREFIX}.{}.{}",
        URL_SAFE_NO_PAD.encode(payload_json),
        URL_SAFE_NO_PAD.encode(signature.to_bytes())
    )
}

/// Verify `token` against `key` and return its validated payload.
pub fn parse_and_verify(token: &str, key: &VerifyingKey) -> Result<Payload, LicenseError> {
    if token.len() > MAX_TOKEN_BYTES {
        return Err(LicenseError::TooLarge);
    }
    let parts: Vec<&str> = token.split('.').collect();
    let [prefix, body, sig_b64] = parts.as_slice() else {
        return Err(LicenseError::Malformed("expected three segments"));
    };
    if *prefix != PREFIX {
        return Err(LicenseError::UnknownPrefix);
    }
    let payload_bytes = URL_SAFE_NO_PAD
        .decode(body)
        .map_err(|_| LicenseError::Encoding)?;
    let sig_bytes = URL_SAFE_NO_PAD
        .decode(sig_b64)
        .map_err(|_| LicenseError::Encoding)?;
    if payload_bytes.len() > MAX_PAYLOAD_BYTES {
        return Err(LicenseError::TooLarge);
    }
    if sig_bytes.len() != SIGNATURE_BYTES {
        return Err(LicenseError::Malformed("signature length"));
    }
    let signature =
        Signature::from_slice(&sig_bytes).map_err(|_| LicenseError::Malformed("signature"))?;
    key.verify_strict(&payload_bytes, &signature)
        .map_err(|_| LicenseError::SignatureInvalid)?;

    let payload: Payload =
        serde_json::from_slice(&payload_bytes).map_err(|e| LicenseError::Schema(e.to_string()))?;
    payload.validate()?;
    Ok(payload)
}
