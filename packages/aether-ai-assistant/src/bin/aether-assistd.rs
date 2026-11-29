// SPDX-License-Identifier: Apache-2.0
//! aether-assistd: per-user loopback assistant daemon.
//!
//! Starts `llama-server` on demand (bound to 127.0.0.1), serves the loopback API,
//! and unloads the model after five idle minutes to free RAM.

use std::net::TcpListener;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use aether_ai::assistant::Assistant;
use aether_ai::backend::LlamaChat;
use aether_ai::config::Config;
use aether_ai::confirm::{CONFIRM_TTL, ConfirmationStore};
use aether_ai::hardware::{GpuBackend, detect, select_model};
use aether_ai::lifecycle::{LlamaServerRunner, ModelManager, RunSpec};
use aether_ai::server::{Api, serve, token_path, write_session_token};
use aether_ai::tools::{SystemCommands, ToolRunner};

fn usage() -> ExitCode {
    eprintln!(
        "usage: aether-assistd [--listen ADDR] [--llama-port PORT] [--llama-bin PATH] \
         [--models-dir DIR] [--docs-root DIR] [--idle-secs N]"
    );
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let home =
        std::env::var_os("HOME").map_or_else(|| PathBuf::from("/nonexistent"), PathBuf::from);
    let mut cfg = Config::for_home(&home);
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        let value = args.get(i + 1).cloned();
        let Some(value) = value else { return usage() };
        match args[i].as_str() {
            "--listen" => match value.parse() {
                Ok(a) => cfg.listen = a,
                Err(_) => return usage(),
            },
            "--llama-port" => match value.parse() {
                Ok(p) => cfg.llama_port = p,
                Err(_) => return usage(),
            },
            "--llama-bin" => cfg.llama_bin = PathBuf::from(value),
            "--models-dir" => cfg.models_dir = PathBuf::from(value),
            "--docs-root" => cfg.docs_root = PathBuf::from(value),
            "--idle-secs" => match value.parse::<u64>() {
                Ok(s) => cfg.idle_unload = Duration::from_secs(s),
                Err(_) => return usage(),
            },
            _ => return usage(),
        }
        i += 2;
    }
    if let Err(e) = cfg.validate() {
        eprintln!("aether-assistd: invalid configuration: {e}");
        return ExitCode::from(2);
    }

    let hw = detect(std::path::Path::new("/"));
    let choice = select_model(&hw);
    let gpu_layers = if hw.gpu == GpuBackend::None { 0 } else { 99 };
    eprintln!(
        "aether-assistd: profile {:?}, {} threads, gpu {:?}",
        choice.profile, hw.cpu_threads, hw.gpu
    );

    let spec = RunSpec {
        model_path: cfg.models_dir.join(choice.file_name),
        threads: hw.cpu_threads,
        gpu_layers,
        port: cfg.llama_port,
        ctx_size: cfg.ctx_size,
    };
    let models = ModelManager::new(
        Box::new(LlamaServerRunner::new(cfg.llama_bin.clone())),
        spec,
        cfg.idle_unload,
    );
    let backend = match LlamaChat::new(&format!("http://127.0.0.1:{}", cfg.llama_port)) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("aether-assistd: {e}");
            return ExitCode::from(2);
        }
    };
    let tools = ToolRunner::new(cfg.docs_root.clone(), Box::new(SystemCommands));
    let assistant = Assistant::new(
        Box::new(backend),
        models,
        tools,
        ConfirmationStore::new(CONFIRM_TTL),
    );

    let listener = match TcpListener::bind(cfg.listen) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("aether-assistd: cannot bind {}: {e}", cfg.listen);
            return ExitCode::FAILURE;
        }
    };
    let token_file = token_path();
    let token = match write_session_token(&token_file) {
        Ok(t) => t,
        Err(e) => {
            eprintln!(
                "aether-assistd: cannot write session token to {}: {e}",
                token_file.display()
            );
            return ExitCode::FAILURE;
        }
    };
    eprintln!("aether-assistd: listening on {}", cfg.listen);
    match serve(&listener, Api::new(assistant).with_token(token), None) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("aether-assistd: server stopped: {e}");
            ExitCode::FAILURE
        }
    }
}
