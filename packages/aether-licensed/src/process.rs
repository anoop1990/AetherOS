// SPDX-License-Identifier: Apache-2.0
//! Read-only process identity, used to decide which owner is trusted for state files.

use std::fs;

/// Effective uid of this process, read from `/proc/self/status` (no unsafe FFI).
pub fn effective_uid() -> Option<u32> {
    let status = fs::read_to_string("/proc/self/status").ok()?;
    status
        .lines()
        .find_map(|line| line.strip_prefix("Uid:"))
        .and_then(|rest| rest.split_whitespace().nth(1))
        .and_then(|value| value.parse().ok())
}
