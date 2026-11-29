// SPDX-License-Identifier: Apache-2.0
//! ask-os: ask the local assistant a question, optionally with piped log input.
//!
//! Examples:
//!   ask-os why is my disk full
//!   journalctl -p err -n 200 | ask-os what failed in these logs
//!
//! Piped input is treated as data. It is never executed. Privileged changes
//! are only approved from an interactive terminal, never from piped input.
//!
//! Exit codes: 0 ok, 1 cannot reach daemon, 2 usage, 3 confirmation needed but no terminal,
//! 4 model not installed, 5 model backend error, 6 daemon returned an error.

use std::io::{self, IsTerminal, Read, Write};
use std::net::SocketAddr;
use std::process::ExitCode;
use std::time::Duration;

use aether_ai::config::is_loopback_addr;
use aether_ai::http::{post_json, post_json_bearer};
use aether_ai::server::token_path;

const DEFAULT_DAEMON: &str = "127.0.0.1:8765";
const MAX_STDIN_BYTES: usize = 64 * 1024;
const DEFAULT_LOG_QUESTION: &str =
    "Summarise what these logs show and what most likely went wrong.";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(300);
const CONFIRM_TIMEOUT: Duration = Duration::from_secs(120);

fn usage() -> ExitCode {
    eprintln!(
        "usage: ask-os [--daemon ADDR] <question...>\n       some-command | ask-os [question...]"
    );
    ExitCode::from(2)
}

fn read_piped_logs() -> io::Result<Option<String>> {
    let stdin = io::stdin();
    if stdin.is_terminal() {
        return Ok(None);
    }
    let mut buf = Vec::new();
    stdin
        .lock()
        .take(MAX_STDIN_BYTES as u64 + 1)
        .read_to_end(&mut buf)?;
    let truncated = buf.len() > MAX_STDIN_BYTES;
    buf.truncate(MAX_STDIN_BYTES);
    let mut text = String::from_utf8_lossy(&buf).into_owned();
    if truncated {
        text.push_str("\n[input truncated at 64 KiB]");
    }
    Ok(if text.trim().is_empty() {
        None
    } else {
        Some(text)
    })
}

fn post(
    addr: SocketAddr,
    path: &str,
    body: &serde_json::Value,
    timeout: Duration,
) -> Result<serde_json::Value, (u8, String)> {
    let payload = body.to_string();
    let token = std::fs::read_to_string(token_path())
        .ok()
        .map(|t| t.trim().to_string());
    let sent = match &token {
        Some(t) => post_json_bearer(addr, path, payload.as_bytes(), timeout, t),
        None => post_json(addr, path, payload.as_bytes(), timeout),
    };
    let resp = sent.map_err(|e| (1, format!("cannot reach aether-assistd on {addr}: {e}")))?;
    if resp.status == 401 {
        return Err((
            1,
            "not authorised: aether-assistd is not running in this session".into(),
        ));
    }
    let value: serde_json::Value =
        serde_json::from_slice(&resp.body).unwrap_or(serde_json::Value::Null);
    if resp.status == 404 && value["status"] != "rejected" {
        return Err((6, "daemon endpoint not found".into()));
    }
    Ok(value)
}

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut daemon = DEFAULT_DAEMON.to_string();
    if args.first().map(String::as_str) == Some("--daemon") {
        if args.len() < 2 {
            return usage();
        }
        daemon = args.remove(1);
        args.remove(0);
    }
    // `--` ends option parsing, so question text that looks like a flag stays a question.
    if args.first().map(String::as_str) == Some("--") {
        args.remove(0);
    }
    let addr: SocketAddr = match daemon.parse() {
        Ok(a) if is_loopback_addr(&a) => a,
        _ => {
            eprintln!("ask-os: --daemon must be a loopback address such as 127.0.0.1:8765");
            return ExitCode::from(2);
        }
    };

    let logs = match read_piped_logs() {
        Ok(l) => l,
        Err(e) => {
            eprintln!("ask-os: cannot read piped input: {e}");
            return ExitCode::from(2);
        }
    };
    let question = args.join(" ");
    let prompt = match (question.trim().is_empty(), logs.is_some()) {
        (true, true) => DEFAULT_LOG_QUESTION.to_string(),
        (true, false) => return usage(),
        (false, _) => question.trim().to_string(),
    };

    let mut body = serde_json::json!({"prompt": prompt});
    if let Some(l) = &logs {
        body["logs"] = serde_json::Value::String(l.clone());
    }
    let reply = match post(addr, "/v1/ask", &body, REQUEST_TIMEOUT) {
        Ok(v) => v,
        Err((code, msg)) => {
            eprintln!("ask-os: {msg}");
            return ExitCode::from(code);
        }
    };

    match reply["status"].as_str() {
        Some("answer") => {
            println!("{}", reply["answer"].as_str().unwrap_or(""));
            ExitCode::SUCCESS
        }
        Some("confirmation_required") => handle_confirmation(addr, &reply),
        Some("model_unavailable") => {
            eprintln!(
                "ask-os: {}",
                reply["message"].as_str().unwrap_or("model unavailable")
            );
            ExitCode::from(4)
        }
        Some("backend_error") => {
            eprintln!(
                "ask-os: {}",
                reply["message"].as_str().unwrap_or("model error")
            );
            ExitCode::from(5)
        }
        _ => {
            eprintln!(
                "ask-os: {}",
                reply["message"]
                    .as_str()
                    .unwrap_or("unexpected daemon reply")
            );
            ExitCode::from(6)
        }
    }
}

fn handle_confirmation(addr: SocketAddr, reply: &serde_json::Value) -> ExitCode {
    let description = reply["description"].as_str().unwrap_or("a system change");
    let id = reply["id"].as_str().unwrap_or("");
    if !io::stdin().is_terminal() {
        eprintln!(
            "ask-os: \"{description}\" needs your approval. Run ask-os in an interactive terminal to approve it."
        );
        return ExitCode::from(3);
    }
    eprint!("{description}? This needs your administrator password. [y/N] ");
    let _ = io::stderr().flush();
    let mut answer = String::new();
    if io::stdin().read_line(&mut answer).is_err() {
        return ExitCode::from(3);
    }
    let approve = matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes");
    let body = serde_json::json!({"id": id, "approve": approve});
    match post(addr, "/v1/confirm", &body, CONFIRM_TIMEOUT) {
        Ok(v) => match v["status"].as_str() {
            Some("applied") => {
                println!("{}", v["message"].as_str().unwrap_or("applied"));
                ExitCode::SUCCESS
            }
            Some("declined") => {
                println!("No change made.");
                ExitCode::SUCCESS
            }
            _ => {
                eprintln!(
                    "ask-os: {}",
                    v["message"]
                        .as_str()
                        .unwrap_or("the change was not applied")
                );
                ExitCode::from(6)
            }
        },
        Err((code, msg)) => {
            eprintln!("ask-os: {msg}");
            ExitCode::from(code)
        }
    }
}
