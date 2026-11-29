// SPDX-License-Identifier: Apache-2.0
//! aether-ai-helper: the root-only target of polkit. Applies one allowlisted setting.
//!
//! Usage (from pkexec only): aether-ai-helper apply <setting> <value>
//! The argument grammar is fixed. Anything else exits 2 without touching the system.

use std::process::ExitCode;

use aether_ai::actions::ApplyAction;
use aether_ai::helper::{HelperPaths, apply_setting};
use aether_ai::tools::SystemCommands;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [verb, setting, value] = args.as_slice() else {
        eprintln!("usage: aether-ai-helper apply <setting> <value>");
        return ExitCode::from(2);
    };
    if verb != "apply" {
        eprintln!("aether-ai-helper: unknown verb");
        return ExitCode::from(2);
    }
    let Ok(value) = value.parse::<i64>() else {
        eprintln!("aether-ai-helper: value must be an integer");
        return ExitCode::from(2);
    };
    let action = match ApplyAction::parse(setting, value) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("aether-ai-helper: {e}");
            return ExitCode::from(2);
        }
    };
    let euid = euid().unwrap_or(u32::MAX);
    match apply_setting(&action, euid, &HelperPaths::system(), &SystemCommands) {
        Ok(message) => {
            println!("{message}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("aether-ai-helper: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Effective uid, read from `/proc/self/status` (no unsafe FFI).
fn euid() -> Option<u32> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    status
        .lines()
        .find_map(|l| l.strip_prefix("Uid:"))
        .and_then(|rest| rest.split_whitespace().nth(1))
        .and_then(|v| v.parse().ok())
}
