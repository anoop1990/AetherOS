// SPDX-License-Identifier: Apache-2.0
//! Confirmation tokens and the root-only helper. Written before implementation (TDD).
use std::fs;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use aether_ai::actions::ApplyAction;
use aether_ai::confirm::{CONFIRM_TTL, ConfirmError, ConfirmationStore};
use aether_ai::helper::{HelperError, HelperPaths, apply_setting};
use aether_ai::tools::{CommandOutput, CommandRunner};

fn action(setting: &str, value: i64) -> ApplyAction {
    ApplyAction::parse(setting, value).unwrap()
}

#[test]
fn confirmation_is_single_use() {
    let mut store = ConfirmationStore::new(CONFIRM_TTL);
    let now = Instant::now();
    let id = store.issue(action("vm.swappiness", 10), now);
    assert_eq!(store.take(&id, now).unwrap(), action("vm.swappiness", 10));
    assert!(matches!(store.take(&id, now), Err(ConfirmError::NotFound)));
}

#[test]
fn confirmation_expires() {
    let mut store = ConfirmationStore::new(Duration::from_secs(120));
    let now = Instant::now();
    let id = store.issue(action("vm.swappiness", 10), now);
    assert!(matches!(
        store.take(&id, now + Duration::from_secs(121)),
        Err(ConfirmError::Expired)
    ));
}

#[test]
fn confirmation_ids_are_unguessable_and_unique() {
    let mut store = ConfirmationStore::new(CONFIRM_TTL);
    let now = Instant::now();
    let a = store.issue(action("vm.swappiness", 1), now);
    let b = store.issue(action("vm.swappiness", 2), now);
    assert_eq!(a.len(), 32);
    assert!(a.bytes().all(|c| c.is_ascii_hexdigit()));
    assert_ne!(a, b);
}

#[test]
fn unknown_ids_are_refused() {
    let mut store = ConfirmationStore::new(CONFIRM_TTL);
    assert!(matches!(
        store.take("deadbeef", Instant::now()),
        Err(ConfirmError::NotFound)
    ));
}

type Calls = Arc<Mutex<Vec<(String, Vec<String>)>>>;

struct Recording(Calls);

impl CommandRunner for Recording {
    fn run(&self, program: &str, args: &[String]) -> io::Result<CommandOutput> {
        self.0.lock().unwrap().push((program.into(), args.to_vec()));
        Ok(CommandOutput {
            success: true,
            stdout: String::new(),
        })
    }
}

fn paths(dir: &std::path::Path) -> HelperPaths {
    HelperPaths {
        sysctl_dir: dir.join("sysctl.d"),
        journald_dir: dir.join("journald.conf.d"),
    }
}

#[test]
fn helper_refuses_to_run_unless_root() {
    let dir = tempfile::tempdir().unwrap();
    let calls: Calls = Arc::default();
    let err = apply_setting(
        &action("vm.swappiness", 10),
        1000,
        &paths(dir.path()),
        &Recording(calls.clone()),
    )
    .unwrap_err();
    assert!(matches!(err, HelperError::NotRoot));
    assert!(calls.lock().unwrap().is_empty());
    assert!(!dir.path().join("sysctl.d").exists());
}

#[test]
fn swappiness_writes_exact_sysctl_drop_in_and_reloads_it() {
    let dir = tempfile::tempdir().unwrap();
    let calls: Calls = Arc::default();
    apply_setting(
        &action("vm.swappiness", 10),
        0,
        &paths(dir.path()),
        &Recording(calls.clone()),
    )
    .unwrap();
    let file = dir.path().join("sysctl.d/99-aetheros-swappiness.conf");
    assert_eq!(fs::read_to_string(&file).unwrap(), "vm.swappiness = 10\n");
    let recorded = calls.lock().unwrap().clone();
    assert_eq!(
        recorded,
        vec![(
            "/usr/sbin/sysctl".to_string(),
            vec!["-p".to_string(), file.display().to_string()]
        )]
    );
}

#[test]
fn journal_retention_writes_drop_in_and_vacuums_without_a_shell() {
    let dir = tempfile::tempdir().unwrap();
    let calls: Calls = Arc::default();
    apply_setting(
        &action("journal.retention_days", 30),
        0,
        &paths(dir.path()),
        &Recording(calls.clone()),
    )
    .unwrap();
    let file = dir
        .path()
        .join("journald.conf.d/50-aetheros-retention.conf");
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        "[Journal]\nMaxRetentionSec=30day\n"
    );
    let recorded = calls.lock().unwrap().clone();
    assert_eq!(
        recorded,
        vec![(
            "/usr/bin/journalctl".to_string(),
            vec!["--vacuum-time=30d".to_string()]
        )]
    );
}

#[test]
fn helper_refuses_to_overwrite_a_symlinked_drop_in() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("victim");
    fs::write(&target, "original").unwrap();
    fs::create_dir_all(dir.path().join("sysctl.d")).unwrap();
    std::os::unix::fs::symlink(
        &target,
        dir.path().join("sysctl.d/99-aetheros-swappiness.conf"),
    )
    .unwrap();
    let calls: Calls = Arc::default();
    let result = apply_setting(
        &action("vm.swappiness", 10),
        0,
        &paths(dir.path()),
        &Recording(calls),
    );
    assert!(result.is_err());
    assert_eq!(fs::read_to_string(&target).unwrap(), "original");
}
