// SPDX-License-Identifier: Apache-2.0
//! ask-os CLI behaviour (piped logs, loopback-only, no unattended approval), the overlay
//! launcher, and packaging policy (polkit, hardened user unit, hotkey). Written before implementation (TDD).
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;

fn ask_os() -> Command {
    Command::new(env!("CARGO_BIN_EXE_ask-os"))
}

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// Serve `replies` in order, one per request; returns the captured request bodies.
fn fake_daemon(
    replies: Vec<&'static str>,
) -> (
    std::net::SocketAddr,
    Arc<Mutex<Vec<String>>>,
    thread::JoinHandle<()>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let captured: Arc<Mutex<Vec<String>>> = Arc::default();
    let cap = Arc::clone(&captured);
    let handle = thread::spawn(move || {
        for reply in replies {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut len = 0usize;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" || line.is_empty() {
                    break;
                }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap();
                }
            }
            let mut body = vec![0u8; len];
            reader.read_exact(&mut body).unwrap();
            cap.lock().unwrap().push(String::from_utf8(body).unwrap());
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                reply.len(),
                reply
            );
            stream.write_all(resp.as_bytes()).unwrap();
        }
    });
    (addr, captured, handle)
}

#[test]
fn refuses_a_non_loopback_daemon_address_before_connecting() {
    let out = ask_os()
        .args(["--daemon", "203.0.113.5:8765", "hello"])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("loopback"));
}

