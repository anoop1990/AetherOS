// SPDX-License-Identifier: Apache-2.0
//! HTTP framing limits, chunked decoding, and daemon routing. Written before implementation (TDD).
use std::io::{BufReader, Cursor, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::thread;
use std::time::Duration;

use aether_ai::http::{
    HttpError, MAX_BODY_BYTES, MAX_HEADER_BYTES, decode_chunked, get, post_json, read_request,
};
use aether_ai::server::{Api, handle, serve};

fn parse(raw: &[u8]) -> Result<aether_ai::http::Request, HttpError> {
    read_request(&mut BufReader::new(Cursor::new(raw.to_vec())))
}

#[test]
fn parses_post_with_content_length_body() {
    let req = parse(b"POST /v1/ask HTTP/1.1\r\nHost: x\r\nContent-Length: 4\r\n\r\nabcd").unwrap();
    assert_eq!(req.method, "POST");
    assert_eq!(req.path, "/v1/ask");
    assert_eq!(req.body, b"abcd");
}

#[test]
fn rejects_oversized_headers() {
    let mut raw = b"GET / HTTP/1.1\r\n".to_vec();
    raw.extend(std::iter::repeat_n(b'a', MAX_HEADER_BYTES + 10));
    raw.extend_from_slice(b"\r\n\r\n");
    assert!(matches!(parse(&raw), Err(HttpError::HeadersTooLarge)));
}

#[test]
fn rejects_oversized_body_before_reading_it() {
    let raw = format!(
        "POST /v1/ask HTTP/1.1\r\nContent-Length: {}\r\n\r\n",
        MAX_BODY_BYTES + 1
    );
    assert!(matches!(
        parse(raw.as_bytes()),
        Err(HttpError::BodyTooLarge)
    ));
}

#[test]
fn rejects_chunked_request_bodies() {
    let raw = b"POST /v1/ask HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n";
    assert!(matches!(parse(raw), Err(HttpError::Unsupported(_))));
}

#[test]
fn rejects_malformed_request_line_and_bad_content_length() {
    assert!(parse(b"NONSENSE\r\n\r\n").is_err());
    assert!(parse(b"POST / HTTP/1.1\r\nContent-Length: twelve\r\n\r\n").is_err());
}

#[test]
fn decodes_chunked_responses() {
    let body = decode_chunked(b"4\r\nWiki\r\n5\r\npedia\r\n0\r\n\r\n").unwrap();
    assert_eq!(body, b"Wikipedia");
}

#[test]
fn rejects_truncated_chunked_response() {
    assert!(decode_chunked(b"4\r\nWi").is_err());
}

fn api() -> Api {
    Api::for_tests()
}

#[test]
fn routes_health_and_status() {
    let mut api = api();
    let req = parse(b"GET /v1/health HTTP/1.1\r\n\r\n").unwrap();
    let (code, body) = handle(&req, &mut api);
    assert_eq!(code, 200);
    assert!(String::from_utf8_lossy(&body).contains("\"ok\":true"));
}

#[test]
fn unknown_routes_are_404_and_wrong_methods_are_405() {
    let mut api = api();
    let (code, _) = handle(&parse(b"GET /nope HTTP/1.1\r\n\r\n").unwrap(), &mut api);
    assert_eq!(code, 404);
    let (code, _) = handle(&parse(b"GET /v1/ask HTTP/1.1\r\n\r\n").unwrap(), &mut api);
    assert_eq!(code, 405);
}

#[test]
fn ask_rejects_invalid_json_and_unknown_fields() {
    let mut api = api();
    let bad = b"POST /v1/ask HTTP/1.1\r\nContent-Length: 8\r\n\r\nnot json";
    assert_eq!(handle(&parse(bad).unwrap(), &mut api).0, 400);
    let extra = br#"{"prompt":"hi","cloud":"https://x"}"#;
    let raw = format!(
        "POST /v1/ask HTTP/1.1\r\nContent-Length: {}\r\n\r\n{}",
        extra.len(),
        String::from_utf8_lossy(extra)
    );
    assert_eq!(handle(&parse(raw.as_bytes()).unwrap(), &mut api).0, 400);
}

#[test]
fn ask_rejects_empty_or_oversized_prompts() {
    let mut api = api();
    let empty = br#"{"prompt":"   "}"#;
    let raw = format!(
        "POST /v1/ask HTTP/1.1\r\nContent-Length: {}\r\n\r\n{}",
        empty.len(),
        String::from_utf8_lossy(empty)
    );
    assert_eq!(handle(&parse(raw.as_bytes()).unwrap(), &mut api).0, 400);
    let big_prompt = "a".repeat(9000);
    let body = format!(r#"{{"prompt":"{big_prompt}"}}"#);
    let raw = format!(
        "POST /v1/ask HTTP/1.1\r\nContent-Length: {}\r\n\r\n{}",
        body.len(),
        body
    );
    assert_eq!(handle(&parse(raw.as_bytes()).unwrap(), &mut api).0, 400);
}

#[test]
fn confirm_with_unknown_id_is_not_found() {
    let mut api = api();
    let body = br#"{"id":"00000000000000000000000000000000","approve":true}"#;
    let raw = format!(
        "POST /v1/confirm HTTP/1.1\r\nContent-Length: {}\r\n\r\n{}",
        body.len(),
        String::from_utf8_lossy(body)
    );
    let (code, _) = handle(&parse(raw.as_bytes()).unwrap(), &mut api);
    assert_eq!(code, 404);
}

#[test]
fn live_loopback_server_round_trip_and_client_helpers() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let handle_thread = thread::spawn(move || serve(&listener, Api::for_tests(), Some(2)));

    let health = get(addr, "/v1/health", Duration::from_secs(5)).unwrap();
    assert_eq!(health.status, 200);

    let ask = post_json(
        addr,
        "/v1/ask",
        br#"{"prompt":"  "}"#,
        Duration::from_secs(5),
    )
    .unwrap();
    assert_eq!(ask.status, 400);

    handle_thread.join().unwrap().unwrap();
}

#[test]
fn server_closes_connections_that_send_nothing() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let t = thread::spawn(move || serve(&listener, Api::for_tests(), Some(1)));
    let mut idle = TcpStream::connect(addr).unwrap();
    idle.set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut buf = Vec::new();
    // The server must answer or close, never hang forever on a silent client.
    let _ = idle.read_to_end(&mut buf);
    let _ = idle.write_all(b"");
    t.join().unwrap().unwrap();
}

