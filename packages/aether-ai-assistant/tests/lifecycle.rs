// SPDX-License-Identifier: Apache-2.0
//! Model lifecycle: lazy load, idle unload after 5 minutes, resource release. Written before implementation (TDD).
use std::cell::Cell;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use aether_ai::lifecycle::{LifecycleError, ModelManager, ModelRunner, RunSpec};

#[derive(Default)]
struct Counters {
    starts: Cell<u32>,
    stops: Cell<u32>,
    alive: Cell<bool>,
    fail_start: Cell<bool>,
}

struct FakeRunner(Rc<Counters>);

impl ModelRunner for FakeRunner {
    fn start(&mut self, _spec: &RunSpec) -> Result<(), String> {
        if self.0.fail_start.get() {
            return Err("boom".into());
        }
        self.0.starts.set(self.0.starts.get() + 1);
        self.0.alive.set(true);
        Ok(())
    }
    fn stop(&mut self) {
        self.0.stops.set(self.0.stops.get() + 1);
        self.0.alive.set(false);
    }
    fn is_alive(&mut self) -> bool {
        self.0.alive.get()
    }
}

fn model_file(dir: &std::path::Path) -> PathBuf {
    let p = dir.join("Qwen3-4B-Instruct-Q4_K_M.gguf");
    fs::write(&p, b"GGUF").unwrap();
    p
}

fn spec(model: PathBuf) -> RunSpec {
    RunSpec {
        model_path: model,
        threads: 3,
        gpu_layers: 0,
        port: 8181,
        ctx_size: 4096,
    }
}

fn manager(model: PathBuf, counters: &Rc<Counters>) -> ModelManager {
    ModelManager::new(
        Box::new(FakeRunner(Rc::clone(counters))),
        spec(model),
        Duration::from_secs(300),
    )
}

#[test]
fn nothing_is_loaded_until_first_use() {
    let dir = tempfile::tempdir().unwrap();
    let c = Rc::new(Counters::default());
    let m = manager(model_file(dir.path()), &c);
    assert!(!m.is_loaded());
    assert_eq!(c.starts.get(), 0, "model must not load at startup");
}

#[test]
fn first_use_loads_and_repeated_use_reuses_the_process() {
    let dir = tempfile::tempdir().unwrap();
    let c = Rc::new(Counters::default());
    let mut m = manager(model_file(dir.path()), &c);
    let t0 = Instant::now();
    m.ensure_loaded(t0).unwrap();
    m.ensure_loaded(t0 + Duration::from_secs(10)).unwrap();
    assert!(m.is_loaded());
    assert_eq!(c.starts.get(), 1);
}

#[test]
fn unloads_after_exactly_five_idle_minutes_and_releases_the_runner() {
    let dir = tempfile::tempdir().unwrap();
    let c = Rc::new(Counters::default());
    let mut m = manager(model_file(dir.path()), &c);
    let t0 = Instant::now();
    m.ensure_loaded(t0).unwrap();
    assert!(
        !m.tick(t0 + Duration::from_secs(299)),
        "must not unload early"
    );
    assert!(m.is_loaded());
    assert!(
        m.tick(t0 + Duration::from_secs(300)),
        "must unload at 5 minutes"
    );
    assert!(!m.is_loaded());
    assert_eq!(c.stops.get(), 1);
    assert!(!c.alive.get(), "inference process must be gone to free RAM");
}

#[test]
fn activity_resets_the_idle_clock() {
    let dir = tempfile::tempdir().unwrap();
    let c = Rc::new(Counters::default());
    let mut m = manager(model_file(dir.path()), &c);
    let t0 = Instant::now();
    m.ensure_loaded(t0).unwrap();
    m.touch(t0 + Duration::from_secs(200));
    assert!(
        !m.tick(t0 + Duration::from_secs(400)),
        "idle clock must restart at last use"
    );
    assert!(m.tick(t0 + Duration::from_secs(500)));
}

#[test]
fn reloads_on_demand_after_unload() {
    let dir = tempfile::tempdir().unwrap();
    let c = Rc::new(Counters::default());
    let mut m = manager(model_file(dir.path()), &c);
    let t0 = Instant::now();
    m.ensure_loaded(t0).unwrap();
    m.tick(t0 + Duration::from_secs(300));
    m.ensure_loaded(t0 + Duration::from_secs(900)).unwrap();
    assert!(m.is_loaded());
    assert_eq!(c.starts.get(), 2);
}

#[test]
fn restarts_when_the_inference_process_died() {
    let dir = tempfile::tempdir().unwrap();
    let c = Rc::new(Counters::default());
    let mut m = manager(model_file(dir.path()), &c);
    let t0 = Instant::now();
    m.ensure_loaded(t0).unwrap();
    c.alive.set(false); // simulate a crash
    m.ensure_loaded(t0 + Duration::from_secs(1)).unwrap();
    assert_eq!(c.starts.get(), 2);
}

#[test]
fn missing_model_is_a_reported_error_not_a_panic() {
    let dir = tempfile::tempdir().unwrap();
    let c = Rc::new(Counters::default());
    let mut m = manager(dir.path().join("absent.gguf"), &c);
    let err = m.ensure_loaded(Instant::now()).unwrap_err();
    assert!(matches!(err, LifecycleError::ModelMissing(_)));
    assert_eq!(c.starts.get(), 0);
}

#[test]
fn start_failure_leaves_the_manager_unloaded() {
    let dir = tempfile::tempdir().unwrap();
    let c = Rc::new(Counters::default());
    c.fail_start.set(true);
    let mut m = manager(model_file(dir.path()), &c);
    assert!(matches!(
        m.ensure_loaded(Instant::now()),
        Err(LifecycleError::StartFailed(_))
    ));
    assert!(!m.is_loaded());
}

#[test]
fn explicit_unload_releases_resources_immediately() {
    let dir = tempfile::tempdir().unwrap();
    let c = Rc::new(Counters::default());
    let mut m = manager(model_file(dir.path()), &c);
    m.ensure_loaded(Instant::now()).unwrap();
    m.unload();
    assert!(!m.is_loaded());
    assert_eq!(c.stops.get(), 1);
    m.unload();
    assert_eq!(c.stops.get(), 1, "unload must be idempotent");
}
