// SPDX-License-Identifier: Apache-2.0
//! aether-agent: non-personal heartbeat and APT channel switcher.
//!
//! Exit codes: 0 success, 1 runtime error, 2 usage error.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, SystemTime};

use aether_agent::channel::{
    BRAND_FILE, BrandApt, CHANNEL_FILE, Channel, current_suite, write_channel,
};
use aether_agent::collect::{Inputs, SystemCommands, collect};
use aether_agent::heartbeat::send;
use aether_licensed::keys::embedded_public_key;

const LICENSE: &str = "/etc/aetheros/license.lic";
const ANCHOR: &str = "/var/lib/aetheros/.clock_anchor";
const APT_STAMP: &str = "/var/lib/apt/periodic/update-success-stamp";
const SEAT_TOKEN: &str = "/var/lib/aetheros/seat.token";

fn usage() -> ExitCode {
    eprintln!(
        "usage:\n  aether-agent inspect-payload [--sysroot DIR]\n  aether-agent heartbeat --endpoint URL\n  aether-agent channel show\n  aether-agent channel set <canary|stable|oem-SLUG>"
    );
    ExitCode::from(2)
}

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1).cloned())
}

fn euid() -> u32 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find_map(|l| l.strip_prefix("Uid:"))
                .and_then(|r| r.split_whitespace().nth(1))
                .and_then(|v| v.parse().ok())
        })
        .unwrap_or(u32::MAX)
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0))
}

fn inputs(sysroot: &Path) -> Result<Inputs, String> {
    let key =
        embedded_public_key().map_err(|e| format!("embedded licence root key is invalid: {e}"))?;
    let under = |p: &str| sysroot.join(p.trim_start_matches('/'));
    Ok(Inputs {
        sysroot: sysroot.to_path_buf(),
        license: under(LICENSE),
        anchor: under(ANCHOR),
        channel_file: under(CHANNEL_FILE),
        apt_stamp: under(APT_STAMP),
        key,
        now: now(),
        commands: Box::new(SystemCommands),
    })
}

fn inspect(args: &[String]) -> ExitCode {
    let sysroot = flag(args, "--sysroot").map_or_else(|| PathBuf::from("/"), PathBuf::from);
    let result = inputs(&sysroot).and_then(|i| collect(&i).map_err(|e| e.to_string()));
    match result {
        Ok(payload) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&payload).unwrap_or_default()
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("aether-agent: {e}");
            ExitCode::FAILURE
        }
    }
}

fn load_brand() -> Result<BrandApt, String> {
    let text = std::fs::read_to_string(BRAND_FILE).map_err(|e| format!("{BRAND_FILE}: {e}"))?;
    BrandApt::from_brand_json(&text).map_err(|e| e.to_string())
}

fn heartbeat(args: &[String]) -> ExitCode {
    let Some(endpoint) = flag(args, "--endpoint") else {
        return usage();
    };
    let root = PathBuf::from("/");
    let result = (|| -> Result<(), String> {
        let inputs = inputs(&root)?;
        let license_token = std::fs::read_to_string(&inputs.license)
            .ok()
            .map(|t| t.trim().to_string());
        let payload = collect(&inputs).map_err(|e| e.to_string())?;
        let reply = send(
            &endpoint,
            &payload,
            license_token
                .as_deref()
                .filter(|_| std::fs::metadata(SEAT_TOKEN).is_err()),
            Duration::from_secs(30),
            Some(Path::new(SEAT_TOKEN)),
        )
        .map_err(|e| e.to_string())?;
        if let Some(desired) = reply.desired_apt_channel.as_deref() {
            let channel = Channel::parse(desired).map_err(|e| e.to_string())?;
            if current_suite(Path::new(CHANNEL_FILE)).as_deref() != Some(channel.as_suite()) {
                let brand = load_brand()?;
                write_channel(Path::new(CHANNEL_FILE), &channel, &brand, euid())
                    .map_err(|e| e.to_string())?;
                eprintln!("aether-agent: APT channel set to {}", channel.as_suite());
            }
        }
        eprintln!(
            "aether-agent: heartbeat accepted, licence {}",
            reply.license_status.as_deref().unwrap_or("unknown")
        );
        Ok(())
    })();
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("aether-agent: {e}");
            ExitCode::FAILURE
        }
    }
}

fn channel(args: &[String]) -> ExitCode {
    match args.first().map(String::as_str) {
        Some("show") => {
            println!(
                "{}",
                current_suite(Path::new(CHANNEL_FILE)).unwrap_or_else(|| "unset".into())
            );
            ExitCode::SUCCESS
        }
        Some("set") => {
            let Some(name) = args.get(1) else {
                return usage();
            };
            let result = Channel::parse(name)
                .map_err(|e| e.to_string())
                .and_then(|c| {
                    load_brand().and_then(|b| {
                        write_channel(Path::new(CHANNEL_FILE), &c, &b, euid())
                            .map_err(|e| e.to_string())
                    })
                });
            match result {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("aether-agent: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        _ => usage(),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("inspect-payload") => inspect(&args[1..]),
        Some("heartbeat") => heartbeat(&args[1..]),
        Some("channel") => channel(&args[1..]),
        _ => usage(),
    }
}
