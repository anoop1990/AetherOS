// SPDX-License-Identifier: Apache-2.0
//! APT channel switcher: validated names, trusted URIs, exact deb822 output. Written before implementation (TDD).
mod common;

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};

use aether_agent::channel::{BrandApt, Channel, ChannelError, current_suite, write_channel};

fn brand() -> BrandApt {
    BrandApt {
        channel_base_url: "https://apt.aetheros.example/repo".into(),
        keyring_path: "/usr/share/keyrings/aetheros-archive-keyring.gpg".into(),
    }
}

#[test]
fn accepts_only_canary_stable_or_an_oem_slug() {
    for ok in ["canary", "stable", "oem-acme", "oem-acme-2"] {
        assert!(Channel::parse(ok).is_ok(), "{ok} rejected");
    }
    for bad in [
        "",
        "oem-",
        "OEM-acme",
        "oem-../x",
        "../stable",
        "stable;rm",
        "oem-a/b",
        "nightly",
        &format!("oem-{}", "a".repeat(40)),
    ] {
        assert!(Channel::parse(bad).is_err(), "{bad:?} accepted");
    }
}

#[test]
fn brand_uris_must_be_plain_https() {
    let mut b = brand();
    for bad in [
        "http://apt.example/repo",
        "https://user:pw@apt.example/repo",
        "https://apt.example/repo x",
        "file:///etc",
    ] {
        b.channel_base_url = bad.into();
        assert!(
            matches!(b.validate(), Err(ChannelError::Brand(_))),
            "{bad} accepted"
        );
    }
}

#[test]
fn keyring_must_live_in_the_keyring_directory() {
    let mut b = brand();
    b.keyring_path = "/etc/passwd".into();
    assert!(b.validate().is_err());
    b.keyring_path = "/usr/share/keyrings/../../../etc/shadow".into();
    assert!(b.validate().is_err());
}

#[test]
fn writes_the_exact_deb822_stanza_with_mode_0644() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir
        .path()
        .join("etc/apt/sources.list.d/aetheros-channel.sources");
    write_channel(&target, &Channel::parse("stable").unwrap(), &brand(), 0).unwrap();
    let expected = "# Managed by aether-agent. Do not edit.\nTypes: deb\nURIs: https://apt.aetheros.example/repo\nSuites: stable\nComponents: main\nSigned-By: /usr/share/keyrings/aetheros-archive-keyring.gpg\n";
    assert_eq!(fs::read_to_string(&target).unwrap(), expected);
    assert_eq!(
        fs::metadata(&target).unwrap().permissions().mode() & 0o777,
        0o644
    );
}

#[test]
fn oem_channel_maps_to_its_own_suite_name() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("aetheros-channel.sources");
    write_channel(&target, &Channel::parse("oem-acme").unwrap(), &brand(), 0).unwrap();
    assert!(
        fs::read_to_string(&target)
            .unwrap()
            .contains("Suites: oem-acme\n")
    );
}

#[test]
fn only_root_may_change_the_channel() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("aetheros-channel.sources");
    let err =
        write_channel(&target, &Channel::parse("stable").unwrap(), &brand(), 1000).unwrap_err();
    assert!(matches!(err, ChannelError::NotRoot));
    assert!(!target.exists());
}

#[test]
fn refuses_to_overwrite_a_symlink() {
    let dir = tempfile::tempdir().unwrap();
    let victim = dir.path().join("victim");
    fs::write(&victim, "keep").unwrap();
    let target = dir.path().join("aetheros-channel.sources");
    symlink(&victim, &target).unwrap();
    assert!(write_channel(&target, &Channel::parse("stable").unwrap(), &brand(), 0).is_err());
    assert_eq!(fs::read_to_string(&victim).unwrap(), "keep");
}

#[test]
fn current_suite_reads_back_what_was_written() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("aetheros-channel.sources");
    assert_eq!(current_suite(&target), None);
    write_channel(&target, &Channel::parse("canary").unwrap(), &brand(), 0).unwrap();
    assert_eq!(current_suite(&target).as_deref(), Some("canary"));
}
