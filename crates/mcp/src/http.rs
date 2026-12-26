//! A deliberately small HTTP/1.1 server side: read one request head, then (only if the caller accepts
//! the request) its body, and write a response with a `Content-Length`. Keep-alive is supported;
//! chunked request bodies are decoded; responses are never chunked (we always know the length).
//!
//! RFC 9112 (HTTP/1.1 message syntax): https://www.rfc-editor.org/rfc/rfc9112

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::TcpStream;

/// Largest request head (request line + headers) accepted.
pub(crate) const MAX_HEAD_BYTES: usize = 32 * 1024;
const MAX_HEADERS: usize = 64;

pub(crate) struct Head {
    pub method: String,
    /// Path without the query string.
    pub path: String,
    /// What comes after the `?`.
    pub query: String,
    /// `1` for HTTP/1.1, `0` for HTTP/1.0.
    pub minor: u8,
    pub headers: Vec<(String, String)>,
}

impl Head {
    /// First value of a header (names compare case-insensitively, RFC 9110 §5.1).
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }

    fn all(&self, name: &str) -> impl Iterator<Item = &str> {
        self.headers.iter().filter(move |(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }

    /// Whether the client wants the connection kept open after this exchange.
    pub fn keep_alive(&self) -> bool {
        let conn = self.all("connection").flat_map(|v| v.split(',')).map(|t| t.trim().to_ascii_lowercase());
        let tokens: Vec<String> = conn.collect();
        if self.minor == 0 {
            tokens.iter().any(|t| t == "keep-alive")
        } else {
            !tokens.iter().any(|t| t == "close")
        }
    }
}

#[derive(Debug)]
pub(crate) enum HeadError {
    /// The peer closed (or went idle past the read timeout) between requests: just drop the connection.
    Closed,
    /// Head larger than [`MAX_HEAD_BYTES`] or too many headers (431).
    TooLarge,
    /// Not HTTP (400).
    Malformed,
}

/// Reads one request head. Bytes after the blank line stay in `r` (they are the body or the next request).
pub(crate) fn read_head(r: &mut BufReader<TcpStream>) -> Result<Head, HeadError> {
    let mut buf: Vec<u8> = Vec::with_capacity(1024);
    loop {
        let avail = match r.fill_buf() {
            Ok(a) => a,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(HeadError::Closed),
        };
        if avail.is_empty() {
            return Err(if buf.iter().all(|b| *b == b'\r' || *b == b'\n') { HeadError::Closed } else { HeadError::Malformed });
        }
        let old = buf.len();
        buf.extend_from_slice(avail);
        let from = old.saturating_sub(3);
        if let Some(pos) = find(&buf[from..], b"\r\n\r\n") {
            let end = from + pos + 4;
            r.consume(end - old);
            buf.truncate(end);
            break;
        }
        let n = avail.len();
        r.consume(n);
        if buf.len() > MAX_HEAD_BYTES {
            return Err(HeadError::TooLarge);
        }
    }
    if buf.len() > MAX_HEAD_BYTES {
        return Err(HeadError::TooLarge);
    }
    let mut headers = [httparse::EMPTY_HEADER; MAX_HEADERS];
    let mut req = httparse::Request::new(&mut headers);
    match req.parse(&buf) {
        Ok(httparse::Status::Complete(_)) => {}
        Ok(httparse::Status::Partial) => return Err(HeadError::Malformed),
        Err(httparse::Error::TooManyHeaders) => return Err(HeadError::TooLarge),
        Err(_) => return Err(HeadError::Malformed),
    }
    let method = req.method.ok_or(HeadError::Malformed)?.to_string();
    let target = req.path.ok_or(HeadError::Malformed)?;
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let (path, query) = (path.to_string(), query.to_string());
    let minor = req.version.ok_or(HeadError::Malformed)?;
    let headers = req
        .headers
        .iter()
        .map(|h| (h.name.to_string(), String::from_utf8_lossy(h.value).trim().to_string()))
        .collect();
    Ok(Head { method, path, query, minor, headers })
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

#[derive(Debug)]
pub(crate) enum BodyError {
    /// Over the limit (413).
    TooLarge,
    /// Bad framing: unknown transfer coding, conflicting lengths, broken chunks (400).
    Malformed,
    /// Connection error or timeout while reading: drop the connection.
    Io,
}

/// What the head says about the body size before reading it: `Ok(Some(n))` for a `Content-Length`,
/// `Ok(None)` for chunked, errors for framing the server refuses.
pub(crate) fn declared_length(head: &Head, max: usize) -> Result<Option<usize>, BodyError> {
    let te: Vec<&str> = head.all("transfer-encoding").collect();
    let cl: Vec<&str> = head.all("content-length").collect();
    if !te.is_empty() {
        // Only plain `chunked`, and never together with Content-Length (RFC 9112 §6.1, request smuggling).
        if te.len() != 1 || !te[0].eq_ignore_ascii_case("chunked") || !cl.is_empty() {
            return Err(BodyError::Malformed);
        }
        return Ok(None);
    }
    let Some(first) = cl.first() else { return Ok(Some(0)) };
    if cl.iter().any(|v| v != first) {
        return Err(BodyError::Malformed);
    }
    let n: usize = first.parse().map_err(|_| BodyError::Malformed)?;
    if n > max {
        return Err(BodyError::TooLarge);
    }
    Ok(Some(n))
}

pub(crate) fn read_body(r: &mut BufReader<TcpStream>, len: Option<usize>, max: usize) -> Result<Vec<u8>, BodyError> {
    match len {
        Some(n) => {
            let mut body = vec![0u8; n];
            r.read_exact(&mut body).map_err(|_| BodyError::Io)?;
            Ok(body)
        }
        None => read_chunked(r, max),
    }
}

fn read_line(r: &mut BufReader<TcpStream>) -> Result<String, BodyError> {
    let mut line = Vec::new();
    let n = r.by_ref().take(1024).read_until(b'\n', &mut line).map_err(|_| BodyError::Io)?;
    if n == 0 || !line.ends_with(b"\n") {
        return Err(BodyError::Malformed);
    }
    Ok(String::from_utf8_lossy(&line).trim_end_matches(['\r', '\n']).to_string())
}

fn read_chunked(r: &mut BufReader<TcpStream>, max: usize) -> Result<Vec<u8>, BodyError> {
    let mut body = Vec::new();
    loop {
        let line = read_line(r)?;
        let size_hex = line.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_hex, 16).map_err(|_| BodyError::Malformed)?;
        if size == 0 {
            // Trailer section, then the final blank line.
            loop {
                if read_line(r)?.is_empty() {
                    return Ok(body);
                }
            }
        }
        if body.len().saturating_add(size) > max {
            return Err(BodyError::TooLarge);
        }
        let start = body.len();
        body.resize(start + size, 0);
        r.read_exact(&mut body[start..]).map_err(|_| BodyError::Io)?;
        if !read_line(r)?.is_empty() {
            return Err(BodyError::Malformed);
        }
    }
}

pub(crate) struct Response {
    pub status: u16,
    pub headers: Vec<(&'static str, String)>,
    pub body: Vec<u8>,
    pub close: bool,
}

impl Response {
    pub fn empty(status: u16) -> Self {
        Response { status, headers: Vec::new(), body: Vec::new(), close: false }
    }

    pub fn json(status: u16, value: &serde_json::Value) -> Self {
        let body = serde_json::to_vec(value).unwrap_or_default();
        Response { status, headers: vec![("Content-Type", "application/json".into())], body, close: false }
    }

    pub fn with(mut self, name: &'static str, value: impl Into<String>) -> Self {
        self.headers.push((name, value.into()));
        self
    }

    pub fn closing(mut self) -> Self {
        self.close = true;
        self
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        100 => "Continue",
        200 => "OK",
        202 => "Accepted",
        204 => "No Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        406 => "Not Acceptable",
        409 => "Conflict",
        413 => "Content Too Large",
        415 => "Unsupported Media Type",
        423 => "Locked",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        501 => "Not Implemented",
        503 => "Service Unavailable",
        _ => "",
    }
}

pub(crate) fn write_response(w: &mut TcpStream, resp: &Response) -> io::Result<()> {
    let mut out = format!("HTTP/1.1 {} {}\r\n", resp.status, reason(resp.status));
    for (n, v) in &resp.headers {
        // Header values come from this crate, but never let a CR/LF through.
        let v: String = v.chars().filter(|c| *c != '\r' && *c != '\n').collect();
        out.push_str(&format!("{n}: {v}\r\n"));
    }
    // 204 and 1xx carry no Content-Length (RFC 9110 §8.6).
    if resp.status != 204 {
        out.push_str(&format!("Content-Length: {}\r\n", resp.body.len()));
    }
    out.push_str("Cache-Control: no-store\r\n");
    out.push_str(if resp.close { "Connection: close\r\n" } else { "Connection: keep-alive\r\n" });
    out.push_str("\r\n");
    let mut bytes = out.into_bytes();
    bytes.extend_from_slice(&resp.body);
    w.write_all(&bytes)?;
    w.flush()
}

pub(crate) fn write_continue(w: &mut TcpStream) -> io::Result<()> {
    w.write_all(b"HTTP/1.1 100 Continue\r\n\r\n")?;
    w.flush()
}
