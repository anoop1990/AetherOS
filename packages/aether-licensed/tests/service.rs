// SPDX-License-Identifier: Apache-2.0
//! End-to-end service cycle, licence installation and read-only status. Written before implementation.
mod common;

use std::fs;
use std::path::PathBuf;

use aether_licensed::clock::{Anchor, AnchorPolicy, AnchorStore};
use aether_licensed::hwid;
use aether_licensed::service::{Paths, install_license, read_status, run_once};
use aether_licensed::state::{Reason, Status};
use common::{DAY, NOW, make_hw_tree, payload_value, signing_key, token_for};

struct Env {
    _dir: tempfile::TempDir,
    paths: Paths,
}

fn env() -> Env {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    fs::create_dir_all(root.join("etc")).unwrap();
    fs::create_dir_all(root.join("var")).unwrap();
    make_hw_tree(&root.join("sysroot"));
    let paths = Paths {
        license: root.join("etc/license.lic"),
        anchor: root.join("var/.clock_anchor"),
        sysroot: root.join("sysroot"),
    };
    Env { _dir: dir, paths }
}

fn write_license(paths: &Paths, payload: &serde_json::Value) {
    fs::write(&paths.license, token_for(payload, &signing_key())).unwrap();
}

fn hw_hash(paths: &Paths) -> String {
    hwid::collect(&paths.sysroot).unwrap().hash_hex
}

#[test]
fn valid_licence_bound_to_this_hardware_is_licensed_and_anchor_is_written() {
    let e = env();
    let mut payload = payload_value();
    payload["hardware_hash"] = serde_json::json!(hw_hash(&e.paths));
    write_license(&e.paths, &payload);

    let eval = run_once(&e.paths, &signing_key().verifying_key(), NOW, Some(NOW)).unwrap();
    assert_eq!(eval.status, Status::Licensed);
    let anchor = AnchorStore::new(e.paths.anchor.clone(), AnchorPolicy::Relaxed)
        .load()
        .unwrap();
    assert_eq!(anchor.high_water, NOW);
    assert_eq!(anchor.last_trusted_sync, Some(NOW));
}

#[test]
fn missing_licence_file_is_unlicensed_not_an_error() {
    let e = env();
    let eval = run_once(&e.paths, &signing_key().verifying_key(), NOW, None).unwrap();
    assert_eq!(eval.status, Status::Unlicensed(Reason::NoLicense));
    assert!(eval.local_access);
}

#[test]
fn offline_first_run_records_no_trusted_sync() {
    let e = env();
    write_license(&e.paths, &payload_value());
    run_once(&e.paths, &signing_key().verifying_key(), NOW, None).unwrap();
    let anchor = AnchorStore::new(e.paths.anchor.clone(), AnchorPolicy::Relaxed)
        .load()
        .unwrap();
    assert_eq!(anchor.last_trusted_sync, None);
    assert_eq!(anchor.high_water, NOW);
}

#[test]
fn clock_rollback_degrades_and_never_lowers_the_anchor() {
    let e = env();
    write_license(&e.paths, &payload_value());
    let store = AnchorStore::new(e.paths.anchor.clone(), AnchorPolicy::Relaxed);
    store
        .save(&Anchor {
            high_water: NOW + 5 * DAY,
            last_trusted_sync: None,
        })
        .unwrap();

    let eval = run_once(&e.paths, &signing_key().verifying_key(), NOW, None).unwrap();
    assert_eq!(eval.status, Status::Degraded(Reason::ClockRollback));
    assert!(eval.local_access);
    assert_eq!(store.load().unwrap().high_water, NOW + 5 * DAY);
}

#[test]
fn tampered_licence_is_unlicensed_with_bad_signature() {
    let e = env();
    let token = token_for(&payload_value(), &signing_key());
    let parts: Vec<&str> = token.split('.').collect();
    let mut forged = payload_value();
    forged["max_seats"] = serde_json::json!(9999);
    let forged_token = format!(
        "{}.{}.{}",
        parts[0],
        common::b64(&serde_json::to_vec(&forged).unwrap()),
        parts[2]
    );
    fs::write(&e.paths.license, forged_token).unwrap();

    let eval = run_once(&e.paths, &signing_key().verifying_key(), NOW, None).unwrap();
    assert_eq!(eval.status, Status::Unlicensed(Reason::BadSignature));
}

#[test]
fn read_status_does_not_touch_the_anchor() {
    let e = env();
    write_license(&e.paths, &payload_value());
    let eval = read_status(&e.paths, &signing_key().verifying_key(), NOW).unwrap();
    assert_eq!(eval.status, Status::Licensed);
    assert!(
        !e.paths.anchor.exists(),
        "read-only status must not create the anchor"
    );
}

#[test]
fn install_writes_only_a_verified_licence_with_public_mode() {
    use std::os::unix::fs::PermissionsExt;
    let e = env();
    let dest: PathBuf = e.paths.license.clone();
    let token = token_for(&payload_value(), &signing_key());
    let payload = install_license(&token, &signing_key().verifying_key(), &dest).unwrap();
    assert_eq!(payload.license_id, "lic-0001");
    assert_eq!(fs::read_to_string(&dest).unwrap(), token);
    assert_eq!(
        fs::metadata(&dest).unwrap().permissions().mode() & 0o777,
        0o644
    );
}

#[test]
fn install_refuses_unsigned_or_foreign_licence_and_writes_nothing() {
    let e = env();
    let dest = e.paths.license.clone();
    let foreign = token_for(&payload_value(), &common::other_key());
    assert!(install_license(&foreign, &signing_key().verifying_key(), &dest).is_err());
    assert!(!dest.exists());
}

#[test]
fn expiry_moves_from_licensed_to_grace_across_runs() {
    let e = env();
    let mut payload = payload_value();
    payload["expires_at"] = serde_json::json!(NOW + DAY);
    write_license(&e.paths, &payload);
    let key = signing_key().verifying_key();
    assert_eq!(
        run_once(&e.paths, &key, NOW, Some(NOW)).unwrap().status,
        Status::Licensed
    );
    assert_eq!(
        run_once(&e.paths, &key, NOW + DAY, Some(NOW + DAY))
            .unwrap()
            .status,
        Status::Grace
    );
}
