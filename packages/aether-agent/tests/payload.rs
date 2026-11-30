// SPDX-License-Identifier: Apache-2.0
//! Heartbeat payload allowlist and validation. Written before implementation (TDD).
mod common;

use aether_agent::payload::{FIELDS, HeartbeatPayload, PayloadError};
use serde_json::Value;

fn sample() -> HeartbeatPayload {
    HeartbeatPayload::new(
        "a".repeat(64),
        Some("lic-0001".into()),
        "1.0".into(),
        Some("acme-oem".into()),
        "oem-acme".into(),
        12345,
        0.52,
        75,
        42,
        "licensed".into(),
        Some(1_800_000_000),
    )
    .unwrap()
}

#[test]
fn payload_has_exactly_the_allowlisted_fields() {
    let value: Value = serde_json::to_value(sample()).unwrap();
    let mut keys: Vec<String> = value.as_object().unwrap().keys().cloned().collect();
    keys.sort();
    let mut expected: Vec<String> = FIELDS.iter().map(ToString::to_string).collect();
    expected.sort();
    assert_eq!(keys, expected);
    assert_eq!(FIELDS.len(), 11);
}

#[test]
fn no_field_name_suggests_personal_or_activity_data() {
    let forbidden = [
        "path", "file", "user", "home", "history", "network", "traffic", "bytes", "prompt", "ip",
        "mac", "hostname", "serial", "command", "log", "email", "name",
    ];
    for field in FIELDS {
        for bad in forbidden {
            assert!(
                !field.contains(bad),
                "field {field} looks like it carries {bad}"
            );
        }
    }
}

#[test]
fn rejects_values_that_look_like_paths_or_identities() {
    let fp = "a".repeat(64);
    let bad_os = HeartbeatPayload::new(
        fp.clone(),
        None,
        "/home/alice".into(),
        None,
        "unset".into(),
        1,
        0.1,
        1,
        1,
        "unlicensed".into(),
        None,
    );
    assert!(matches!(bad_os, Err(PayloadError::Field("os_version"))));
    let bad_oem = HeartbeatPayload::new(
        fp.clone(),
        None,
        "1.0".into(),
        Some("alice@host".into()),
        "unset".into(),
        1,
        0.1,
        1,
        1,
        "unlicensed".into(),
        None,
    );
    assert!(matches!(bad_oem, Err(PayloadError::Field("oem_slug"))));
    let bad_lic = HeartbeatPayload::new(
        fp,
        Some("a b".into()),
        "1.0".into(),
        None,
        "unset".into(),
        1,
        0.1,
        1,
        1,
        "unlicensed".into(),
        None,
    );
    assert!(matches!(bad_lic, Err(PayloadError::Field("license_id"))));
}

#[test]
fn apt_channel_must_be_canary_stable_oem_slug_or_unset() {
    for ok in ["canary", "stable", "oem-acme", "unset"] {
        assert!(build_with_channel(ok).is_ok(), "{ok} rejected");
    }
    for bad in [
        "nightly",
        "../stable",
        "oem-",
        "OEM-acme",
        "oem-a/b",
        "stable;rm",
    ] {
        assert!(
            matches!(
                build_with_channel(bad),
                Err(PayloadError::Field("apt_channel"))
            ),
            "{bad} accepted"
        );
    }
}

fn build_with_channel(channel: &str) -> Result<HeartbeatPayload, PayloadError> {
    HeartbeatPayload::new(
        "a".repeat(64),
        None,
        "1.0".into(),
        None,
        channel.into(),
        1,
        0.1,
        1,
        1,
        "unlicensed".into(),
        None,
    )
}

#[test]
fn numeric_fields_are_range_checked() {
    let fp = "a".repeat(64);
    let mk = |load: f64, ram: u8, disk: u8, uptime: u64| {
        HeartbeatPayload::new(
            fp.clone(),
            None,
            "1.0".into(),
            None,
            "unset".into(),
            uptime,
            load,
            ram,
            disk,
            "unlicensed".into(),
            None,
        )
    };
    assert!(matches!(
        mk(-0.1, 1, 1, 1),
        Err(PayloadError::Field("cpu_load_avg"))
    ));
    assert!(matches!(
        mk(f64::NAN, 1, 1, 1),
        Err(PayloadError::Field("cpu_load_avg"))
    ));
    assert!(matches!(
        mk(1.0, 101, 1, 1),
        Err(PayloadError::Field("ram_used_pct"))
    ));
    assert!(matches!(
        mk(1.0, 1, 101, 1),
        Err(PayloadError::Field("disk_used_pct"))
    ));
    assert!(matches!(
        mk(1.0, 1, 1, 10 * 366 * 86_400),
        Err(PayloadError::Field("uptime_sec"))
    ));
}

#[test]
fn fingerprint_must_be_64_lowercase_hex() {
    let bad = HeartbeatPayload::new(
        "ABC".into(),
        None,
        "1.0".into(),
        None,
        "unset".into(),
        1,
        0.1,
        1,
        1,
        "unlicensed".into(),
        None,
    );
    assert!(matches!(
        bad,
        Err(PayloadError::Field("device_fingerprint_hash"))
    ));
}

#[test]
fn license_status_is_a_closed_set() {
    for ok in ["licensed", "grace", "degraded", "unlicensed"] {
        assert!(
            HeartbeatPayload::new(
                "a".repeat(64),
                None,
                "1.0".into(),
                None,
                "unset".into(),
                1,
                0.1,
                1,
                1,
                ok.into(),
                None
            )
            .is_ok()
        );
    }
    assert!(
        HeartbeatPayload::new(
            "a".repeat(64),
            None,
            "1.0".into(),
            None,
            "unset".into(),
            1,
            0.1,
            1,
            1,
            "pirated".into(),
            None
        )
        .is_err()
    );
}

#[test]
fn parsing_rejects_unknown_fields_such_as_hostname() {
    let text = r#"{"device_fingerprint_hash":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","license_id":null,"os_version":"1.0","oem_slug":null,"apt_channel":"unset","uptime_sec":1,"cpu_load_avg":0.1,"ram_used_pct":1,"disk_used_pct":1,"license_status":"unlicensed","last_apt_update":null,"hostname":"alice-laptop"}"#;
    assert!(HeartbeatPayload::from_json(text).is_err());
}
