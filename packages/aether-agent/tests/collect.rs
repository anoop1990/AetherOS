// SPDX-License-Identifier: Apache-2.0
//! Collection reads only the allowlisted sources. Written before implementation (TDD).
mod common;

use std::time::{Duration, UNIX_EPOCH};

use aether_agent::collect::{CommandRunner, Inputs, collect};
use aether_agent::payload::FIELDS;
use aether_licensed::hwid;
use ed25519_dalek::VerifyingKey;

struct FakeDf;
impl CommandRunner for FakeDf {
    fn df_root(&self) -> std::io::Result<String> {
        Ok(
            "Filesystem 1024-blocks Used Available Capacity Mounted on\n/dev/vda 100 42 58 42% /\n"
                .into(),
        )
    }
}

fn inputs(root: &std::path::Path) -> Inputs {
    Inputs {
        sysroot: root.to_path_buf(),
        license: root.join("etc/aetheros/license.lic"),
        anchor: root.join("var/lib/aetheros/.clock_anchor"),
        channel_file: root.join("etc/apt/sources.list.d/aetheros-channel.sources"),
        apt_stamp: root.join("var/lib/apt/periodic/update-success-stamp"),
        key: test_public_key(),
        now: common::NOW,
        commands: Box::new(FakeDf),
    }
}

fn test_public_key() -> VerifyingKey {
    common::test_key().verifying_key()
}

#[test]
fn collects_every_field_from_the_allowlisted_sources() {
    let dir = tempfile::tempdir().unwrap();
    common::make_system(dir.path());
    let stamp = dir.path().join("var/lib/apt/periodic/update-success-stamp");
    common::write(&stamp, "");
    std::fs::File::options()
        .write(true)
        .open(&stamp)
        .unwrap()
        .set_modified(UNIX_EPOCH + Duration::from_secs(1_799_000_000))
        .unwrap();

    let p = collect(&inputs(dir.path())).unwrap();
    assert_eq!(
        p.device_fingerprint_hash,
        hwid::collect(dir.path()).unwrap().hash_hex
    );
    assert_eq!(p.license_id.as_deref(), Some("lic-0001"));
    assert_eq!(p.oem_slug.as_deref(), Some("acme-oem"));
    assert_eq!(p.os_version, "1.0");
    assert_eq!(p.apt_channel, "stable");
    assert_eq!(p.uptime_sec, 12345);
    assert!((p.cpu_load_avg - 0.52).abs() < 1e-9);
    assert_eq!(p.ram_used_pct, 75);
    assert_eq!(p.disk_used_pct, 42);
    assert_eq!(p.license_status, "licensed");
    assert_eq!(p.last_apt_update, Some(1_799_000_000));
}

#[test]
fn missing_licence_gives_null_identity_and_unlicensed_status() {
    let dir = tempfile::tempdir().unwrap();
    common::make_system(dir.path());
    std::fs::remove_file(dir.path().join("etc/aetheros/license.lic")).unwrap();
    let p = collect(&inputs(dir.path())).unwrap();
    assert_eq!(p.license_id, None);
    assert_eq!(p.oem_slug, None);
    assert_eq!(p.license_status, "unlicensed");
}

#[test]
fn missing_required_source_is_an_error_not_a_guess() {
    let dir = tempfile::tempdir().unwrap();
    common::make_system(dir.path());
    std::fs::remove_file(dir.path().join("proc/loadavg")).unwrap();
    assert!(collect(&inputs(dir.path())).is_err());
}

#[test]
fn absent_channel_file_reports_unset_and_absent_stamp_reports_null() {
    let dir = tempfile::tempdir().unwrap();
    common::make_system(dir.path());
    std::fs::remove_file(
        dir.path()
            .join("etc/apt/sources.list.d/aetheros-channel.sources"),
    )
    .unwrap();
    let p = collect(&inputs(dir.path())).unwrap();
    assert_eq!(p.apt_channel, "unset");
    assert_eq!(p.last_apt_update, None);
}

#[test]
fn the_payload_contains_no_value_from_paths_users_or_history() {
    let dir = tempfile::tempdir().unwrap();
    common::make_system(dir.path());
    // Plant personal data in places the collector must never read.
    common::write(
        &dir.path().join("home/alice/.bash_history"),
        "ssh secret@10.0.0.9\ncat ~/private.txt\n",
    );
    common::write(&dir.path().join("home/alice/notes.txt"), "salary 123456\n");
    let text = serde_json::to_string(&collect(&inputs(dir.path())).unwrap()).unwrap();
    for needle in [
        "alice",
        "bash_history",
        "secret",
        "10.0.0.9",
        "salary",
        "private.txt",
        "/home",
        "AetherOS\"",
    ] {
        assert!(!text.contains(needle), "payload leaked {needle}: {text}");
    }
    assert_eq!(FIELDS.len(), 11);
}