#[test]
fn no_question_and_no_piped_input_is_a_usage_error() {
    let out = ask_os().stdin(Stdio::null()).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn piped_logs_are_sent_as_log_data_with_the_question() {
    let (addr, captured, handle) =
        fake_daemon(vec![r#"{"status":"answer","answer":"disk is full"}"#]);
    let mut child = ask_os()
        .args([
            "--daemon",
            &addr.to_string(),
            "why",
            "is",
            "this",
            "failing?",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"ENOSPC: no space left on device\n")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    handle.join().unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("disk is full"));
    let body: serde_json::Value = serde_json::from_str(&captured.lock().unwrap()[0]).unwrap();
    assert_eq!(body["prompt"], "why is this failing?");
    assert!(body["logs"].as_str().unwrap().contains("ENOSPC"));
}

#[test]
fn piped_input_is_never_auto_approved_for_privileged_changes() {
    let confirm_required = r#"{"status":"confirmation_required","id":"0123456789abcdef0123456789abcdef","description":"Set vm.swappiness to 10"}"#;
    let (addr, captured, handle) = fake_daemon(vec![confirm_required]);
    let mut child = ask_os()
        .args(["--daemon", &addr.to_string(), "tune", "swap"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"some log\n")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    // The fake daemon has no second reply, so a confirm request would block or fail.
    // Only one request must have been made.
    drop(handle);
    assert_eq!(
        captured.lock().unwrap().len(),
        1,
        "a confirm request was sent without a terminal"
    );
    assert_eq!(out.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&out.stderr).contains("interactive terminal"));
}

#[test]
fn overlay_passes_the_typed_question_as_one_argument_never_through_a_shell() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    fs::create_dir_all(&bin).unwrap();
    let record = dir.path().join("argv.txt");
    // Stub zenity returns a hostile string. Stub ask-os records its argv exactly.
    fs::write(
        bin.join("zenity"),
        "#!/bin/sh\nprintf '%s' '$(touch /tmp/pwned); rm -rf x'\n",
    )
    .unwrap();
    fs::write(
        bin.join("ask-os"),
        format!(
            "#!/bin/sh\nfor a in \"$@\"; do printf '[%s]' \"$a\"; done > '{}'\n",
            record.display()
        ),
    )
    .unwrap();
    for f in ["zenity", "ask-os"] {
        let p = bin.join(f);
        fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let path = format!("{}:/usr/bin:/bin", bin.display());
    let status = Command::new("/bin/bash")
        .arg(root().join("packaging/overlay/aether-overlay"))
        .env("PATH", path)
        .status()
        .unwrap();
    assert!(status.success());
    let recorded = fs::read_to_string(&record).unwrap();
    assert_eq!(recorded, "[--][$(touch /tmp/pwned); rm -rf x]");
    assert!(!Path::new("/tmp/pwned").exists());
}

#[test]
fn overlay_script_uses_no_eval_or_shell_c() {
    let script = fs::read_to_string(root().join("packaging/overlay/aether-overlay")).unwrap();
    assert!(!script.contains("eval "));
    assert!(!script.contains("sh -c"));
    assert!(!script.contains("bash -c"));
}

#[test]
fn polkit_action_is_locked_down_and_pinned_to_the_helper() {
    let xml = fs::read_to_string(root().join("packaging/polkit/org.aetheros.ai.policy")).unwrap();
    assert!(xml.contains(r#"<action id="org.aetheros.ai.apply-setting">"#));
    assert!(xml.contains("<allow_any>no</allow_any>"));
    assert!(xml.contains("<allow_inactive>no</allow_inactive>"));
    // auth_admin, not auth_admin_keep: each privileged change needs a fresh admin password.
    assert!(xml.contains("<allow_active>auth_admin</allow_active>"));
    assert!(!xml.contains("auth_admin_keep"));
    assert!(xml.contains(r#"<annotate key="org.freedesktop.policykit.exec.path">/usr/libexec/aetheros/aether-ai-helper</annotate>"#));
    assert!(
        xml.contains(r#"<annotate key="org.freedesktop.policykit.exec.argv1">apply</annotate>"#)
    );
    assert!(!xml.contains("<allow_any>yes"));
    assert!(!xml.contains("<allow_active>yes"));
}

#[test]
fn polkit_policy_is_well_formed_xml() {
    let status = Command::new("xmllint")
        .args([
            "--noout",
            root()
                .join("packaging/polkit/org.aetheros.ai.policy")
                .to_str()
                .unwrap(),
        ])
        .status()
        .expect("xmllint is required to validate the polkit policy");
    assert!(status.success(), "polkit policy is not well-formed XML");
}

#[test]
fn user_daemon_is_hardened_and_restricted_to_loopback_by_systemd() {
    let unit = fs::read_to_string(root().join("packaging/systemd/aether-assistd.service")).unwrap();
    assert!(unit.contains("ExecStart=/usr/bin/aether-assistd"));
    assert!(unit.contains("IPAddressDeny=any"));
    assert!(unit.contains("IPAddressAllow=localhost"));
    assert!(unit.contains("NoNewPrivileges=yes"));
    assert!(unit.contains("ProtectSystem=strict"));
    assert!(unit.contains("PrivateTmp=yes"));
    assert!(unit.contains("MemoryDenyWriteExecute=yes"));
    assert!(unit.contains("WantedBy=default.target"));
    assert!(!unit.contains("User="), "a user unit must not switch users");
}

#[test]
fn hotkey_binds_super_space_to_the_overlay() {
    let dconf = fs::read_to_string(root().join("packaging/overlay/aetheros-hotkey.dconf")).unwrap();
    assert!(dconf.contains("binding='<Super>space'"));
    assert!(dconf.contains("command='aether-overlay'"));
    let desktop =
        fs::read_to_string(root().join("packaging/overlay/aether-overlay.desktop")).unwrap();
    assert!(desktop.contains("Exec=aether-overlay"));
    assert!(desktop.contains("Terminal=false"));
    assert!(desktop.contains("Type=Application"));
}

#[test]
fn double_dash_ends_option_parsing_so_text_after_it_is_only_a_question() {
    let (addr, captured, handle) = fake_daemon(vec![r#"{"status":"answer","answer":"ok"}"#]);
    let out = ask_os()
        .args([
            "--daemon",
            &addr.to_string(),
            "--",
            "--daemon",
            "203.0.113.5:8765",
        ])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    handle.join().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let body: serde_json::Value = serde_json::from_str(&captured.lock().unwrap()[0]).unwrap();
    assert_eq!(body["prompt"], "--daemon 203.0.113.5:8765");
}
