// SPDX-License-Identifier: Apache-2.0
//! Project `AetherOS` device agent.
//!
//! The agent sends one heartbeat a day. The payload is a fixed allowlist of eleven
//! non-personal fields. Everything else on the device stays local. Channel changes
//! take their URLs only from the local brand file, never from the server.

#![forbid(unsafe_code)]

pub mod channel;
pub mod collect;
pub mod heartbeat;
pub mod payload;
