// SPDX-License-Identifier: Apache-2.0
//! aether-licensed: licence and clock-guard daemon.
//!
//! Runs as root under systemd. Every cycle it re-reads the licence, advances
//! the root-owned clock anchor, cross-checks time over SNTP when online, and
//! publishes the result on `org.aetheros.License1`. It never exits because of
//! a licence problem, so a bad licence cannot stop the system from booting.

use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use aether_licensed::clock::ClockVerdict;
use aether_licensed::dbus;
use aether_licensed::keys;
use aether_licensed::service::{Paths, notify_ready, run_once};
use aether_licensed::sntp;
use aether_licensed::state::{Evaluation, LicenseState, Status, evaluate};

const CHECK_INTERVAL: Duration = Duration::from_secs(3600);
const SNTP_TIMEOUT: Duration = Duration::from_secs(5);
const NTP_SERVERS: [&str; 3] = [
    "time.cloudflare.com:123",
    "time.google.com:123",
    "pool.ntp.org:123",
];

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

fn log(message: &str) {
    eprintln!("aether-licensed: {message}");
}

fn main() -> ExitCode {
    let once = std::env::args().any(|a| a == "--once");
    let key = match keys::embedded_public_key() {
        Ok(key) => key,
        Err(e) => {
            log(&format!("embedded licence root key is invalid: {e}"));
            return ExitCode::FAILURE;
        }
    };
    if keys::is_development_root() {
        log("WARNING: running with the development licence root key");
    }
    let paths = Paths::production();

    let initial = evaluate(LicenseState::Absent, unix_now(), &ClockVerdict::Ok, None);
    let state = Arc::new(Mutex::new(initial));
    let _bus = match dbus::serve_system_bus(Arc::clone(&state)) {
        Ok(connection) => Some(connection),
        Err(e) => {
            log(&format!(
                "system bus unavailable, status served on CLI fallback only: {e}"
            ));
            None
        }
    };

    let mut first = true;
    loop {
        let now = unix_now();
        let trusted = sntp::trusted_time(&NTP_SERVERS, SNTP_TIMEOUT);
        match run_once(&paths, &key, now, trusted) {
            Ok(eval) => {
                log(&format!(
                    "status={} trusted_time={}",
                    eval.status.code(),
                    trusted.is_some()
                ));
                publish(&state, eval);
            }
            Err(e) => log(&format!("cycle failed, keeping previous status: {e}")),
        }
        if first {
            first = false;
            if let Err(e) = notify_ready() {
                log(&format!("sd_notify failed: {e}"));
            }
        }
        if once {
            return ExitCode::SUCCESS;
        }
        thread::sleep(CHECK_INTERVAL);
    }
}

fn publish(state: &dbus::SharedState, eval: Evaluation) {
    let mut guard = state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if guard.status != eval.status {
        log(&format!("state change to {}", eval.status.code()));
    }
    if matches!(eval.status, Status::Degraded(_) | Status::Unlicensed(_)) {
        log("paid features disabled; local files and login are unaffected");
    }
    *guard = eval;
}