#[test]
fn action_endpoints_require_the_session_token_when_auth_is_enabled() {
    let mut api = Api::for_tests_with_token("0123456789abcdef0123456789abcdef");
    let body = br#"{"prompt":"hello"}"#;
    let without = format!(
        "POST /v1/ask HTTP/1.1\r\nContent-Length: {}\r\n\r\n{}",
        body.len(),
        String::from_utf8_lossy(body)
    );
    assert_eq!(handle(&parse(without.as_bytes()).unwrap(), &mut api).0, 401);
    let wrong = format!(
        "POST /v1/ask HTTP/1.1\r\nAuthorization: Bearer ffffffffffffffffffffffffffffffff\r\nContent-Length: {}\r\n\r\n{}",
        body.len(),
        String::from_utf8_lossy(body)
    );
    assert_eq!(handle(&parse(wrong.as_bytes()).unwrap(), &mut api).0, 401);
    let right = format!(
        "POST /v1/ask HTTP/1.1\r\nAuthorization: Bearer 0123456789abcdef0123456789abcdef\r\nContent-Length: {}\r\n\r\n{}",
        body.len(),
        String::from_utf8_lossy(body)
    );
    // Authorised requests reach the handler. The test model is absent, so the reply is 503.
    assert_eq!(handle(&parse(right.as_bytes()).unwrap(), &mut api).0, 503);
}

#[test]
fn health_stays_open_so_the_client_can_tell_the_daemon_is_up() {
    let mut api = Api::for_tests_with_token("0123456789abcdef0123456789abcdef");
    assert_eq!(
        handle(
            &parse(b"GET /v1/health HTTP/1.1\r\n\r\n").unwrap(),
            &mut api
        )
        .0,
        200
    );
}

#[test]
fn session_token_file_is_private_and_random() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("aether-assistd.token");
    let token = aether_ai::server::write_session_token(&path).unwrap();
    assert_eq!(token.len(), 64);
    assert!(token.bytes().all(|b| b.is_ascii_hexdigit()));
    assert_eq!(
        std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), token);
    let second = aether_ai::server::write_session_token(&path).unwrap();
    assert_ne!(token, second, "each daemon start needs a fresh token");
}
