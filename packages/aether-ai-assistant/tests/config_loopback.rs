// SPDX-License-Identifier: Apache-2.0
//! Loopback-only configuration and argument construction. Written before implementation (TDD).
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use aether_ai::config::{Config, ConfigError, is_loopback_addr, llama_server_args};
use aether_ai::hardware::{GpuBackend, HardwareProfile, SimdFeature};
use aether_ai::http::is_loopback_url;

fn profile() -> HardwareProfile {
    HardwareProfile {
        cpu_threads: 3,
        simd: vec![SimdFeature::Avx2],
        ram_mib: 16384,
        gpu: GpuBackend::None,
    }
}

#[test]
fn defaults_are_loopback_and_five_minute_unload() {
    let cfg = Config::for_home(Path::new("/home/alice"));
    assert!(is_loopback_addr(&cfg.listen));
    assert_eq!(cfg.listen.port(), 8765);
    assert_eq!(cfg.idle_unload, Duration::from_secs(300));
    assert_eq!(cfg.docs_root, PathBuf::from("/home/alice/Documents"));
    assert!(cfg.validate().is_ok());
}

#[test]
fn rejects_non_loopback_listen_addresses() {
    for addr in [
        "0.0.0.0:8765",
        "192.168.1.10:8765",
        "[::]:8765",
        "10.0.0.1:8765",
    ] {
        let mut cfg = Config::for_home(Path::new("/home/alice"));
        cfg.listen = addr.parse::<SocketAddr>().unwrap();
        assert!(
            matches!(cfg.validate(), Err(ConfigError::NotLoopback(_))),
            "accepted {addr}"
        );
    }
}

#[test]
fn accepts_ipv6_loopback_listen_address() {
    let mut cfg = Config::for_home(Path::new("/home/alice"));
    cfg.listen = "[::1]:8765".parse().unwrap();
    assert!(cfg.validate().is_ok());
}

#[test]
fn rejects_unsafe_idle_timeouts() {
    let mut cfg = Config::for_home(Path::new("/home/alice"));
    cfg.idle_unload = Duration::from_secs(1);
    assert!(matches!(cfg.validate(), Err(ConfigError::IdleOutOfRange)));
    cfg.idle_unload = Duration::from_secs(10 * 86_400);
    assert!(matches!(cfg.validate(), Err(ConfigError::IdleOutOfRange)));
}

#[test]
fn rejects_relative_paths_for_binaries_and_models() {
    let mut cfg = Config::for_home(Path::new("/home/alice"));
    cfg.llama_bin = PathBuf::from("llama-server");
    assert!(matches!(cfg.validate(), Err(ConfigError::NotAbsolute(_))));
    let mut cfg = Config::for_home(Path::new("/home/alice"));
    cfg.models_dir = PathBuf::from("models");
    assert!(matches!(cfg.validate(), Err(ConfigError::NotAbsolute(_))));
}

#[test]
fn llama_server_is_always_started_on_loopback_only() {
    let args = llama_server_args(
        &Config::for_home(Path::new("/home/alice")),
        Path::new("/m/q.gguf"),
        &profile(),
        0,
        4096,
        8181,
    );
    let host_at = args
        .iter()
        .position(|a| a == "--host")
        .expect("--host present");
    assert_eq!(args[host_at + 1], "127.0.0.1");
    assert!(!args.iter().any(|a| a == "0.0.0.0"));
    let port_at = args.iter().position(|a| a == "--port").unwrap();
    assert_eq!(args[port_at + 1], "8181");
}

#[test]
fn llama_server_args_carry_model_threads_and_gpu_layers() {
    let args = llama_server_args(
        &Config::for_home(Path::new("/home/alice")),
        Path::new("/m/q.gguf"),
        &profile(),
        99,
        4096,
        8181,
    );
    let pairs: Vec<(&str, &str)> = args
        .chunks(2)
        .filter(|c| c.len() == 2)
        .map(|c| (c[0].as_str(), c[1].as_str()))
        .collect();
    assert!(pairs.contains(&("-m", "/m/q.gguf")));
    assert!(pairs.contains(&("-t", "3")));
    assert!(pairs.contains(&("-ngl", "99")));
    assert!(pairs.contains(&("-c", "4096")));
}

#[test]
fn llama_server_args_never_contain_shell_metacharacters_or_extra_hosts() {
    let args = llama_server_args(
        &Config::for_home(Path::new("/home/alice")),
        Path::new("/m/q.gguf"),
        &profile(),
        0,
        4096,
        8181,
    );
    for a in &args {
        assert!(
            !a.contains(';') && !a.contains('|') && !a.contains('&') && !a.contains('`'),
            "unsafe arg {a}"
        );
    }
}

#[test]
fn loopback_url_check_accepts_only_literal_loopback_http() {
    assert!(is_loopback_url("http://127.0.0.1:8181/v1/chat/completions"));
    assert!(is_loopback_url("http://[::1]:8181/health"));
    assert!(!is_loopback_url("http://localhost:8181/"));
    assert!(!is_loopback_url("http://example.com/"));
    assert!(!is_loopback_url("https://127.0.0.1:8181/"));
    assert!(!is_loopback_url("http://127.0.0.1.evil.com/"));
    assert!(!is_loopback_url("http://user@example.com@127.0.0.1/"));
}
