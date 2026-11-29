// SPDX-License-Identifier: Apache-2.0
//! Strict tool-call parsing, argument validation, path safety and exact command construction.
//! Written before implementation (TDD).
use std::fs;
use std::io;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::sync::{Arc, Mutex};

use aether_ai::actions::{ApplyAction, Setting};
use aether_ai::tools::{
    CommandOutput, CommandRunner, ToolCall, ToolError, ToolOutcome, ToolRunner, parse_tool_call,
    validate_unit_name,
};

type Calls = Arc<Mutex<Vec<(String, Vec<String>)>>>;

struct Recording {
    calls: Calls,
    stdout: String,
}

impl CommandRunner for Recording {
    fn run(&self, program: &str, args: &[String]) -> io::Result<CommandOutput> {
        self.calls
            .lock()
            .unwrap()
            .push((program.to_string(), args.to_vec()));
        Ok(CommandOutput {
            success: true,
            stdout: self.stdout.clone(),
        })
    }
}

fn runner(stdout: &str) -> (Box<dyn CommandRunner>, Calls) {
    let calls: Calls = Arc::new(Mutex::new(Vec::new()));
    (
        Box::new(Recording {
            calls: Arc::clone(&calls),
            stdout: stdout.into(),
        }),
        calls,
    )
}

fn tools(docs: &Path, stdout: &str) -> (ToolRunner, Calls) {
    let (cmd, calls) = runner(stdout);
    (ToolRunner::new(docs.to_path_buf(), cmd), calls)
}

// ---- parsing -------------------------------------------------------------

#[test]
fn plain_prose_is_not_a_tool_call() {
    assert!(parse_tool_call("Your disk is 80% full.").unwrap().is_none());
}

#[test]
fn parses_fenced_tool_call() {
    let text = "```json\n{\"tool\":\"check_disk_and_memory\",\"arguments\":{}}\n```";
    assert_eq!(
        parse_tool_call(text).unwrap(),
        Some(ToolCall::CheckDiskAndMemory)
    );
}

#[test]
fn unknown_tool_name_is_rejected() {
    let text = r#"{"tool":"rm_rf_home","arguments":{}}"#;
    assert!(matches!(
        parse_tool_call(text),
        Err(ToolError::UnknownTool(_))
    ));
}

#[test]
fn unknown_argument_fields_are_rejected() {
    let text =
        r#"{"tool":"inspect_journal_logs","arguments":{"unit":"sshd.service","exec":"/bin/sh"}}"#;
    assert!(matches!(
        parse_tool_call(text),
        Err(ToolError::BadArguments(_))
    ));
}

#[test]
fn journal_arguments_are_bounded() {
    let too_many = r#"{"tool":"inspect_journal_logs","arguments":{"lines":5000}}"#;
    assert!(parse_tool_call(too_many).is_err());
    let bad_prio = r#"{"tool":"inspect_journal_logs","arguments":{"priority":"root"}}"#;
    assert!(parse_tool_call(bad_prio).is_err());
}

#[test]
fn unit_names_cannot_smuggle_options_or_shell_syntax() {
    for bad in [
        "-x",
        "sshd;rm -rf /",
        "a b",
        "$(id)",
        "",
        "../../etc/passwd",
        "x".repeat(200).as_str(),
    ] {
        assert!(validate_unit_name(bad).is_err(), "accepted {bad:?}");
    }
    assert!(validate_unit_name("ssh.service").is_ok());
    assert!(validate_unit_name("getty@tty1.service").is_ok());
}

#[test]
fn search_query_rejects_control_characters() {
    let text = "{\"tool\":\"search_local_documents\",\"arguments\":{\"query\":\"a\\u0000b\"}}";
    assert!(parse_tool_call(text).is_err());
}

// ---- execution: exact argv, no shell -------------------------------------

#[test]
fn journal_tool_builds_fixed_argv_without_a_shell() {
    let dir = tempfile::tempdir().unwrap();
    let (t, calls) = tools(dir.path(), "line one\n");
    let call = parse_tool_call(r#"{"tool":"inspect_journal_logs","arguments":{"unit":"ssh.service","priority":"err","lines":20,"since_minutes":60}}"#).unwrap().unwrap();
    let out = t.execute(&call);
    assert!(matches!(out, ToolOutcome::Output(ref s) if s.contains("line one")));
    let recorded = calls.lock().unwrap().clone();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].0, "/usr/bin/journalctl");
    assert_eq!(
        recorded[0].1,
        vec![
            "--no-pager",
            "--output=short-iso",
            "-n",
            "20",
            "-p",
            "err",
            "-u",
            "ssh.service",
            "--since",
            "-60min"
        ]
        .into_iter()
        .map(String::from)
        .collect::<Vec<_>>()
    );
}

#[test]
fn network_and_disk_tools_run_fixed_commands_only() {
    let dir = tempfile::tempdir().unwrap();
    let (t, calls) = tools(dir.path(), "");
    t.execute(&ToolCall::CheckNetworkDiagnostics);
    t.execute(&ToolCall::CheckDiskAndMemory);
    let recorded = calls.lock().unwrap().clone();
    assert_eq!(
        recorded[0],
        (
            "/usr/sbin/ip".into(),
            vec!["-brief".into(), "address".into()]
        )
    );
    assert_eq!(
        recorded[1],
        (
            "/usr/bin/df".into(),
            vec!["-P".into(), "-x".into(), "tmpfs".into()]
        )
    );
}

