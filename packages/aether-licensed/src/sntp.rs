// SPDX-License-Identifier: Apache-2.0
//! Minimal SNTP client (RFC 4330) used as a clock cross-check.
//!
//! Each reply must echo our random transmit timestamp in its originate field,
//! which defeats replays. The socket is connected to one server, so replies
//! from other addresses are ignored by the kernel. Kiss-o'-Death packets
//! (stratum 0) are refused.
//!
//! This is plain NTP, not NTS. NTS would add authenticated time and is a
//! later hardening step.

use std::io::ErrorKind;
use std::net::{ToSocketAddrs, UdpSocket};
use std::time::Duration;

pub const NTP_UNIX_OFFSET: i64 = 2_208_988_800;
const PACKET_LEN: usize = 48;
/// Two servers agree when their times differ by no more than this many seconds.
const CLUSTER_SPREAD_SECS: i64 = 10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SntpError {
    Io(String),
    Timeout,
    Short,
    NotServer,
    KissOfDeath,
    OriginMismatch,
    BadTime,
}

impl std::fmt::Display for SntpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "sntp I/O error: {e}"),
            Self::Timeout => write!(f, "sntp request timed out"),
            Self::Short => write!(f, "sntp reply too short"),
            Self::NotServer => write!(f, "sntp reply is not from a server"),
            Self::KissOfDeath => write!(f, "sntp server sent kiss-o'-death"),
            Self::OriginMismatch => write!(f, "sntp reply does not match our request"),
            Self::BadTime => write!(f, "sntp reply carries an invalid time"),
        }
    }
}

impl std::error::Error for SntpError {}

/// Client request: LI=0, VN=4, Mode=3, with `transmit` in the transmit field.
pub fn build_request(transmit: u64) -> [u8; PACKET_LEN] {
    let mut packet = [0u8; PACKET_LEN];
    packet[0] = 0x23;
    packet[40..48].copy_from_slice(&transmit.to_be_bytes());
    packet
}

/// Validate a server reply against our nonce and return its Unix time.
pub fn parse_response(buf: &[u8], expected_origin: u64) -> Result<i64, SntpError> {
    if buf.len() < PACKET_LEN {
        return Err(SntpError::Short);
    }
    if buf[0] & 0x07 != 4 {
        return Err(SntpError::NotServer);
    }
    if buf[1] == 0 {
        return Err(SntpError::KissOfDeath);
    }
    let origin = u64::from_be_bytes(buf[24..32].try_into().map_err(|_| SntpError::Short)?);
    if origin != expected_origin {
        return Err(SntpError::OriginMismatch);
    }
    let transmit = u64::from_be_bytes(buf[40..48].try_into().map_err(|_| SntpError::Short)?);
    let seconds = i64::try_from(transmit >> 32).map_err(|_| SntpError::BadTime)?;
    let unix = seconds - NTP_UNIX_OFFSET;
    if unix <= 0 {
        return Err(SntpError::BadTime);
    }
    Ok(unix)
}

/// Query one server once.
pub fn query(server: &str, timeout: Duration) -> Result<i64, SntpError> {
    let addr = server
        .to_socket_addrs()
        .map_err(|e| SntpError::Io(e.to_string()))?
        .next()
        .ok_or_else(|| SntpError::Io("no address for server".into()))?;
    let bind = if addr.is_ipv4() {
        "0.0.0.0:0"
    } else {
        "[::]:0"
    };
    let socket = UdpSocket::bind(bind).map_err(|e| SntpError::Io(e.to_string()))?;
    socket
        .set_read_timeout(Some(timeout))
        .map_err(|e| SntpError::Io(e.to_string()))?;
    socket
        .set_write_timeout(Some(timeout))
        .map_err(|e| SntpError::Io(e.to_string()))?;
    socket
        .connect(addr)
        .map_err(|e| SntpError::Io(e.to_string()))?;

    let mut nonce_bytes = [0u8; 8];
    getrandom::fill(&mut nonce_bytes).map_err(|e| SntpError::Io(e.to_string()))?;
    let nonce = u64::from_be_bytes(nonce_bytes);
    socket
        .send(&build_request(nonce))
        .map_err(|e| SntpError::Io(e.to_string()))?;

    let mut buf = [0u8; 512];
    let n = socket.recv(&mut buf).map_err(|e| match e.kind() {
        ErrorKind::WouldBlock | ErrorKind::TimedOut => SntpError::Timeout,
        _ => SntpError::Io(e.to_string()),
    })?;
    parse_response(&buf[..n], nonce)
}

/// Consensus time from several servers.
///
/// Returns the median of the largest cluster of answers that agree within
/// `CLUSTER_SPREAD_SECS`. A single server cannot establish trusted time, and
/// servers that disagree with the majority are ignored. Returns `None` when
/// there is no agreeing pair, which callers treat as offline.
pub fn trusted_time(servers: &[&str], timeout: Duration) -> Option<i64> {
    let samples: Vec<i64> = servers
        .iter()
        .filter_map(|s| query(s, timeout).ok())
        .collect();
    if samples.len() < 2 {
        return None;
    }
    let mut best: Vec<i64> = Vec::new();
    for &candidate in &samples {
        let cluster: Vec<i64> = samples
            .iter()
            .copied()
            .filter(|&s| (s - candidate).abs() <= CLUSTER_SPREAD_SECS)
            .collect();
        if cluster.len() > best.len() {
            best = cluster;
        }
    }
    if best.len() < 2 {
        return None;
    }
    best.sort_unstable();
    Some(best[best.len() / 2])
}
