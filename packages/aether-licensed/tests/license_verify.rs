// SPDX-License-Identifier: Apache-2.0
//! Ed25519 verification and payload schema tests. Written before implementation.
mod common;

use aether_licensed::license::{LicenseError, MAX_TOKEN_BYTES, Payload, parse_and_verify};
use common::{b64, other_key, payload_value, signing_key, token_for};
use serde_json::json;

fn verify(token: &str) -> Result<Payload, LicenseError> {
    parse_and_verify(token, &signing_key().verifying_key())
}

fn expect_schema(mutate: impl FnOnce(&mut serde_json::Value)) {
    let mut payload = payload_value();
    mutate(&mut payload);
    let result = verify(&token_for(&payload, &signing_key()));
    assert!(
        matches!(result, Err(LicenseError::Schema(_))),
        "expected schema error, got {result:?}"
    );
}

#[test]
fn valid_signature_yields_payload() {
    let payload = verify(&token_for(&payload_value(), &signing_key())).expect("valid licence");
    assert_eq!(payload.license_id, "lic-0001");
    assert_eq!(payload.tenant_id, "tenant-acme");
    assert_eq!(payload.oem_slug, "acme-oem");
    assert_eq!(payload.max_seats, 25);
    assert_eq!(
        payload.feature_flags,
        vec!["ai-assistant", "fleet-reporting"]
    );
    assert!(payload.hardware_hash.is_none());
}

#[test]
fn tampered_payload_with_original_signature_is_rejected() {
    let token = token_for(&payload_value(), &signing_key());
    let parts: Vec<&str> = token.split('.').collect();
    let mut forged = payload_value();
    forged["max_seats"] = json!(5000);
    let forged_token = format!(
        "{}.{}.{}",
        parts[0],
        b64(&serde_json::to_vec(&forged).unwrap()),
        parts[2]
    );
    assert!(matches!(
        verify(&forged_token),
        Err(LicenseError::SignatureInvalid)
    ));
}

#[test]
fn licence_signed_by_another_key_is_rejected() {
    let token = token_for(&payload_value(), &other_key());
    assert!(matches!(
        verify(&token),
        Err(LicenseError::SignatureInvalid)
    ));
}

#[test]
fn malformed_tokens_are_rejected() {
    for bad in [
        "",
        "AETHER1",
        "AETHER1.onlytwo",
        "NOTAETHER.e30.AAAA",
        "AETHER1.!!!.AAAA",
        "AETHER1..",
        "AETHER1.e30.c2hvcnQ",
    ] {
        assert!(verify(bad).is_err(), "accepted malformed token {bad:?}");
    }
}

#[test]
fn unknown_prefix_is_reported_as_such() {
    let token = token_for(&payload_value(), &signing_key()).replacen("AETHER1", "AETHER9", 1);
    assert!(matches!(verify(&token), Err(LicenseError::UnknownPrefix)));
}

#[test]
fn short_signature_is_malformed() {
    let token = token_for(&payload_value(), &signing_key());
    let parts: Vec<&str> = token.split('.').collect();
    let short = format!("{}.{}.{}", parts[0], parts[1], b64(&[0u8; 63]));
    assert!(matches!(verify(&short), Err(LicenseError::Malformed(_))));
}

#[test]
fn oversized_token_is_rejected_before_decoding() {
    let big = "A".repeat(MAX_TOKEN_BYTES + 1);
    assert!(matches!(verify(&big), Err(LicenseError::TooLarge)));
}

#[test]
fn expired_licence_still_verifies_expiry_is_state_policy() {
    let mut payload = payload_value();
    payload["expires_at"] = json!(1_000);
    payload["issued_at"] = json!(500);
    assert!(verify(&token_for(&payload, &signing_key())).is_ok());
}

#[test]
fn rejects_unknown_fields() {
    expect_schema(|p| p["debug"] = json!(true));
}

#[test]
fn rejects_missing_required_field() {
    expect_schema(|p| {
        p.as_object_mut().unwrap().remove("tenant_id");
    });
}

#[test]
fn rejects_injection_in_oem_slug() {
    expect_schema(|p| p["oem_slug"] = json!("Acme OEM; rm -rf /"));
}

#[test]
fn rejects_control_characters_in_licence_id() {
    expect_schema(|p| p["license_id"] = json!("lic\n0001"));
}

#[test]
fn rejects_zero_and_excessive_seats() {
    expect_schema(|p| p["max_seats"] = json!(0));
    expect_schema(|p| p["max_seats"] = json!(100_001));
}

#[test]
fn rejects_inverted_validity_window() {
    expect_schema(|p| {
        p["issued_at"] = json!(2_000_000_000i64);
        p["expires_at"] = json!(1_900_000_000i64);
    });
}

#[test]
fn rejects_bad_feature_flag_names() {
    expect_schema(|p| p["feature_flags"] = json!(["Bad Flag"]));
    let many: Vec<String> = (0..65).map(|i| format!("flag-{i}")).collect();
    expect_schema(|p| p["feature_flags"] = json!(many));
}

#[test]
fn rejects_malformed_hardware_hash() {
    expect_schema(|p| p["hardware_hash"] = json!("xyz"));
    expect_schema(|p| p["hardware_hash"] = json!("A".repeat(64)));
}

#[test]
fn hardware_hash_is_optional_and_accepted_when_well_formed() {
    let mut payload = payload_value();
    payload["hardware_hash"] = json!("ab".repeat(32));
    let parsed = verify(&token_for(&payload, &signing_key())).expect("valid hash");
    assert_eq!(
        parsed.hardware_hash.as_deref(),
        Some("ab".repeat(32).as_str())
    );
}

#[test]
fn feature_flags_default_to_empty_when_absent() {
    let mut payload = payload_value();
    payload.as_object_mut().unwrap().remove("feature_flags");
    let parsed = verify(&token_for(&payload, &signing_key())).expect("valid licence");
    assert!(parsed.feature_flags.is_empty());
}