#[test]
fn tool_output_is_truncated() {
    let dir = tempfile::tempdir().unwrap();
    let (t, _) = tools(dir.path(), &"x".repeat(100_000));
    match t.execute(&ToolCall::CheckDiskAndMemory) {
        ToolOutcome::Output(s) => assert!(
            s.len() <= 8 * 1024 + 64,
            "output not truncated: {}",
            s.len()
        ),
        other => panic!("unexpected {other:?}"),
    }
}

// ---- document search: no traversal, no symlinks, bounded -----------------

#[test]
fn document_search_finds_matches_inside_the_docs_root() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("notes")).unwrap();
    fs::write(
        dir.path().join("notes/todo.md"),
        "Renew the VPN certificate\nbuy milk\n",
    )
    .unwrap();
    let (t, calls) = tools(dir.path(), "");
    let call = parse_tool_call(r#"{"tool":"search_local_documents","arguments":{"query":"vpn"}}"#)
        .unwrap()
        .unwrap();
    match t.execute(&call) {
        ToolOutcome::Output(s) => {
            assert!(s.contains("notes/todo.md"));
            assert!(s.contains("Renew the VPN certificate"));
        }
        other => panic!("unexpected {other:?}"),
    }
    assert!(
        calls.lock().unwrap().is_empty(),
        "document search must not spawn processes"
    );
}

#[test]
fn document_search_never_follows_symlinks_out_of_the_root() {
    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    fs::write(
        outside.path().join("secret.txt"),
        "the vpn password is hunter2",
    )
    .unwrap();
    symlink(
        outside.path().join("secret.txt"),
        dir.path().join("link.txt"),
    )
    .unwrap();
    let (t, _) = tools(dir.path(), "");
    let call =
        parse_tool_call(r#"{"tool":"search_local_documents","arguments":{"query":"hunter2"}}"#)
            .unwrap()
            .unwrap();
    match t.execute(&call) {
        ToolOutcome::Output(s) => assert!(!s.contains("hunter2"), "symlink escaped the root: {s}"),
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn document_search_skips_unlisted_extensions_and_large_files() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("payload.exe"), "needle").unwrap();
    fs::write(
        dir.path().join("big.txt"),
        format!("needle {}", "x".repeat(2 * 1024 * 1024)),
    )
    .unwrap();
    fs::write(dir.path().join("ok.txt"), "needle in a haystack").unwrap();
    let (t, _) = tools(dir.path(), "");
    let call =
        parse_tool_call(r#"{"tool":"search_local_documents","arguments":{"query":"needle"}}"#)
            .unwrap()
            .unwrap();
    match t.execute(&call) {
        ToolOutcome::Output(s) => {
            assert!(s.contains("ok.txt"));
            assert!(!s.contains("payload.exe"));
            assert!(!s.contains("big.txt"));
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn missing_docs_root_is_an_empty_result_not_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let (t, _) = tools(&dir.path().join("absent"), "");
    let call = parse_tool_call(r#"{"tool":"search_local_documents","arguments":{"query":"x"}}"#)
        .unwrap()
        .unwrap();
    assert!(matches!(t.execute(&call), ToolOutcome::Output(ref s) if s.contains("[]")));
}

// ---- privileged setting: never executed directly ---------------------------

#[test]
fn apply_setting_only_requests_confirmation_and_runs_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (t, calls) = tools(dir.path(), "");
    let call = parse_tool_call(
        r#"{"tool":"apply_system_setting","arguments":{"setting":"vm.swappiness","value":10}}"#,
    )
    .unwrap()
    .unwrap();
    match t.execute(&call) {
        ToolOutcome::NeedsConfirmation(action) => {
            assert_eq!(
                action,
                ApplyAction {
                    setting: Setting::VmSwappiness,
                    value: 10
                }
            );
        }
        other => panic!("unexpected {other:?}"),
    }
    assert!(
        calls.lock().unwrap().is_empty(),
        "privileged change executed without confirmation"
    );
}

#[test]
fn apply_setting_rejects_unknown_settings_and_out_of_range_values() {
    assert!(ApplyAction::parse("kernel.panic", 1).is_err());
    assert!(ApplyAction::parse("vm.swappiness", 101).is_err());
    assert!(ApplyAction::parse("vm.swappiness", -1).is_err());
    assert!(ApplyAction::parse("journal.retention_days", 0).is_err());
    assert!(ApplyAction::parse("journal.retention_days", 366).is_err());
    assert!(ApplyAction::parse("journal.retention_days", 30).is_ok());
}

#[test]
fn apply_action_exposes_its_pkexec_argv_exactly() {
    let action = ApplyAction::parse("vm.swappiness", 10).unwrap();
    assert_eq!(action.helper_args(), vec!["apply", "vm.swappiness", "10"]);
}

#[test]
fn describe_text_names_the_change_for_the_user() {
    let action = ApplyAction::parse("vm.swappiness", 10).unwrap();
    assert_eq!(action.describe(), "Set vm.swappiness to 10");
}
