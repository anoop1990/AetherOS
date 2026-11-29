// SPDX-License-Identifier: Apache-2.0
//! D-Bus interface `org.aetheros.License1` on the system bus.
//!
//! The only method is read-only `GetStatus`, which returns string fields. It
//! takes no arguments and changes nothing, so any local user may call it. The
//! system bus policy in `packaging/` allows this and nothing else.

use std::collections::BTreeMap;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::state::{Evaluation, Status};

pub const BUS_NAME: &str = "org.aetheros.License1";
pub const INTERFACE: &str = "org.aetheros.License1";
pub const OBJECT_PATH: &str = "/org/aetheros/License1";

/// Flatten an evaluation into the string map that goes over D-Bus and into `aether-lic status`.
pub fn status_fields(eval: &Evaluation) -> BTreeMap<String, String> {
    let reason = match eval.status {
        Status::Degraded(r) | Status::Unlicensed(r) => r.code(),
        Status::Licensed | Status::Grace => "",
    };
    let mut fields = BTreeMap::new();
    fields.insert("status".into(), eval.status.code().into());
    fields.insert("local_access".into(), eval.local_access.to_string());
    fields.insert("features".into(), eval.features.join(","));
    fields.insert("reason".into(), reason.into());
    fields.insert(
        "grace_days_left".into(),
        eval.grace_days_left
            .map_or_else(String::new, |d| d.to_string()),
    );
    fields.insert(
        "max_seats".into(),
        eval.max_seats.map_or_else(String::new, |s| s.to_string()),
    );
    fields.insert("oem_slug".into(), eval.oem_slug.clone().unwrap_or_default());
    fields
}

/// Shared state written by the daemon loop and read by D-Bus callers.
pub type SharedState = Arc<Mutex<Evaluation>>;

pub struct LicenseService {
    state: SharedState,
}

impl LicenseService {
    pub fn new(state: SharedState) -> Self {
        Self { state }
    }
}

#[zbus::interface(name = "org.aetheros.License1")]
impl LicenseService {
    /// Current licence status as string fields. Never fails: callers always get an answer.
    fn get_status(&self) -> HashMap<String, String> {
        let guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        status_fields(&guard).into_iter().collect()
    }
}

/// Register the interface on the system bus. Keep the returned connection alive.
pub fn serve_system_bus(state: SharedState) -> zbus::Result<zbus::blocking::Connection> {
    zbus::blocking::connection::Builder::system()?
        .name(BUS_NAME)?
        .serve_at(OBJECT_PATH, LicenseService::new(state))?
        .build()
}
