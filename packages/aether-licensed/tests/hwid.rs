// SPDX-License-Identifier: Apache-2.0
//! Deterministic fingerprinting and sysfs/dev path safety. Written before implementation.
mod common;

use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;

use aether_licensed::hwid::{HwidError, collect};
use common::{MAC, SERIAL, UUID, make_hw_tree};

fn tree() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    make_hw_tree(dir.path());
    dir
}

#[test]
fn collects_uuid_physical_mac_and_disk_serial() {
    let dir = tree();
    let fp = collect(dir.path()).expect("fingerprint");
    assert_eq!(fp.product_uuid, UUID);
    assert_eq!(fp.mac, MAC);
    assert_eq!(fp.disk_serial, SERIAL);
    assert_eq!(fp.hash_hex.len(), 64);
    assert!(
        fp.hash_hex
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    );
}

#[test]
fn fingerprint_is_deterministic() {
    let dir = tree();
    assert_eq!(
        collect(dir.path()).unwrap().hash_hex,
        collect(dir.path()).unwrap().hash_hex
    );
}

#[test]
fn changing_the_mac_changes_the_hash() {
    let dir = tree();
    let before = collect(dir.path()).unwrap().hash_hex;
    fs::write(
        dir.path().join("sys/devices/pci/net/eth0/address"),
        "aa:bb:cc:dd:ee:99\n",
    )
    .unwrap();
    assert_ne!(collect(dir.path()).unwrap().hash_hex, before);
}

#[test]
fn changing_the_disk_serial_changes_the_hash() {
    let dir = tree();
    let before = collect(dir.path()).unwrap().hash_hex;
    fs::write(
        dir.path().join("sys/devices/pci/block/sda/device/serial"),
        "OTHER-SERIAL\n",
    )
    .unwrap();
    assert_ne!(collect(dir.path()).unwrap().hash_hex, before);
}

#[test]
fn virtual_nic_is_ignored_even_when_sorted_first() {
    let dir = tree();
    // "a-virt" sorts before "eth0" and has a MAC; it must still be skipped.
    let fp = collect(dir.path()).unwrap();
    assert_eq!(fp.mac, MAC);
}

#[test]
fn symlinked_net_entry_pointing_outside_sysfs_is_skipped() {
    let dir = tree();
    let outside = tempfile::tempdir().unwrap();
    fs::create_dir_all(outside.path().join("device")).unwrap();
    fs::write(outside.path().join("address"), "ff:ff:ff:ff:ff:fe\n").unwrap();
    symlink(outside.path(), dir.path().join("sys/class/net/a-evil")).unwrap();
    let fp = collect(dir.path()).unwrap();
    assert_eq!(
        fp.mac, MAC,
        "must not read a MAC through an escaping symlink"
    );
}

#[test]
fn all_zero_mac_is_not_a_usable_identifier() {
    let dir = tempfile::tempdir().unwrap();
    make_hw_tree(dir.path());
    fs::write(
        dir.path().join("sys/devices/pci/net/eth0/address"),
        "00:00:00:00:00:00\n",
    )
    .unwrap();
    assert!(matches!(collect(dir.path()), Err(HwidError::Incomplete(_))));
}

#[test]
fn symlinked_dmi_file_escaping_sysfs_is_refused() {
    let dir = tree();
    let outside = tempfile::tempdir().unwrap();
    let secret = outside.path().join("uuid");
    fs::write(&secret, format!("{UUID}\n")).unwrap();
    let target = dir.path().join("sys/class/dmi/id/product_uuid");
    fs::remove_file(&target).unwrap();
    symlink(&secret, &target).unwrap();
    assert!(matches!(collect(dir.path()), Err(HwidError::Unsafe(_))));
}

#[test]
fn device_node_replaced_by_symlink_is_not_used_for_serial() {
    let dir = tree();
    let outside = tempfile::tempdir().unwrap();
    let real = outside.path().join("sda");
    fs::write(&real, "").unwrap();
    fs::remove_file(dir.path().join("dev/sda")).unwrap();
    symlink(&real, dir.path().join("dev/sda")).unwrap();
    assert!(matches!(collect(dir.path()), Err(HwidError::Incomplete(_))));
}

#[test]
fn oversized_serial_is_rejected() {
    let dir = tree();
    fs::write(
        dir.path().join("sys/devices/pci/block/sda/device/serial"),
        "A".repeat(300),
    )
    .unwrap();
    assert!(collect(dir.path()).is_err());
}

#[test]
fn shell_metacharacters_in_uuid_are_rejected() {
    let dir = tree();
    fs::write(
        dir.path().join("sys/class/dmi/id/product_uuid"),
        "4C4C;rm -rf /\n",
    )
    .unwrap();
    assert!(matches!(collect(dir.path()), Err(HwidError::Malformed(_))));
}

#[test]
fn missing_uuid_is_incomplete() {
    let dir = tree();
    fs::remove_file(dir.path().join("sys/class/dmi/id/product_uuid")).unwrap();
    assert!(matches!(collect(dir.path()), Err(HwidError::Incomplete(_))));
}

#[test]
fn empty_root_is_incomplete_not_a_panic() {
    let dir = tempfile::tempdir().unwrap();
    let r: &Path = dir.path();
    assert!(matches!(collect(r), Err(HwidError::Incomplete(_))));
}
