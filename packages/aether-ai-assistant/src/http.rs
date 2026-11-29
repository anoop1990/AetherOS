// SPDX-License-Identifier: Apache-2.0
//! Minimal, bounded HTTP/1.1 for loopback only.
//!
//! The server reads requests with hard limits on header and body size. It
//! rejects chunked request bodies. The client refuses any non-loopback address
//! before it opens a socket.

use std::io::{self, BufRead, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
use std::time::Duration;

pub const MAX_HEADER_BYTES: usize = 8 * 1024;
pub const MAX_BODY_BYTES: usize = 64 * 1024;
const MAX_RESPONSE_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Debug)]
pub enum HttpError {
    Io(String),
    Malformed(&'static str),
    HeadersTooLarge,
    BodyTooLarge,
    Unsupported(&'static str),
    NonLoopback(SocketAddr),
}

impl std::fmt::Display for HttpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "I/O error: {e}"),
            Self::Malformed(w) => write!(f, "malformed HTTP: {w}"),
            Self::HeadersTooLarge => write!(f, "headers exceed {MAX_HEADER_BYTES} bytes"),
            Self::BodyTooLarge => write!(f, "body exceeds {MAX_BODY_BYTES} bytes"),
            Self::Unsupported(w) => write!(f, "unsupported HTTP feature: {w}"),
            Self::NonLoopback(a) => write!(f, "refusing non-loopback destination {a}"),
        }
    }
}

impl std::error::Error for HttpError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    pub body: Vec<u8>,
}

fn io_err(e: &io::Error) -> HttpError {
    HttpError::Io(e.to_string())
}

/// Read one `\n`-terminated line, failing once `limit` bytes are exceeded.
fn read_line_limited<R: BufRead>(
    r: &mut R,
    out: &mut Vec<u8>,
    limit: usize,
) -> Result<(), HttpError> {
    loop {
        let buf = r.fill_buf().map_err(|e| io_err(&e))?;
        if buf.is_empty() {
            return Ok(());
        }
        let (done, used) = match buf.iter().position(|&b| b == b'\n') {
            Some(i) => (true, i + 1),
            None => (false, buf.len()),
        };
        if out.len() + used > limit {
            return Err(HttpError::HeadersTooLarge);
        }
        out.extend_from_slice(&buf[..used]);
        r.consume(used);
        if done {
            return Ok(());
        }
    }
}

fn header_line(buf: &[u8]) -> Result<String, HttpError> {
    let text = std::str::from_utf8(buf).map_err(|_| HttpError::Malformed("header is not UTF-8"))?;
    Ok(text.trim_end_matches(['\r', '\n']).to_string())
}

pub fn read_request<R: BufRead>(r: &mut R) -> Result<Request, HttpError> {
    let mut total = 0usize;
    let mut first = Vec::new();
    read_line_limited(r, &mut first, MAX_HEADER_BYTES)?;
    total += first.len();
    let request_line = header_line(&first)?;
    let mut parts = request_line.split(' ');
    let (Some(method), Some(path), Some(version), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(HttpError::Malformed("request line"));
    };
    if !version.starts_with("HTTP/1.") || method.is_empty() || !path.starts_with('/') {
        return Err(HttpError::Malformed("request line"));
    }

    let mut headers = Vec::new();
    loop {
        let mut line = Vec::new();
        read_line_limited(r, &mut line, MAX_HEADER_BYTES.saturating_sub(total).max(1))?;
        total += line.len();
        if total > MAX_HEADER_BYTES {
            return Err(HttpError::HeadersTooLarge);
        }
        let text = header_line(&line)?;
        if text.is_empty() {
            break;
        }
        let (name, value) = text
            .split_once(':')
            .ok_or(HttpError::Malformed("header without colon"))?;
        headers.push((name.trim().to_ascii_lowercase(), value.trim().to_string()));
    }

    if headers.iter().any(|(n, _)| n == "transfer-encoding") {
        return Err(HttpError::Unsupported("chunked request bodies"));
    }
    let length = match headers.iter().find(|(n, _)| n == "content-length") {
        Some((_, v)) => v
            .parse::<usize>()
            .map_err(|_| HttpError::Malformed("content-length"))?,
        None => 0,
    };
    if length > MAX_BODY_BYTES {
        return Err(HttpError::BodyTooLarge);
    }
    let mut body = vec![0u8; length];
    r.read_exact(&mut body).map_err(|e| io_err(&e))?;
    Ok(Request {
        method: method.to_string(),
        path: path.to_string(),
        headers,
        body,
    })
}

pub fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        413 => "Payload Too Large",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        _ => "Unknown",
    }
}

