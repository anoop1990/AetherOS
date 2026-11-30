// SPDX-License-Identifier: Apache-2.0
//! `aether-agent inspect-payload` prints exactly what would be sent. Written before implementation (TDD).
mod common;

use std::process::Command;

use aether_agent::payload::FIELDS;

#[test]
fn inspect_payload_prints_the_exact_allowlisted_json() {
    let dir = tempfile::tempdir().unwrap();
    common::make_system(dir.path());
    let out = Command::new(env!("CARGO_BIN_EXE_aether-agent"))
        .args(["inspect-payload", "--sysroot"])
        .arg(dir.path())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let value: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let mut keys: Vec<&str> = value
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    let mut expected = FIELDS.to_vec();
    expected.sort_unstable();
    assert_eq!(keys, expected);
}

#[test]
fn inspect_payload_without_a_verifiable_licence_reports_null_identity() {
    // The shipped binary trusts only the embedded root. The test licence is signed by a test key,
    // so the agent must not claim any licence identity from it.
    let dir = tempfile::tempdir().unwrap();
    common::make_system(dir.path());
    let out = Command::new(env!("CARGO_BIN_EXE_aether-agent"))
        .args(["inspect-payload", "--sysroot"])
        .arg(dir.path())
        .output()
        .unwrap();
    let value: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(value["license_id"].is_null());
    assert_eq!(value["license_status"], "unlicensed");
}

#[test]
fn unknown_subcommand_is_a_usage_error() {
    let out = Command::new(env!("CARGO_BIN_EXE_aether-agent"))
        .arg("exfiltrate")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
}
