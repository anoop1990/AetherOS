// SPDX-License-Identifier: Apache-2.0
//! Tool-call parsing, validation and execution.
//!
//! The model may request only the tools below. Arguments are validated against
//! strict types, and commands are spawned with fixed absolute paths and argv
//! arrays. No shell is involved, so model output cannot inject a command.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::Deserialize;

use crate::actions::ApplyAction;

pub const JOURNALCTL: &str = "/usr/bin/journalctl";
pub const IP: &str = "/usr/sbin/ip";
pub const DF: &str = "/usr/bin/df";

const MAX_OUTPUT_BYTES: usize = 8 * 1024;
const MAX_FILE_BYTES: u64 = 1024 * 1024;
const MAX_HITS: usize = 20;
const MAX_SEARCH_DEPTH: usize = 4;
const MAX_SEARCH_ENTRIES: usize = 5000;
const DOC_EXTENSIONS: [&str; 6] = ["txt", "md", "log", "conf", "csv", "rst"];
const PRIORITIES: [&str; 8] = [
    "emerg", "alert", "crit", "err", "warning", "notice", "info", "debug",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolError {
    UnknownTool(String),
    BadArguments(String),
    Malformed(String),
}

impl fmt::Display for ToolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownTool(t) => write!(f, "unknown tool {t:?}"),
            Self::BadArguments(e) => write!(f, "bad arguments: {e}"),
            Self::Malformed(e) => write!(f, "malformed tool call: {e}"),
        }
    }
}

