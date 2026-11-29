// SPDX-License-Identifier: Apache-2.0
//! Project `AetherOS` licence core.
//!
//! The daemon and CLI are thin wrappers over this library so every policy
//! decision can be unit-tested without root, a system bus, or real hardware.
//!
//! Policy summary: a licence problem never blocks local files or base login.
//! It only changes which paid feature flags are reported as enabled.

#![forbid(unsafe_code)]

pub mod clock;
pub mod dbus;
pub mod hwid;
pub mod keys;
pub mod license;
pub mod process;
pub mod service;
pub mod sntp;
pub mod state;