pub fn write_response<W: Write>(w: &mut W, status: u16, body: &[u8]) -> io::Result<()> {
    write!(
        w,
        "HTTP/1.1 {status} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        reason(status),
        body.len()
    )?;
    w.write_all(body)?;
    w.flush()
}

/// Decode a `Transfer-Encoding: chunked` body.
pub fn decode_chunked(mut data: &[u8]) -> Result<Vec<u8>, HttpError> {
    let mut out = Vec::new();
    loop {
        let eol = data
            .windows(2)
            .position(|w| w == b"\r\n")
            .ok_or(HttpError::Malformed("truncated chunk header"))?;
        let size_text =
            std::str::from_utf8(&data[..eol]).map_err(|_| HttpError::Malformed("chunk size"))?;
        let size = usize::from_str_radix(size_text.split(';').next().unwrap_or("").trim(), 16)
            .map_err(|_| HttpError::Malformed("chunk size"))?;
        data = &data[eol + 2..];
        if size == 0 {
            return Ok(out);
        }
        if data.len() < size + 2 {
            return Err(HttpError::Malformed("truncated chunk"));
        }
        out.extend_from_slice(&data[..size]);
        data = &data[size + 2..];
    }
}

/// True only for `http://<ip-literal>[:port]/...` with a loopback IP literal.
/// Hostnames are refused so DNS cannot redirect traffic off the machine.
pub fn is_loopback_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("http://") else {
        return false;
    };
    let authority = rest.split('/').next().unwrap_or("");
    if authority.contains('@') {
        return false;
    }
    let host = if let Some(inner) = authority.strip_prefix('[') {
        let Some((ip, after)) = inner.split_once(']') else {
            return false;
        };
        if !after.is_empty() && !after.starts_with(':') {
            return false;
        }
        ip.parse::<IpAddr>().ok()
    } else {
        let host = authority.split(':').next().unwrap_or("");
        host.parse::<Ipv4Addr>().ok().map(IpAddr::V4)
    };
    host.is_some_and(|ip| ip.is_loopback())
}

fn request(
    addr: SocketAddr,
    method: &str,
    path: &str,
    body: &[u8],
    timeout: Duration,
    bearer: Option<&str>,
) -> Result<Response, HttpError> {
    if !addr.ip().is_loopback() {
        return Err(HttpError::NonLoopback(addr));
    }
    let mut stream = TcpStream::connect_timeout(&addr, timeout).map_err(|e| io_err(&e))?;
    stream
        .set_read_timeout(Some(timeout))
        .map_err(|e| io_err(&e))?;
    stream
        .set_write_timeout(Some(timeout))
        .map_err(|e| io_err(&e))?;
    let auth = bearer.map_or_else(String::new, |t| format!("Authorization: Bearer {t}\r\n"));
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{auth}\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).map_err(|e| io_err(&e))?;
    stream.write_all(body).map_err(|e| io_err(&e))?;

    let mut raw = Vec::new();
    stream
        .take(MAX_RESPONSE_BYTES)
        .read_to_end(&mut raw)
        .map_err(|e| io_err(&e))?;
    parse_response(&raw)
}

fn parse_response(raw: &[u8]) -> Result<Response, HttpError> {
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or(HttpError::Malformed("no header end"))?;
    let head =
        std::str::from_utf8(&raw[..split]).map_err(|_| HttpError::Malformed("response head"))?;
    let status_line = head
        .lines()
        .next()
        .ok_or(HttpError::Malformed("status line"))?;
    let status: u16 = status_line
        .split(' ')
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or(HttpError::Malformed("status code"))?;
    let chunked = head.lines().skip(1).any(|l| {
        l.to_ascii_lowercase().starts_with("transfer-encoding:")
            && l.to_ascii_lowercase().contains("chunked")
    });
    let payload = &raw[split + 4..];
    let body = if chunked {
        decode_chunked(payload)?
    } else {
        payload.to_vec()
    };
    Ok(Response { status, body })
}

pub fn get(addr: SocketAddr, path: &str, timeout: Duration) -> Result<Response, HttpError> {
    request(addr, "GET", path, &[], timeout, None)
}

pub fn post_json(
    addr: SocketAddr,
    path: &str,
    body: &[u8],
    timeout: Duration,
) -> Result<Response, HttpError> {
    request(addr, "POST", path, body, timeout, None)
}

/// POST with a bearer token in the `Authorization` header.
pub fn post_json_bearer(
    addr: SocketAddr,
    path: &str,
    body: &[u8],
    timeout: Duration,
    token: &str,
) -> Result<Response, HttpError> {
    request(addr, "POST", path, body, timeout, Some(token))
}
