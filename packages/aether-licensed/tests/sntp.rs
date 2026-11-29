// SPDX-License-Identifier: Apache-2.0
//! SNTP client tests against loopback mock servers. Written before implementation.
mod common;

use std::net::UdpSocket;
use std::thread;
use std::time::Duration;

use aether_licensed::sntp::{
    NTP_UNIX_OFFSET, SntpError, build_request, parse_response, query, trusted_time,
};
use common::NOW;

const TRANSMIT: u64 = 0x0123_4567_89AB_CDEF;

fn ntp_ts(unix: i64) -> [u8; 8] {
    ((u64::try_from(unix + NTP_UNIX_OFFSET).expect("positive")) << 32).to_be_bytes()
}

/// Build a server reply to `request` that claims time `unix_now`.
fn server_reply(request: &[u8], unix_now: i64, stratum: u8, mode: u8) -> [u8; 48] {
    let mut reply = [0u8; 48];
    reply[0] = (4 << 3) | mode;
    reply[1] = stratum;
    reply[24..32].copy_from_slice(&request[40..48]);
    reply[40..48].copy_from_slice(&ntp_ts(unix_now));
    reply
}

/// Spawn a loopback server that answers `count` requests with time `unix_now`.
/// Returns its address.
fn spawn_server(unix_now: i64, count: usize) -> String {
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    let addr = socket.local_addr().unwrap().to_string();
    thread::spawn(move || {
        let mut buf = [0u8; 128];
        for _ in 0..count {
            let Ok((n, peer)) = socket.recv_from(&mut buf) else {
                return;
            };
            if n < 48 {
                continue;
            }
            let reply = server_reply(&buf[..48], unix_now, 2, 4);
            let _ = socket.send_to(&reply, peer);
        }
    });
    addr
}

#[test]
fn request_is_client_mode_version_four_with_transmit_nonce() {
    let req = build_request(TRANSMIT);
    assert_eq!(req[0], 0x23, "LI=0 VN=4 mode=3");
    assert_eq!(&req[40..48], &TRANSMIT.to_be_bytes());
}

#[test]
fn accepts_reply_that_echoes_our_nonce() {
    let req = build_request(TRANSMIT);
    let reply = server_reply(&req, NOW, 2, 4);
    assert_eq!(parse_response(&reply, TRANSMIT), Ok(NOW));
}

#[test]
fn rejects_replayed_reply_with_different_nonce() {
    let req = build_request(TRANSMIT);
    let reply = server_reply(&req, NOW, 2, 4);
    assert!(matches!(
        parse_response(&reply, TRANSMIT + 1),
        Err(SntpError::OriginMismatch)
    ));
}

#[test]
fn rejects_kiss_of_death() {
    let req = build_request(TRANSMIT);
    let reply = server_reply(&req, NOW, 0, 4);
    assert!(matches!(
        parse_response(&reply, TRANSMIT),
        Err(SntpError::KissOfDeath)
    ));
}

#[test]
fn rejects_non_server_mode() {
    let req = build_request(TRANSMIT);
    let reply = server_reply(&req, NOW, 2, 3);
    assert!(matches!(
        parse_response(&reply, TRANSMIT),
        Err(SntpError::NotServer)
    ));
}

#[test]
fn rejects_short_packet() {
    assert!(matches!(
        parse_response(&[0u8; 40], TRANSMIT),
        Err(SntpError::Short)
    ));
}

#[test]
fn loopback_query_returns_server_time() {
    let addr = spawn_server(NOW, 1);
    assert_eq!(query(&addr, Duration::from_secs(2)), Ok(NOW));
}

#[test]
fn trusted_time_takes_the_agreeing_cluster_and_ignores_a_liar() {
    let good_a = spawn_server(NOW, 1);
    let good_b = spawn_server(NOW + 1, 1);
    let liar = spawn_server(NOW + 86_400, 1);
    let servers = [good_a.as_str(), good_b.as_str(), liar.as_str()];
    let t = trusted_time(&servers, Duration::from_secs(2)).expect("two agreeing servers");
    assert!((t - NOW).abs() <= 1, "got {t}");
}

#[test]
fn trusted_time_needs_at_least_two_answers() {
    let only = spawn_server(NOW, 1);
    let dead = {
        let s = UdpSocket::bind("127.0.0.1:0").unwrap();
        s.local_addr().unwrap().to_string()
    };
    assert_eq!(
        trusted_time(&[only.as_str(), dead.as_str()], Duration::from_millis(300)),
        None
    );
}

#[test]
fn trusted_time_is_none_when_all_servers_disagree() {
    let a = spawn_server(NOW, 1);
    let b = spawn_server(NOW + 100_000, 1);
    let c = spawn_server(NOW - 100_000, 1);
    assert_eq!(
        trusted_time(
            &[a.as_str(), b.as_str(), c.as_str()],
            Duration::from_secs(2)
        ),
        None
    );
}

#[test]
fn offline_query_times_out_without_panicking() {
    let silent = UdpSocket::bind("127.0.0.1:0").unwrap();
    let addr = silent.local_addr().unwrap().to_string();
    let result = query(&addr, Duration::from_millis(300));
    assert!(result.is_err());
}
