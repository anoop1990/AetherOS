// SPDX-License-Identifier: Apache-2.0
//! aether-lic command-line behaviour. Written before implementation.
mod common;

use std::fs;
use std::process::{Command, Output};

use common::{payload_value, signing_key, token_for};

fn lic() -> Command {
    Command::new(env!("CARGO_BIN_EXE_aether-lic"))
}

fn run(cmd: &mut Command) -> Output {
    cmd.output().expect("run aether-lic")
}

fn public_key_file(dir: &std::path::Path) -> std::path::PathBuf {
    let path = dir.join("test-root.pub");
    let hex: String =
        signing_key()
            .verifying_key()
            .as_bytes()
            .iter()
            .fold(String::new(), |mut hex, b| {
                use std::fmt::Write;
                let _ = write!(hex, "{b:02x}");
                hex
            });
    fs::write(&path, format!("{hex}\n")).unwrap();
    path
}

#[test]
fn status_without_any_licence_exits_zero_and_keeps_local_access() {
    let dir = tempfile::tempdir().unwrap();
    let out = run(lic()
        .args(["status", "--local", "--json"])
        .arg("--license")
        .arg(dir.path().join("absent.lic"))
        .arg("--anchor")
        .arg(dir.path().join(".clock_anchor"))
        .arg("--sysroot")
        .arg(dir.path()));
    assert!(
        out.status.success(),
        "status must never fail the user: {out:?}"
    );
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["status"], "unlicensed");
    assert_eq!(json["reason"], "no_license");
    assert_eq!(json["local_access"], true);
}

#[test]
fn status_rejects_a_licence_signed_by_an_unknown_root() {
    let dir = tempfile::tempdir().unwrap();
    let licence = dir.path().join("license.lic");
    fs::write(&licence, token_for(&payload_value(), &signing_key())).unwrap();
    let out = run(lic()
        .args(["status", "--local", "--json"])
        .arg("--license")
        .arg(&licence)
        .arg("--anchor")
        .arg(dir.path().join(".clock_anchor"))
        .arg("--sysroot")
        .arg(dir.path()));
    assert!(out.status.success());
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["status"], "unlicensed");
    assert_eq!(json["reason"], "bad_signature");
}

#[test]
fn verify_accepts_a_licence_under_the_supplied_public_key() {
    let dir = tempfile::tempdir().unwrap();
    let licence = dir.path().join("license.lic");
    fs::write(&licence, token_for(&payload_value(), &signing_key())).unwrap();
    let pubkey = public_key_file(dir.path());
    let out = run(lic()
        .arg("verify")
        .arg("--public-key")
        .arg(&pubkey)
        .arg(&licence));
    assert!(out.status.success(), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stdout).contains("valid"));
    assert!(String::from_utf8_lossy(&out.stdout).contains("acme-oem"));
}

#[test]
fn verify_rejects_a_forged_licence_with_exit_two() {
    let dir = tempfile::tempdir().unwrap();
    let licence = dir.path().join("license.lic");
    fs::write(&licence, token_for(&payload_value(), &common::other_key())).unwrap();
    let pubkey = public_key_file(dir.path());
    let out = run(lic()
        .arg("verify")
        .arg("--public-key")
        .arg(&pubkey)
        .arg(&licence));
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("signature"));
}

#[test]
fn install_refuses_a_licence_the_embedded_root_did_not_sign() {
    let dir = tempfile::tempdir().unwrap();
    let licence = dir.path().join("license.lic");
    fs::write(&licence, token_for(&payload_value(), &signing_key())).unwrap();
    let dest = dir.path().join("installed.lic");
    let out = run(lic().arg("install").arg(&licence).arg("--dest").arg(&dest));
    assert_ne!(out.status.code(), Some(0));
    assert!(
        !dest.exists(),
        "nothing may be written for an unverified licence"
    );
}

#[test]
fn unknown_subcommand_is_a_usage_error() {
    let out = run(lic().arg("frobnicate"));
    assert_eq!(out.status.code(), Some(2));
}
