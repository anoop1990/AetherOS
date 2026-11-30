// SPDX-License-Identifier: Apache-2.0
//! Shared fixtures. Keys are TEST ONLY and never embedded in a build.
#![allow(dead_code)]

use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;

use aether_licensed::license;
use ed25519_dalek::SigningKey;
use serde_json::json;

pub const TEST_SEED: [u8; 32] = [11u8; 32];
pub const NOW: i64 = 1_800_000_000;
pub const DAY: i64 = 86_400;
pub const UUID: &str = "4C4C4544-0042-3510-8048-B2C04F4E5A31";
pub const MAC: &str = "aa:bb:cc:dd:ee:01";
pub const SERIAL: &str = "WD-WX12345678";

pub fn test_key() -> SigningKey {
    SigningKey::from_bytes(&TEST_SEED)
}

pub fn write(path: &Path, contents: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, contents).unwrap();
}

pub fn license_token(oem: &str, expires_at: i64) -> String {
    let payload = json!({
        "license_id": "lic-0001",
        "tenant_id": "tenant-acme",
        "oem_slug": oem,
        "max_seats": 25,
        "issued_at": NOW - 30 * DAY,
        "expires_at": expires_at,
        "feature_flags": ["ai-assistant"]
    });
    license::sign_payload(&serde_json::to_vec(&payload).unwrap(), &test_key())
}

/// A complete system fixture under `root`: proc, etc, apt state, sysfs hardware, and a licence.
pub fn make_system(root: &Path) {
    write(&root.join("proc/loadavg"), "0.52 0.40 0.31 1/234 5678\n");
    write(
        &root.join("proc/meminfo"),
        "MemTotal:        8000000 kB\nMemFree:          100000 kB\nMemAvailable:    2000000 kB\n",
    );
    write(&root.join("proc/uptime"), "12345.67 999.00\n");
    write(
        &root.join("etc/os-release"),
        "NAME=\"Project AetherOS\"\nVERSION_ID=\"1.0\"\nHOME_URL=\"https://aetheros.example/\"\n",
    );
    write(
        &root.join("etc/aetheros/license.lic"),
        &license_token("acme-oem", NOW + 365 * DAY),
    );
    write(
        &root.join("sys/class/dmi/id/product_uuid"),
        &format!("{UUID}\n"),
    );
    write(
        &root.join("sys/devices/pci/net/eth0/address"),
        &format!("{MAC}\n"),
    );
    fs::create_dir_all(root.join("sys/devices/pci/net/eth0/device")).unwrap();
    fs::create_dir_all(root.join("sys/class/net")).unwrap();
    symlink(
        "../../devices/pci/net/eth0",
        root.join("sys/class/net/eth0"),
    )
    .unwrap();
    write(
        &root.join("sys/devices/pci/block/sda/device/serial"),
        &format!("{SERIAL}\n"),
    );
    fs::create_dir_all(root.join("sys/block")).unwrap();
    symlink("../devices/pci/block/sda", root.join("sys/block/sda")).unwrap();
    write(&root.join("dev/sda"), "");
    write(
        &root.join("etc/apt/sources.list.d/aetheros-channel.sources"),
        "Types: deb\nURIs: https://apt.aetheros.example/repo\nSuites: stable\nComponents: main\nSigned-By: /usr/share/keyrings/aetheros-archive-keyring.gpg\n",
    );
}
