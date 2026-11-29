// SPDX-License-Identifier: Apache-2.0
//! Loopback HTTP API of the assistant daemon.
//!
//! Routes: `GET /v1/health`, `GET /v1/status`, `POST /v1/ask`, `POST /v1/confirm`.
//! Requests are read with the bounded parser in `http`. Prompts and logs are
//! never written to the journal; only status codes are logged.

use std::io::{BufReader, ErrorKind};
use std::net::TcpListener;
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::assistant::{
    AskOutcome, Assistant, BackendError, ChatBackend, ChatMessage, ConfirmOutcome,
};
use crate::confirm::{CONFIRM_TTL, ConfirmationStore};
use crate::http::{HttpError, Request, read_request, write_response};
use crate::lifecycle::{ModelManager, RunSpec};
use crate::tools::{SystemCommands, ToolRunner};

pub const MAX_PROMPT_BYTES: usize = 8 * 1024;
const CLIENT_TIMEOUT: Duration = Duration::from_secs(5);
const TICK_EVERY: Duration = Duration::from_secs(30);
const IDLE_SLEEP: Duration = Duration::from_millis(20);

pub struct Api {
    assistant: Assistant,
    token: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AskRequest {
    prompt: String,
    logs: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfirmRequest {
    id: String,
    approve: bool,
}

/// Stands in for a model when none is configured. Every call fails.
struct NoModel;
impl ChatBackend for NoModel {
    fn complete(&mut self, _messages: &[ChatMessage]) -> Result<String, BackendError> {
        Err(BackendError("no model backend configured".into()))
    }
}

impl Api {
    pub fn new(assistant: Assistant) -> Self {
        Self {
            assistant,
            token: None,
        }
    }

    /// Require `Authorization: Bearer <token>` on every action endpoint.
    #[must_use]
    pub fn with_token(mut self, token: String) -> Self {
        self.token = Some(token);
        self
    }

    /// An API whose model is never installed, and which requires no token. Used by protocol tests.
    pub fn for_tests() -> Self {
        Self::build_for_tests(None)
    }

    /// Like `for_tests`, but requires the given bearer token.
    pub fn for_tests_with_token(token: &str) -> Self {
        Self::build_for_tests(Some(token.to_string()))
    }

    fn build_for_tests(token: Option<String>) -> Self {
        let spec = RunSpec {
            model_path: "/nonexistent/aetheros-test/model.gguf".into(),
            threads: 1,
            gpu_layers: 0,
            port: 8181,
            ctx_size: 512,
        };
        let models = ModelManager::new(Box::new(NoRunner), spec, Duration::from_secs(300));
        let tools = ToolRunner::new(
            "/nonexistent/aetheros-test/docs".into(),
            Box::new(SystemCommands),
        );
        let mut api = Self::new(Assistant::new(
            Box::new(NoModel),
            models,
            tools,
            ConfirmationStore::new(CONFIRM_TTL),
        ));
        api.token = token;
        api
    }

    pub fn tick(&mut self, now: Instant) -> bool {
        self.assistant.tick(now)
    }
}

struct NoRunner;
impl crate::lifecycle::ModelRunner for NoRunner {
    fn start(&mut self, _spec: &RunSpec) -> Result<(), String> {
        Err("no runner configured".into())
    }
    fn stop(&mut self) {}
    fn is_alive(&mut self) -> bool {
        false
    }
}

fn json(status: u16, value: &serde_json::Value) -> (u16, Vec<u8>) {
    (status, value.to_string().into_bytes())
}

fn bad(message: &str) -> (u16, Vec<u8>) {
    json(
        400,
        &serde_json::json!({"status": "error", "message": message}),
    )
}

fn ask(req: &Request, api: &mut Api) -> (u16, Vec<u8>) {
    let parsed: AskRequest = match serde_json::from_slice(&req.body) {
        Ok(p) => p,
        Err(e) => return bad(&format!("invalid request: {e}")),
    };
    let prompt = parsed.prompt.trim();
    if prompt.is_empty() {
        return bad("prompt must not be empty");
    }
    if prompt.len() > MAX_PROMPT_BYTES {
        return bad("prompt is too long");
    }
    let outcome = api
        .assistant
        .ask(prompt, parsed.logs.as_deref(), Instant::now());
    match outcome {
        AskOutcome::Answer(text) => json(
            200,
            &serde_json::json!({"status": "answer", "answer": text}),
        ),
        AskOutcome::ConfirmationRequired { id, description } => json(
            200,
            &serde_json::json!({"status": "confirmation_required", "id": id, "description": description}),
        ),
        AskOutcome::ModelUnavailable(message) => json(
            503,
            &serde_json::json!({"status": "model_unavailable", "message": message}),
        ),
        AskOutcome::BackendError(message) => json(
            502,
            &serde_json::json!({"status": "backend_error", "message": message}),
        ),
    }
}

fn confirm(req: &Request, api: &mut Api) -> (u16, Vec<u8>) {
    let parsed: ConfirmRequest = match serde_json::from_slice(&req.body) {
        Ok(p) => p,
        Err(e) => return bad(&format!("invalid request: {e}")),
    };
    if parsed.id.len() != 32 || !parsed.id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return bad("malformed confirmation id");
    }
    match api
        .assistant
        .confirm(&parsed.id, parsed.approve, Instant::now())
    {
        ConfirmOutcome::Applied(message) => json(
            200,
            &serde_json::json!({"status": "applied", "message": message}),
        ),
        ConfirmOutcome::Declined => json(200, &serde_json::json!({"status": "declined"})),
        ConfirmOutcome::Rejected(message) => json(
            404,
            &serde_json::json!({"status": "rejected", "message": message}),
        ),
        ConfirmOutcome::Failed(message) => json(
            500,
            &serde_json::json!({"status": "failed", "message": message}),
        ),
    }
}

/// Route one parsed request. Returns the HTTP status and a JSON body.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// True when the request carries the expected bearer token.
fn authorised(req: &Request, token: &str) -> bool {
    let expected = format!("Bearer {token}");
    req.headers.iter().any(|(name, value)| {
        name == "authorization" && constant_time_eq(value.as_bytes(), expected.as_bytes())
    })
}

/// Create a fresh random session token (64 hex characters) at `path`, mode 0600.
///
/// The token is written to a temporary file and renamed into place. A symlink or
/// other non-regular file at `path` is refused.
pub fn write_session_token(path: &Path) -> std::io::Result<String> {
    use std::fmt::Write as _;
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt;

    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| std::io::Error::other(e.to_string()))?;
    let token = bytes.iter().fold(String::new(), |mut hex, b| {
        let _ = write!(hex, "{b:02x}");
        hex
    });
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        if !meta.is_file() {
            return Err(std::io::Error::other("token path is not a regular file"));
        }
    }
    let dir = path
        .parent()
        .ok_or_else(|| std::io::Error::other("token path has no directory"))?;
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(".aether-assistd.token.{}.tmp", std::process::id()));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)?;
    let written = file
        .write_all(token.as_bytes())
        .and_then(|()| file.sync_all());
    if let Err(e) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    std::fs::rename(&tmp, path)?;
    Ok(token)
}