impl std::error::Error for ToolError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalArgs {
    pub unit: Option<String>,
    pub priority: Option<String>,
    pub lines: u32,
    pub since_minutes: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchArgs {
    pub query: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolCall {
    InspectJournalLogs(JournalArgs),
    CheckNetworkDiagnostics,
    CheckDiskAndMemory,
    SearchLocalDocuments(SearchArgs),
    ApplySystemSetting(ApplyAction),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolOutcome {
    Output(String),
    NeedsConfirmation(ApplyAction),
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandOutput {
    pub success: bool,
    pub stdout: String,
}

/// Runs a fixed program with an argv array. Implemented for real processes and for test doubles.
pub trait CommandRunner {
    fn run(&self, program: &str, args: &[String]) -> io::Result<CommandOutput>;
}

/// Spawns real processes with a cleared environment and no stdin.
pub struct SystemCommands;

impl CommandRunner for SystemCommands {
    fn run(&self, program: &str, args: &[String]) -> io::Result<CommandOutput> {
        let out = Command::new(program)
            .args(args)
            .env_clear()
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .output()?;
        Ok(CommandOutput {
            success: out.status.success(),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        })
    }
}

fn truncate(text: &str) -> String {
    if text.len() <= MAX_OUTPUT_BYTES {
        return text.to_string();
    }
    let mut end = MAX_OUTPUT_BYTES;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\n[truncated]", &text[..end])
}

/// Unit names: letters, digits and `@._-`, not starting with `-`, at most 128 bytes.
pub fn validate_unit_name(name: &str) -> Result<(), ToolError> {
    let ok = (1..=128).contains(&name.len())
        && !name.starts_with('-')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'@' | b'.' | b'_' | b'-'));
    if ok {
        Ok(())
    } else {
        Err(ToolError::BadArguments(format!(
            "invalid unit name {name:?}"
        )))
    }
}

fn strip_fences(text: &str) -> &str {
    let t = text.trim();
    let t = t
        .strip_prefix("```json")
        .or_else(|| t.strip_prefix("```"))
        .unwrap_or(t);
    t.strip_suffix("```").unwrap_or(t).trim()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoArgs {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct JournalRaw {
    unit: Option<String>,
    priority: Option<String>,
    lines: Option<u32>,
    since_minutes: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SearchRaw {
    query: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ApplyRaw {
    setting: String,
    value: i64,
}

fn parse_args<T: serde::de::DeserializeOwned>(value: serde_json::Value) -> Result<T, ToolError> {
    serde_json::from_value(value).map_err(|e| ToolError::BadArguments(e.to_string()))
}

/// Parse a tool call. `Ok(None)` means the text is an ordinary answer.
pub fn parse_tool_call(text: &str) -> Result<Option<ToolCall>, ToolError> {
    let body = strip_fences(text);
    if !body.starts_with('{') {
        return Ok(None);
    }
    let Ok(serde_json::Value::Object(mut obj)) = serde_json::from_str::<serde_json::Value>(body)
    else {
        return Ok(None);
    };
    let Some(name_value) = obj.remove("tool") else {
        return Ok(None);
    };
    let name = name_value
        .as_str()
        .ok_or_else(|| ToolError::Malformed("tool name must be a string".into()))?
        .to_string();
    let args = obj
        .remove("arguments")
        .unwrap_or_else(|| serde_json::json!({}));
    if let Some(extra) = obj.keys().next() {
        return Err(ToolError::Malformed(format!("unexpected field {extra:?}")));
    }

    let call = match name.as_str() {
        "inspect_journal_logs" => {
            let raw: JournalRaw = parse_args(args)?;
            if let Some(unit) = &raw.unit {
                validate_unit_name(unit)?;
            }
            if let Some(p) = &raw.priority {
                if !PRIORITIES.contains(&p.as_str()) {
                    return Err(ToolError::BadArguments(format!(
                        "priority {p:?} is not allowed"
                    )));
                }
            }
            let lines = raw.lines.unwrap_or(100);
            if !(1..=200).contains(&lines) {
                return Err(ToolError::BadArguments(
                    "lines must be between 1 and 200".into(),
                ));
            }
            if let Some(s) = raw.since_minutes {
                if !(1..=10_080).contains(&s) {
                    return Err(ToolError::BadArguments(
                        "since_minutes must be between 1 and 10080".into(),
                    ));
                }
            }
            ToolCall::InspectJournalLogs(JournalArgs {
                unit: raw.unit,
                priority: raw.priority,
                lines,
                since_minutes: raw.since_minutes,
            })
        }
        "check_network_diagnostics" => {
            let _: NoArgs = parse_args(args)?;
            ToolCall::CheckNetworkDiagnostics
        }
        "check_disk_and_memory" => {
            let _: NoArgs = parse_args(args)?;
            ToolCall::CheckDiskAndMemory
        }
        "search_local_documents" => {
            let raw: SearchRaw = parse_args(args)?;
            let q = raw.query.trim();
            if !(1..=128).contains(&q.len()) || q.chars().any(char::is_control) {
                return Err(ToolError::BadArguments(
                    "query must be 1-128 printable characters".into(),
                ));
            }
            ToolCall::SearchLocalDocuments(SearchArgs {
                query: q.to_string(),
            })
        }
        "apply_system_setting" => {
            let raw: ApplyRaw = parse_args(args)?;
            let action = ApplyAction::parse(&raw.setting, raw.value)
                .map_err(|e| ToolError::BadArguments(e.to_string()))?;
            ToolCall::ApplySystemSetting(action)
        }
        other => return Err(ToolError::UnknownTool(other.to_string())),
    };
    Ok(Some(call))
}

pub struct ToolRunner {
    docs_root: PathBuf,
    cmd: Box<dyn CommandRunner>,
}

impl ToolRunner {
    pub fn new(docs_root: PathBuf, cmd: Box<dyn CommandRunner>) -> Self {
        Self { docs_root, cmd }
    }

    /// The command runner, shared with the confirmed-change path.
    pub fn commands(&self) -> &dyn CommandRunner {
        self.cmd.as_ref()
    }

    pub fn execute(&self, call: &ToolCall) -> ToolOutcome {
        match call {
            ToolCall::InspectJournalLogs(a) => self.journal(a),
            ToolCall::CheckNetworkDiagnostics => self.run(IP, &["-brief", "address"]),
            ToolCall::CheckDiskAndMemory => self.disk_and_memory(),
            ToolCall::SearchLocalDocuments(a) => {
                ToolOutcome::Output(search_documents(&self.docs_root, &a.query))
            }
            // Never executed here. The assistant asks the user first.
            ToolCall::ApplySystemSetting(action) => ToolOutcome::NeedsConfirmation(action.clone()),
        }
    }

    fn run(&self, program: &str, args: &[&str]) -> ToolOutcome {
        let owned: Vec<String> = args.iter().map(|s| (*s).to_string()).collect();
        match self.cmd.run(program, &owned) {
            Ok(out) if out.success => ToolOutcome::Output(truncate(&out.stdout)),
            Ok(_) => ToolOutcome::Failed(format!("{program} reported an error")),
            Err(e) => ToolOutcome::Failed(format!("{program} could not run: {e}")),
        }
    }

    fn journal(&self, a: &JournalArgs) -> ToolOutcome {
        let mut argv: Vec<String> = vec![
            "--no-pager".into(),
            "--output=short-iso".into(),
            "-n".into(),
            a.lines.to_string(),
        ];
        if let Some(p) = &a.priority {
            argv.extend(["-p".into(), p.clone()]);
        }
        if let Some(u) = &a.unit {
            argv.extend(["-u".into(), u.clone()]);
        }
        if let Some(s) = a.since_minutes {
            argv.extend(["--since".into(), format!("-{s}min")]);
        }
        match self.cmd.run(JOURNALCTL, &argv) {
            Ok(out) if out.success => ToolOutcome::Output(truncate(&out.stdout)),
            Ok(_) => ToolOutcome::Failed(
                "journalctl could not read the journal (is this user in systemd-journal?)".into(),
            ),
            Err(e) => ToolOutcome::Failed(format!("journalctl could not run: {e}")),
        }
    }

    fn disk_and_memory(&self) -> ToolOutcome {
        let disk = match self.run(DF, &["-P", "-x", "tmpfs"]) {
            ToolOutcome::Output(s) => s,
            other => return other,
        };
        let meminfo = fs::read_to_string("/proc/meminfo").unwrap_or_default();
        let mut memory = String::new();
        for line in meminfo.lines() {
            if ["MemTotal:", "MemAvailable:", "SwapTotal:", "SwapFree:"]
                .iter()
                .any(|k| line.starts_with(k))
            {
                memory.push_str(line);
                memory.push('\n');
            }
        }
        ToolOutcome::Output(truncate(&format!("{disk}\n{memory}")))
    }
}

/// Search allowlisted text files under `root`. Symlinks are never followed.
pub fn search_documents(root: &Path, query: &str) -> String {
    let needle = query.to_lowercase();
    let mut hits: Vec<serde_json::Value> = Vec::new();
    let mut visited = 0usize;
    search_dir(root, root, &needle, 0, &mut visited, &mut hits);
    serde_json::Value::Array(hits).to_string()
}

fn search_dir(
    root: &Path,
    dir: &Path,
    needle: &str,
    depth: usize,
    visited: &mut usize,
    hits: &mut Vec<serde_json::Value>,
) {
    if depth > MAX_SEARCH_DEPTH {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.filter_map(Result::ok).map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if hits.len() >= MAX_HITS || *visited >= MAX_SEARCH_ENTRIES {
            return;
        }
        *visited += 1;
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            search_dir(root, &path, needle, depth + 1, visited, hits);
            continue;
        }
        if !meta.is_file() || meta.len() > MAX_FILE_BYTES {
            continue;
        }
        let allowed = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| DOC_EXTENSIONS.contains(&e));
        if !allowed {
            continue;
        }
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        let rel = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .display()
            .to_string();
        for (n, line) in text.lines().enumerate() {
            if hits.len() >= MAX_HITS {
                return;
            }
            if line.to_lowercase().contains(needle) {
                let snippet: String = line.chars().take(200).collect();
                hits.push(serde_json::json!({"file": rel, "line": n + 1, "text": snippet}));
            }
        }
    }
}
