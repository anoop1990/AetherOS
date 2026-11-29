// SPDX-License-Identifier: Apache-2.0
//! aether-lic: licence status and administration.
//!
//! Exit codes: 0 success (including unlicensed status, which never blocks use),
//! 1 runtime error, 2 usage error or refused licence.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use aether_licensed::dbus;
use aether_licensed::keys;
use aether_licensed::license::parse_and_verify;
use aether_licensed::process;
use aether_licensed::service::{Paths, ServiceError, install_license, read_status};
use ed25519_dalek::VerifyingKey;

const DEFAULT_DEST: &str = "/etc/aetheros/license.lic";

fn usage() -> ExitCode {
    eprintln!(
        "usage:\n  aether-lic status [--json] [--local] [--license P] [--anchor P] [--sysroot P]\n  \
         aether-lic verify <file> [--public-key FILE]\n  aether-lic install <file> [--dest P]"
    );
    ExitCode::from(2)
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// Take the value after `flag`, or None when absent.
fn flag_value(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1).cloned())
}

fn read_public_key(path: &Path) -> Result<VerifyingKey, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("cannot read public key: {e}"))?;
    let text = text.trim();
    if text.len() != 64 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("public key must be 64 hex characters".into());
    }
    let mut bytes = [0u8; 32];
    for (i, pair) in text.as_bytes().chunks(2).enumerate() {
        let hex = std::str::from_utf8(pair).map_err(|e| e.to_string())?;
        bytes[i] = u8::from_str_radix(hex, 16).map_err(|e| e.to_string())?;
    }
    VerifyingKey::from_bytes(&bytes).map_err(|e| format!("public key is invalid: {e}"))
}

fn print_fields(fields: &BTreeMap<String, String>, json: bool) {
    if json {
        let mut obj = serde_json::Map::new();
        for (k, v) in fields {
            let value = match (k.as_str(), v.as_str()) {
                ("local_access", "true") => serde_json::Value::Bool(true),
                ("local_access", _) => serde_json::Value::Bool(false),
                _ => serde_json::Value::String(v.clone()),
            };
            obj.insert(k.clone(), value);
        }
        obj.insert(
            "development_root".into(),
            serde_json::Value::Bool(keys::is_development_root()),
        );
        println!("{}", serde_json::Value::Object(obj));
    } else {
        for (k, v) in fields {
            println!("{k}: {v}");
        }
    }
}

fn status(args: &[String]) -> ExitCode {
    let json = args.iter().any(|a| a == "--json");
    let local = args.iter().any(|a| a == "--local");

    if !local {
        if let Some(fields) = query_daemon() {
            print_fields(&fields, json);
            return ExitCode::SUCCESS;
        }
    }

    let key = match keys::embedded_public_key() {
        Ok(k) => k,
        Err(e) => {
            eprintln!("aether-lic: embedded key invalid: {e}");
            return ExitCode::FAILURE;
        }
    };
    let defaults = Paths::production();
    let paths = Paths {
        license: flag_value(args, "--license").map_or(defaults.license, PathBuf::from),
        anchor: flag_value(args, "--anchor").map_or(defaults.anchor, PathBuf::from),
        sysroot: flag_value(args, "--sysroot").map_or(defaults.sysroot, PathBuf::from),
    };
    match read_status(&paths, &key, unix_now()) {
        Ok(eval) => {
            let fields = dbus::status_fields(&eval);
            print_fields(&fields, json);
            ExitCode::SUCCESS
        }
        Err(ServiceError::Io(e)) => {
            eprintln!("aether-lic: status unavailable (run as root for full check): {e}");
            ExitCode::FAILURE
        }
        Err(e) => {
            eprintln!("aether-lic: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Ask the running daemon over the system bus. `None` when it is not reachable.
fn query_daemon() -> Option<BTreeMap<String, String>> {
    let connection = zbus::blocking::Connection::system().ok()?;
    let reply = connection
        .call_method(
            Some(dbus::BUS_NAME),
            dbus::OBJECT_PATH,
            Some(dbus::INTERFACE),
            "GetStatus",
            &(),
        )
        .ok()?;
    let map: std::collections::HashMap<String, String> = reply.body().deserialize().ok()?;
    Some(map.into_iter().collect())
}

fn verify(args: &[String]) -> ExitCode {
    let Some(file) = args
        .iter()
        .find(|a| !a.starts_with("--") && Some(*a) != flag_value(args, "--public-key").as_ref())
    else {
        return usage();
    };
    let key = match flag_value(args, "--public-key") {
        Some(path) => match read_public_key(Path::new(&path)) {
            Ok(k) => k,
            Err(e) => {
                eprintln!("aether-lic: {e}");
                return ExitCode::from(2);
            }
        },
        None => match keys::embedded_public_key() {
            Ok(k) => k,
            Err(e) => {
                eprintln!("aether-lic: embedded key invalid: {e}");
                return ExitCode::FAILURE;
            }
        },
    };
    let token = match fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("aether-lic: cannot read {file}: {e}");
            return ExitCode::FAILURE;
        }
    };
    match parse_and_verify(token.trim(), &key) {
        Ok(p) => {
            println!(
                "valid: license_id={} oem_slug={} max_seats={} expires_at={}",
                p.license_id, p.oem_slug, p.max_seats, p.expires_at
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("aether-lic: invalid licence: {e}");
            ExitCode::from(2)
        }
    }
}

fn install(args: &[String]) -> ExitCode {
    let dest = PathBuf::from(flag_value(args, "--dest").unwrap_or_else(|| DEFAULT_DEST.into()));
    let Some(file) = args
        .iter()
        .find(|a| !a.starts_with("--") && Some(*a) != flag_value(args, "--dest").as_ref())
    else {
        return usage();
    };
    if process::effective_uid() != Some(0) {
        eprintln!("aether-lic: install must run as root");
        return ExitCode::FAILURE;
    }
    let key = match keys::embedded_public_key() {
        Ok(k) => k,
        Err(e) => {
            eprintln!("aether-lic: embedded key invalid: {e}");
            return ExitCode::FAILURE;
        }
    };
    let token = match fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("aether-lic: cannot read {file}: {e}");
            return ExitCode::FAILURE;
        }
    };
    match install_license(&token, &key, &dest) {
        Ok(p) => {
            println!(
                "installed licence {} for {} at {}",
                p.license_id,
                p.oem_slug,
                dest.display()
            );
            ExitCode::SUCCESS
        }
        Err(ServiceError::License(e)) => {
            eprintln!("aether-lic: refused: {e}");
            ExitCode::from(2)
        }
        Err(e) => {
            eprintln!("aether-lic: install failed: {e}");
            ExitCode::FAILURE
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("status") => status(&args[1..]),
        Some("verify") => verify(&args[1..]),
        Some("install") => install(&args[1..]),
        _ => usage(),
    }
}
