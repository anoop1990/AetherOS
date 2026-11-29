// SPDX-License-Identifier: Apache-2.0
//! Loopback model client against a mock OpenAI-compatible server.
//! Written after the implementation, to cover parsing and error paths the
//! assistant tests do not reach.
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::thread;

use aether_ai::assistant::{BackendError, ChatBackend, ChatMessage};
use aether_ai::backend::LlamaChat;

/// Serve one HTTP reply with the given status and body; returns the port.
fn mock(status: u16, body: &'static str) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut len = 0usize;
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            if line == "\r\n" {
                break;
            }
            if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                len = v.trim().parse().unwrap();
            }
        }
        let mut req = vec![0u8; len];
        reader.read_exact(&mut req).unwrap();
        let resp = format!(
            "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(resp.as_bytes()).unwrap();
    });
    port
}

fn msgs() -> Vec<ChatMessage> {
    vec![ChatMessage {
        role: "user".into(),
        content: "hello".into(),
    }]
}

#[test]
fn returns_the_assistant_message_content() {
    let port = mock(
        200,
        r#"{"choices":[{"message":{"role":"assistant","content":"Your disk is 80% full."}}]}"#,
    );
    let mut chat = LlamaChat::new(&format!("http://127.0.0.1:{port}")).unwrap();
    assert_eq!(chat.complete(&msgs()).unwrap(), "Your disk is 80% full.");
}

#[test]
fn still_loading_maps_to_a_retryable_message() {
    let port = mock(503, r#"{"error":"loading"}"#);
    let mut chat = LlamaChat::new(&format!("http://127.0.0.1:{port}")).unwrap();
    let err: BackendError = chat.complete(&msgs()).unwrap_err();
    assert!(err.0.contains("still loading"), "{err}");
}

#[test]
fn server_errors_and_bad_json_are_reported_not_panicked_on() {
    let port = mock(500, "oops");
    let mut chat = LlamaChat::new(&format!("http://127.0.0.1:{port}")).unwrap();
    assert!(chat.complete(&msgs()).unwrap_err().0.contains("HTTP 500"));
    let port = mock(200, "not json");
    let mut chat = LlamaChat::new(&format!("http://127.0.0.1:{port}")).unwrap();
    assert!(
        chat.complete(&msgs())
            .unwrap_err()
            .0
            .contains("invalid JSON")
    );
}

#[test]
fn endpoint_must_be_a_loopback_ip_literal() {
    assert!(LlamaChat::new("http://example.com:8181").is_err());
    assert!(LlamaChat::new("http://localhost:8181").is_err());
    assert!(LlamaChat::new("http://10.0.0.5:8181").is_err());
    assert!(LlamaChat::new("http://127.0.0.1:8181").is_ok());
}
