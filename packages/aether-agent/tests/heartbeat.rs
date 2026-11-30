// SPDX-License-Identifier: Apache-2.0
//! Heartbeat transport: endpoint policy, bearer use, seat-token persistence. Written before implementation (TDD).
mod common;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use aether_agent::heartbeat::{HeartbeatError, send, validate_endpoint};
use aether_agent::payload::HeartbeatPayload;

fn payload() -> HeartbeatPayload {
    HeartbeatPayload::new(
        "a".repeat(64),
        Some("lic-0001".into()),
        "1.0".into(),
        None,
        "stable".into(),
        1,
        0.1,
        1,
        1,
        "licensed".into(),
        None,
    )
    .unwrap()
}

type Captured = Arc<Mutex<Vec<(Option<String>, String)>>>;

/// Serve one reply per request. Returns the port and the captured (authorization, body) pairs.
fn mock(replies: Vec<(u16, &'static str)>) -> (u16, Captured) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen: Captured = Arc::default();
    let seen2 = Arc::clone(&seen);
    thread::spawn(move || {
        for (status, body) in replies {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let (mut len, mut auth) = (0usize, None);
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" {
                    break;
                }
                let lower = line.to_ascii_lowercase();
                if let Some(v) = lower.strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap();
                }
                if lower.starts_with("authorization:") {
                    auth = Some(line.trim().split_once(':').unwrap().1.trim().to_string());
                }
            }
            let mut req = vec![0u8; len];
            reader.read_exact(&mut req).unwrap();
            seen2
                .lock()
                .unwrap()
                .push((auth, String::from_utf8(req).unwrap()));
            let resp = format!(
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(resp.as_bytes()).unwrap();
        }
    });
    (port, seen)
}

#[test]
fn endpoint_policy_allows_https_and_loopback_http_only() {
    assert!(validate_endpoint("https://fleet.aetheros.example/api/v1/fleet/heartbeat").is_ok());
    assert!(validate_endpoint("http://127.0.0.1:8080/api/v1/fleet/heartbeat").is_ok());
    for bad in [
        "http://fleet.example.com/x",
        "https://user@fleet.example.com/x",
        "ftp://x",
        "https://fleet.example.com/x y",
        "https://fleet.example.com/../../x",
    ] {
        assert!(validate_endpoint(bad).is_err(), "{bad} accepted");
    }
}

#[test]
fn posts_exactly_the_payload_json() {
    let (port, seen) = mock(vec![(
        200,
        r#"{"license_status":"licensed","desired_apt_channel":"stable"}"#,
    )]);
    let url = format!("http://127.0.0.1:{port}/api/v1/fleet/heartbeat");
    let reply = send(&url, &payload(), None, Duration::from_secs(5), None).unwrap();
    assert_eq!(reply.desired_apt_channel.as_deref(), Some("stable"));
    let body = seen.lock().unwrap()[0].1.clone();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&body).unwrap(),
        serde_json::to_value(payload()).unwrap()
    );
}

#[test]
fn activation_stores_the_seat_token_privately_and_later_beats_send_it() {
    let dir = tempfile::tempdir().unwrap();
    let token_path = dir.path().join("seat.token");
    let (port, seen) = mock(vec![
        (
            200,
            r#"{"license_status":"licensed","desired_apt_channel":"stable","seat_token":"seat-secret-123"}"#,
        ),
        (
            200,
            r#"{"license_status":"licensed","desired_apt_channel":"stable"}"#,
        ),
    ]);
    let url = format!("http://127.0.0.1:{port}/api/v1/fleet/heartbeat");
    let first = send(
        &url,
        &payload(),
        Some(&common::license_token(
            "acme-oem",
            common::NOW + common::DAY,
        )),
        Duration::from_secs(5),
        Some(&token_path),
    )
    .unwrap();
    assert_eq!(first.seat_token.as_deref(), Some("seat-secret-123"));
    assert_eq!(
        std::fs::read_to_string(&token_path).unwrap(),
        "seat-secret-123"
    );
    assert_eq!(
        std::fs::metadata(&token_path).unwrap().permissions().mode() & 0o777,
        0o600
    );

    send(
        &url,
        &payload(),
        None,
        Duration::from_secs(5),
        Some(&token_path),
    )
    .unwrap();
    let auth = seen.lock().unwrap()[1].0.clone();
    assert_eq!(auth.as_deref(), Some("Bearer seat-secret-123"));
}

#[test]
fn seat_limit_conflict_is_reported_as_its_own_error() {
    let (port, _) = mock(vec![(
        409,
        r#"{"status":"error","message":"seat limit reached"}"#,
    )]);
    let url = format!("http://127.0.0.1:{port}/api/v1/fleet/heartbeat");
    let err = send(&url, &payload(), Some("lic"), Duration::from_secs(5), None).unwrap_err();
    assert!(matches!(err, HeartbeatError::SeatLimit), "{err:?}");
}

#[test]
fn unauthorised_and_server_errors_map_to_distinct_errors() {
    let (port, _) = mock(vec![(401, "{}"), (500, "{}")]);
    let url = format!("http://127.0.0.1:{port}/api/v1/fleet/heartbeat");
    assert!(matches!(
        send(&url, &payload(), None, Duration::from_secs(5), None),
        Err(HeartbeatError::Unauthorised)
    ));
    assert!(matches!(
        send(&url, &payload(), None, Duration::from_secs(5), None),
        Err(HeartbeatError::Server(500))
    ));
}
