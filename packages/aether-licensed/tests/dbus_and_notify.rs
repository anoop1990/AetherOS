// SPDX-License-Identifier: Apache-2.0
//! D-Bus status mapping, `sd_notify` readiness and interface constants. Written before implementation.
mod common;

use std::os::unix::net::UnixDatagram;
use std::time::Duration;

use aether_licensed::clock::ClockVerdict;
use aether_licensed::dbus::{BUS_NAME, INTERFACE, OBJECT_PATH, status_fields};
use aether_licensed::license::Payload;
use aether_licensed::service::notify_ready_to;
use aether_licensed::state::LicenseState;
use aether_licensed::state::{Evaluation, GRACE_SECS, Reason, Status, evaluate};
use common::{DAY, NOW};

fn licensed() -> Evaluation {
    let p = Payload {
        license_id: "lic-0001".into(),
        tenant_id: "tenant-acme".into(),
        oem_slug: "acme-oem".into(),
        max_seats: 25,
        issued_at: NOW - DAY,
        expires_at: NOW + 10 * DAY,
        hardware_hash: None,
        feature_flags: vec!["ai-assistant".into(), "fleet-reporting".into()],
    };
    evaluate(LicenseState::Valid(p), NOW, &ClockVerdict::Ok, None)
}

#[test]
fn interface_identity_matches_the_published_name() {
    assert_eq!(BUS_NAME, "org.aetheros.License1");
    assert_eq!(INTERFACE, "org.aetheros.License1");
    assert_eq!(OBJECT_PATH, "/org/aetheros/License1");
}

#[test]
fn licensed_status_fields_list_features_and_no_reason() {
    let fields = status_fields(&licensed());
    assert_eq!(fields["status"], "licensed");
    assert_eq!(fields["local_access"], "true");
    assert_eq!(fields["features"], "ai-assistant,fleet-reporting");
    assert_eq!(fields["reason"], "");
    assert_eq!(fields["oem_slug"], "acme-oem");
}

#[test]
fn grace_status_reports_days_left() {
    let p = Payload {
        license_id: "lic-0001".into(),
        tenant_id: "tenant-acme".into(),
        oem_slug: "acme-oem".into(),
        max_seats: 1,
        issued_at: NOW - DAY,
        expires_at: NOW,
        hardware_hash: None,
        feature_flags: vec!["ai-assistant".into()],
    };
    let eval = evaluate(LicenseState::Valid(p), NOW, &ClockVerdict::Ok, None);
    assert_eq!(eval.status, Status::Grace);
    let fields = status_fields(&eval);
    assert_eq!(fields["status"], "grace");
    assert_eq!(fields["grace_days_left"], "14");
    assert_eq!(GRACE_SECS, 14 * DAY);
}

#[test]
fn degraded_status_names_reason_and_empties_features() {
    let eval = evaluate(LicenseState::Absent, NOW, &ClockVerdict::Ok, None);
    let fields = status_fields(&eval);
    assert_eq!(fields["status"], "unlicensed");
    assert_eq!(fields["reason"], Reason::NoLicense.code());
    assert_eq!(fields["features"], "");
    assert_eq!(fields["local_access"], "true");
}

#[test]
fn sd_notify_sends_ready_to_the_named_socket() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notify.sock");
    let listener = UnixDatagram::bind(&path).unwrap();
    listener
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    notify_ready_to(&path).unwrap();
    let mut buf = [0u8; 64];
    let n = listener.recv(&mut buf).unwrap();
    assert_eq!(&buf[..n], b"READY=1");
}
