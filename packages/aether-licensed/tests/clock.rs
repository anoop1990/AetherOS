// SPDX-License-Identifier: Apache-2.0
//! Clock rollback guard and root-owned anchor store. Written before implementation.
mod common;

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};

use aether_licensed::clock::{
    Anchor, AnchorPolicy, AnchorStore, ClockError, ClockVerdict, MAX_BACKWARD_SKEW_SECS,
    check_and_advance,
};
use common::{DAY, NOW};

#[test]
fn first_boot_accepts_and_records_wall_clock() {
    let mut anchor = Anchor::default();
    assert_eq!(check_and_advance(&mut anchor, NOW, None), ClockVerdict::Ok);
    assert_eq!(anchor.high_water, NOW);
    assert_eq!(anchor.last_trusted_sync, None);
}

#[test]
fn high_water_advances_monotonically() {
    let mut anchor = Anchor {
        high_water: NOW - 100,
        last_trusted_sync: None,
    };
    assert_eq!(check_and_advance(&mut anchor, NOW, None), ClockVerdict::Ok);
    assert_eq!(anchor.high_water, NOW);
}

#[test]
fn small_backwards_drift_is_tolerated_and_high_water_kept() {
    let mut anchor = Anchor {
        high_water: NOW,
        last_trusted_sync: None,
    };
    let verdict = check_and_advance(&mut anchor, NOW - MAX_BACKWARD_SKEW_SECS, None);
    assert_eq!(verdict, ClockVerdict::Ok);
    assert_eq!(anchor.high_water, NOW);
}

#[test]
fn offline_rollback_beyond_skew_is_detected() {
    let mut anchor = Anchor {
        high_water: NOW,
        last_trusted_sync: None,
    };
    let observed = NOW - MAX_BACKWARD_SKEW_SECS - 1;
    let verdict = check_and_advance(&mut anchor, observed, None);
    assert_eq!(
        verdict,
        ClockVerdict::RollbackDetected {
            high_water: NOW,
            observed
        }
    );
    assert_eq!(
        anchor.high_water, NOW,
        "a rollback must never lower the anchor"
    );
}

#[test]
fn trusted_time_advances_anchor_and_records_sync() {
    let mut anchor = Anchor {
        high_water: NOW - 500,
        last_trusted_sync: None,
    };
    let verdict = check_and_advance(&mut anchor, NOW - 500, Some(NOW));
    assert_eq!(verdict, ClockVerdict::Ok);
    assert_eq!(anchor.high_water, NOW);
    assert_eq!(anchor.last_trusted_sync, Some(NOW));
}

#[test]
fn trusted_time_overrides_a_wall_clock_set_back() {
    let mut anchor = Anchor {
        high_water: NOW,
        last_trusted_sync: Some(NOW),
    };
    let verdict = check_and_advance(&mut anchor, NOW - DAY, Some(NOW + 1));
    assert_eq!(verdict, ClockVerdict::Ok);
    assert_eq!(anchor.high_water, NOW + 1);
}

#[test]
fn trusted_time_behind_anchor_is_rollback() {
    let mut anchor = Anchor {
        high_water: NOW,
        last_trusted_sync: Some(NOW),
    };
    let verdict = check_and_advance(&mut anchor, NOW, Some(NOW - DAY));
    assert!(matches!(verdict, ClockVerdict::RollbackDetected { .. }));
    assert_eq!(anchor.high_water, NOW);
}

#[test]
fn untrusted_forward_jump_is_capped_so_one_bad_read_cannot_ratchet_far() {
    let mut anchor = Anchor {
        high_water: NOW,
        last_trusted_sync: None,
    };
    assert_eq!(
        check_and_advance(&mut anchor, NOW + 400 * DAY, None),
        ClockVerdict::Ok
    );
    assert!(
        anchor.high_water < NOW + 400 * DAY,
        "offline forward jump must be capped"
    );
    assert!(anchor.high_water >= NOW);
}

fn store(path: std::path::PathBuf, policy: AnchorPolicy) -> AnchorStore {
    AnchorStore::new(path, policy)
}

#[test]
fn missing_anchor_loads_as_default() {
    let dir = tempfile::tempdir().unwrap();
    let anchor = store(dir.path().join(".clock_anchor"), AnchorPolicy::RootOnly)
        .load()
        .unwrap();
    assert_eq!(anchor, Anchor::default());
}

#[test]
fn save_then_load_round_trips() {
    let dir = tempfile::tempdir().unwrap();
    let s = store(dir.path().join(".clock_anchor"), AnchorPolicy::Relaxed);
    let anchor = Anchor {
        high_water: NOW,
        last_trusted_sync: Some(NOW - 60),
    };
    s.save(&anchor).unwrap();
    assert_eq!(s.load().unwrap(), anchor);
}

#[test]
fn save_leaves_no_temporary_files_and_uses_private_mode() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(".clock_anchor");
    store(path.clone(), AnchorPolicy::Relaxed)
        .save(&Anchor {
            high_water: NOW,
            last_trusted_sync: None,
        })
        .unwrap();
    let names: Vec<String> = fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(names, vec![".clock_anchor".to_string()]);
    let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
}

#[test]
fn tampered_anchor_fails_checksum() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(".clock_anchor");
    let s = store(path.clone(), AnchorPolicy::Relaxed);
    s.save(&Anchor {
        high_water: NOW,
        last_trusted_sync: None,
    })
    .unwrap();
    let original = fs::read_to_string(&path).unwrap();
    fs::write(
        &path,
        original.replace(&NOW.to_string(), &(NOW - DAY).to_string()),
    )
    .unwrap();
    assert!(matches!(s.load(), Err(ClockError::Tampered)));
}

#[test]
fn group_or_world_writable_anchor_is_refused_under_root_policy() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(".clock_anchor");
    store(path.clone(), AnchorPolicy::Relaxed)
        .save(&Anchor {
            high_water: NOW,
            last_trusted_sync: None,
        })
        .unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(matches!(
        store(path, AnchorPolicy::RootOnly).load(),
        Err(ClockError::UnsafeAnchor(_))
    ));
}

#[test]
fn symlinked_anchor_is_refused_even_when_relaxed() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("real");
    store(real.clone(), AnchorPolicy::Relaxed)
        .save(&Anchor {
            high_water: NOW,
            last_trusted_sync: None,
        })
        .unwrap();
    let link = dir.path().join(".clock_anchor");
    symlink(&real, &link).unwrap();
    let s = store(link.clone(), AnchorPolicy::Relaxed);
    assert!(matches!(s.load(), Err(ClockError::UnsafePath(_))));
    assert!(matches!(
        s.save(&Anchor::default()),
        Err(ClockError::UnsafePath(_))
    ));
}
