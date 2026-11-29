// SPDX-License-Identifier: Apache-2.0
//! Shared fixtures. Keys here are TEST FIXTURES ONLY. They are never embedded
//! into a build and must not be used to sign anything outside these tests.
#![allow(dead_code)]

use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;

use aether_licensed::license;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use ed25519_dalek::SigningKey;
use serde_json::{Value, json};

pub const TEST_SEED: [u8; 32] = [7u8; 32];
pub const OTHER_SEED: [u8; 32] = [9u8; 32];

/// Fixed reference time: 2027-01-15T08:00:00Z.
pub const NOW: i64 = 1_800_000_000;
pub const DAY: i64 = 86_400;

pub const UUID: &str = "4C4C4544-0042-3510-8048-B2C04F4E5A31";
pub const MAC: &str = "aa:bb:cc:dd:ee:01";
pub const SERIAL: &str = "WD-WX12345678";

pub fn signing_key() -> SigningKey {
    SigningKey::from_bytes(&TEST_SEED)
}

pub fn other_key() -> SigningKey {
    SigningKey::from_bytes(&OTHER_SEED)
}

pub fn b64(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

pub fn payload_value() -> Value {
    json!({
        "license_id": "lic-0001",
        "tenant_id": "tenant-acme",
        "oem_slug": "acme-oem",
        "max_seats": 25,
        "issued_at": NOW - 30 * DAY,
        "expires_at": NOW + 365 * DAY,
        "feature_flags": ["ai-assistant", "fleet-reporting"]
    })
}

pub fn token_for(payload: &Value, key: &SigningKey) -> String {
    let bytes = serde_json::to_vec(payload).expect("serialise payload");
    license::sign_payload(&bytes, key)
}

fn write(path: &Path, contents: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create parent");
    }
    fs::write(path, contents).expect("write fixture");
}

/// Build a fake /sys and /dev tree under `root`.
///
/// Layout: one physical NIC (eth0, reached through a relative symlink as real
/// sysfs does), one virtual NIC (a-virt, no device/ directory), one physical
/// disk (sda) and one loop device that must be ignored.
pub fn make_hw_tree(root: &Path) {
    write(
        &root.join("sys/class/dmi/id/product_uuid"),
        &format!("{UUID}\n"),
    );

    write(
        &root.join("sys/devices/pci/net/eth0/address"),
        &format!("{MAC}\n"),
    );
    fs::create_dir_all(root.join("sys/devices/pci/net/eth0/device")).expect("device dir");
    fs::create_dir_all(root.join("sys/class/net")).expect("net dir");
    symlink(
        "../../devices/pci/net/eth0",
        root.join("sys/class/net/eth0"),
    )
    .expect("eth0 link");

    write(
        &root.join("sys/devices/virtual/net/a-virt/address"),
        "aa:bb:cc:dd:ee:02\n",
    );
    symlink(
        "../../devices/virtual/net/a-virt",
        root.join("sys/class/net/a-virt"),
    )
    .expect("virt link");

    write(
        &root.join("sys/devices/pci/block/sda/device/serial"),
        &format!("{SERIAL}\n"),
    );
    fs::create_dir_all(root.join("sys/block")).expect("block dir");
    symlink("../devices/pci/block/sda", root.join("sys/block/sda")).expect("sda link");
    fs::create_dir_all(root.join("sys/block/loop0")).expect("loop dir");

    write(&root.join("dev/sda"), "");
}