/// Where the session token lives: `$XDG_RUNTIME_DIR` (private to the user), or a fallback under `$HOME`.
pub fn token_path() -> PathBuf {
    match std::env::var_os("XDG_RUNTIME_DIR") {
        Some(dir) => PathBuf::from(dir).join("aether-assistd.token"),
        None => std::env::var_os("HOME")
            .map_or_else(|| PathBuf::from("/nonexistent"), PathBuf::from)
            .join(".cache/aether-assistd.token"),
    }
}

pub fn handle(req: &Request, api: &mut Api) -> (u16, Vec<u8>) {
    let protected = matches!(req.path.as_str(), "/v1/status" | "/v1/ask" | "/v1/confirm");
    if protected {
        if let Some(token) = &api.token {
            if !authorised(req, token) {
                return json(
                    401,
                    &serde_json::json!({"status": "error", "message": "missing or wrong session token"}),
                );
            }
        }
    }
    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/v1/health") => json(
            200,
            &serde_json::json!({"ok": true, "service": "aether-assistd"}),
        ),
        ("GET", "/v1/status") => json(
            200,
            &serde_json::json!({"ok": true, "model_loaded": api.assistant.model_loaded()}),
        ),
        ("POST", "/v1/ask") => ask(req, api),
        ("POST", "/v1/confirm") => confirm(req, api),
        (_, "/v1/health" | "/v1/status" | "/v1/ask" | "/v1/confirm") => json(
            405,
            &serde_json::json!({"status": "error", "message": "method not allowed"}),
        ),
        _ => json(
            404,
            &serde_json::json!({"status": "error", "message": "not found"}),
        ),
    }
}

fn handle_connection(stream: &TcpStream, api: &mut Api) {
    let _ = stream.set_read_timeout(Some(CLIENT_TIMEOUT));
    let _ = stream.set_write_timeout(Some(CLIENT_TIMEOUT));
    let mut reader = BufReader::new(stream);
    let (status, body) = match read_request(&mut reader) {
        Ok(req) => handle(&req, api),
        Err(HttpError::HeadersTooLarge) => (
            431,
            b"{\"status\":\"error\",\"message\":\"headers too large\"}".to_vec(),
        ),
        Err(HttpError::BodyTooLarge) => (
            413,
            b"{\"status\":\"error\",\"message\":\"body too large\"}".to_vec(),
        ),
        Err(HttpError::Io(_)) => return, // silent or slow client: just close
        Err(_) => (
            400,
            b"{\"status\":\"error\",\"message\":\"bad request\"}".to_vec(),
        ),
    };
    let mut out = stream;
    let _ = write_response(&mut out, status, &body);
    eprintln!("aether-assistd: {status}");
}

/// Serve until `max_requests` connections have been handled (`None` means forever).
/// Also runs the idle-unload check every 30 seconds.
pub fn serve(
    listener: &TcpListener,
    mut api: Api,
    max_requests: Option<usize>,
) -> std::io::Result<()> {
    listener.set_nonblocking(true)?;
    let mut served = 0usize;
    let mut last_tick = Instant::now();
    loop {
        match listener.accept() {
            Ok((stream, _)) => {
                stream.set_nonblocking(false)?;
                handle_connection(&stream, &mut api);
                served += 1;
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => thread::sleep(IDLE_SLEEP),
            Err(e) => return Err(e),
        }
        if last_tick.elapsed() >= TICK_EVERY {
            api.tick(Instant::now());
            last_tick = Instant::now();
        }
        if max_requests.is_some_and(|m| served >= m) {
            return Ok(());
        }
    }
}
