// SPDX-License-Identifier: Apache-2.0
//! Grace period, degradation and local-access policy. Written before implementation.
mod common;

use aether_licensed::clock::ClockVerdict;
use aether_licensed::license::{LicenseError, Payload};
use aether_licensed::state::{Evaluation, GRACE_SECS, LicenseState, Reason, Status, evaluate};
use common::{DAY, NOW};

fn payload(expires_at: i64) -> Payload {
    Payload {
        license_id: "lic-0001".into(),
        tenant_id: "tenant-acme".into(),
        oem_slug: "acme-oem".into(),
        max_seats: 25,
        issued_at: NOW - 30 * DAY,
        expires_at,
        hardware_hash: None,
        feature_flags: vec!["ai-assistant".into()],
    }
}

fn run(license: LicenseState, now: i64) -> Evaluation {
    evaluate(license, now, &ClockVerdict::Ok, None)
}

#[test]
fn licensed_until_expiry_with_features_enabled() {
    let expires = NOW + 10 * DAY;
    let eval = run(LicenseState::Valid(payload(expires)), expires - 1);
    assert_eq!(eval.status, Status::Licensed);
    assert_eq!(eval.features, vec!["ai-assistant"]);
    assert_eq!(eval.grace_days_left, None);
    assert_eq!(eval.max_seats, Some(25));
    assert_eq!(eval.oem_slug.as_deref(), Some("acme-oem"));
}

#[test]
fn grace_begins_at_expiry_and_keeps_features() {
    let expires = NOW + 10 * DAY;
    let eval = run(LicenseState::Valid(payload(expires)), expires);
    assert_eq!(eval.status, Status::Grace);
    assert_eq!(eval.grace_days_left, Some(14));
    assert_eq!(eval.features, vec!["ai-assistant"]);
}

#[test]
fn grace_last_second_reports_one_day_left() {
    let expires = NOW + 10 * DAY;
    let eval = run(
        LicenseState::Valid(payload(expires)),
        expires + GRACE_SECS - 1,
    );
    assert_eq!(eval.status, Status::Grace);
    assert_eq!(eval.grace_days_left, Some(1));
}

#[test]
fn grace_ends_and_features_are_withdrawn_without_lockout() {
    let expires = NOW + 10 * DAY;
    let eval = run(LicenseState::Valid(payload(expires)), expires + GRACE_SECS);
    assert_eq!(eval.status, Status::Degraded(Reason::Expired));
    assert!(eval.features.is_empty());
    assert!(eval.local_access);
}

#[test]
fn absent_licence_is_unlicensed_but_not_locked_out() {
    let eval = run(LicenseState::Absent, NOW);
    assert_eq!(eval.status, Status::Unlicensed(Reason::NoLicense));
    assert!(eval.features.is_empty());
    assert!(eval.local_access);
}

#[test]
fn bad_signature_is_unlicensed_with_reason() {
    let eval = run(LicenseState::Invalid(LicenseError::SignatureInvalid), NOW);
    assert_eq!(eval.status, Status::Unlicensed(Reason::BadSignature));
    assert!(eval.local_access);
}

#[test]
fn malformed_licence_is_unlicensed_as_invalid() {
    let eval = run(
        LicenseState::Invalid(LicenseError::Schema("bad".into())),
        NOW,
    );
    assert_eq!(eval.status, Status::Unlicensed(Reason::InvalidLicense));
}

#[test]
fn clock_rollback_degrades_features_but_keeps_access() {
    let expires = NOW + 10 * DAY;
    let verdict = ClockVerdict::RollbackDetected {
        high_water: NOW + 5,
        observed: NOW,
    };
    let eval = evaluate(LicenseState::Valid(payload(expires)), NOW, &verdict, None);
    assert_eq!(eval.status, Status::Degraded(Reason::ClockRollback));
    assert!(eval.features.is_empty());
    assert!(eval.local_access);
}

#[test]
fn hardware_mismatch_degrades_features() {
    let mut p = payload(NOW + 10 * DAY);
    p.hardware_hash = Some("a".repeat(64));
    let eval = evaluate(
        LicenseState::Valid(p),
        NOW,
        &ClockVerdict::Ok,
        Some(&"b".repeat(64)),
    );
    assert_eq!(eval.status, Status::Degraded(Reason::HardwareMismatch));
    assert!(eval.features.is_empty());
    assert!(eval.local_access);
}

#[test]
fn missing_fingerprint_when_hash_required_degrades() {
    let mut p = payload(NOW + 10 * DAY);
    p.hardware_hash = Some("a".repeat(64));
    let eval = evaluate(LicenseState::Valid(p), NOW, &ClockVerdict::Ok, None);
    assert_eq!(
        eval.status,
        Status::Degraded(Reason::FingerprintUnavailable)
    );
    assert!(eval.local_access);
}

#[test]
fn matching_fingerprint_is_licensed() {
    let mut p = payload(NOW + 10 * DAY);
    p.hardware_hash = Some("c".repeat(64));
    let eval = evaluate(
        LicenseState::Valid(p),
        NOW,
        &ClockVerdict::Ok,
        Some(&"c".repeat(64)),
    );
    assert_eq!(eval.status, Status::Licensed);
}

#[test]
fn local_access_is_true_in_every_state() {
    let expires = NOW + 10 * DAY;
    let cases = [
        run(LicenseState::Absent, NOW),
        run(LicenseState::Invalid(LicenseError::SignatureInvalid), NOW),
        run(LicenseState::Valid(payload(expires)), expires - 1),
        run(LicenseState::Valid(payload(expires)), expires),
        run(LicenseState::Valid(payload(expires)), expires + GRACE_SECS),
        evaluate(
            LicenseState::Valid(payload(expires)),
            NOW,
            &ClockVerdict::Tampered,
            None,
        ),
    ];
    assert!(cases.iter().all(|e| e.local_access));
}

#[test]
fn tampered_clock_anchor_reports_its_own_reason() {
    let expires = NOW + 10 * DAY;
    let eval = evaluate(
        LicenseState::Valid(payload(expires)),
        NOW,
        &ClockVerdict::Tampered,
        None,
    );
    assert_eq!(eval.status, Status::Degraded(Reason::ClockTampered));
    assert_eq!(Reason::ClockTampered.code(), "clock_tampered");
    assert!(eval.features.is_empty());
    assert!(eval.local_access);
}
