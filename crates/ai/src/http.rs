//! A minimal HTTP/1.1 client for the local model server.
//!
//! Deliberately tiny: it connects only to socket addresses it is given
//! (which [`crate::ollama::Endpoint`] restricts to loopback IPs, without any
//! DNS lookup), sends one request with `Connection: close` and reads one
//! response (`Content-Length`, chunked, or until the connection closes).
//! No proxies, redirects, TLS or cookies, so nothing can route a request off
//! this computer.

use std::fmt::Write as _;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

use dtm_core::error::CoreError;

/// Largest response accepted (embeddings of a batch are a few MB at most).
pub const MAX_RESPONSE_BYTES: usize = 64 * 1024 * 1024;
const MAX_HEADER_LINE: usize = 8 * 1024;
const MAX_HEADERS: usize = 100;

/// A response: status code and body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    pub body: Vec<u8>,
}

/// Why a request failed, kept apart so callers can tell "not running" from
/// other problems.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HttpError {
    /// Nothing is listening (connection refused or timed out).
    Unreachable(String),
    /// Connected, but the exchange failed or the response was malformed.
    Protocol(String),
    /// The server took longer than allowed.
    Timeout,
}

impl From<HttpError> for CoreError {
    fn from(e: HttpError) -> Self {
        match e {
            HttpError::Unreachable(m) => {
                CoreError::AiUnavailable(format!("the local AI server is not reachable ({m})"))
            }
            HttpError::Timeout => {
                CoreError::AiUnavailable("the local AI server did not answer in time".into())
            }
            HttpError::Protocol(m) => {
                CoreError::AiUnavailable(format!("local AI server error: {m}"))
            }
        }
    }
}

fn io_err(e: &std::io::Error) -> HttpError {
    match e.kind() {
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock => HttpError::Timeout,
        _ => HttpError::Protocol(e.to_string()),
    }
}

/// Send one request. `host_header` is the authority as written in the
/// endpoint (e.g. `127.0.0.1:11434`).
pub fn request(
    addrs: &[SocketAddr],
    host_header: &str,
    method: &str,
    path: &str,
    body: Option<&[u8]>,
    connect_timeout: Duration,
    timeout: Duration,
) -> Result<Response, HttpError> {
    let mut last = HttpError::Unreachable("no address".into());
    let mut stream = None;
    for addr in addrs {
        if !addr.ip().is_loopback() {
            // Defence in depth: never connect anywhere else.
            continue;
        }
        match TcpStream::connect_timeout(addr, connect_timeout) {
            Ok(s) => {
                stream = Some(s);
                break;
            }
            Err(e) => last = HttpError::Unreachable(e.kind().to_string()),
        }
    }
    let mut stream = stream.ok_or(last)?;
    stream
        .set_read_timeout(Some(timeout))
        .and_then(|()| stream.set_write_timeout(Some(timeout)))
        .and_then(|()| stream.set_nodelay(true))
        .map_err(|e| io_err(&e))?;

    let mut head = format!(
        "{method} {path} HTTP/1.1\r\nHost: {host_header}\r\nUser-Agent: digital-time-machine\r\n\
         Accept: application/json\r\nConnection: close\r\n"
    );
    if let Some(b) = body {
        let _ = write!(
            head,
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            b.len()
        );
    }
    head.push_str("\r\n");
    stream
        .write_all(head.as_bytes())
        .and_then(|()| body.map_or(Ok(()), |b| stream.write_all(b)))
        .and_then(|()| stream.flush())
        .map_err(|e| io_err(&e))?;

    read_response(BufReader::new(stream))
}

fn read_line(r: &mut impl BufRead) -> Result<String, HttpError> {
    let mut line = Vec::new();
    let n = r
        .by_ref()
        .take(MAX_HEADER_LINE as u64 + 1)
        .read_until(b'\n', &mut line)
        .map_err(|e| io_err(&e))?;
    if n == 0 {
        return Err(HttpError::Protocol("connection closed early".into()));
    }
    if line.len() > MAX_HEADER_LINE {
        return Err(HttpError::Protocol("header line too long".into()));
    }
    while matches!(line.last(), Some(b'\n' | b'\r')) {
        line.pop();
    }
    String::from_utf8(line).map_err(|_| HttpError::Protocol("header is not UTF-8".into()))
}

pub(crate) fn read_response(mut r: impl BufRead) -> Result<Response, HttpError> {
    let status_line = read_line(&mut r)?;
    let mut parts = status_line.splitn(3, ' ');
    let version = parts.next().unwrap_or_default();
    if !version.starts_with("HTTP/1.") {
        return Err(HttpError::Protocol("not an HTTP/1.x response".into()));
    }
    let status: u16 = parts
        .next()
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| HttpError::Protocol("bad status line".into()))?;

    let mut length: Option<usize> = None;
    let mut chunked = false;
    for _ in 0..=MAX_HEADERS {
        let line = read_line(&mut r)?;
        if line.is_empty() {
            let body = if chunked {
                read_chunked(&mut r)?
            } else if let Some(n) = length {
                if n > MAX_RESPONSE_BYTES {
                    return Err(HttpError::Protocol("response too large".into()));
                }
                let mut body = vec![0; n];
                r.read_exact(&mut body).map_err(|e| io_err(&e))?;
                body
            } else {
                read_limited(&mut r)?
            };
            return Ok(Response { status, body });
        }
        let Some((name, value)) = line.split_once(':') else {
            return Err(HttpError::Protocol("bad header".into()));
        };
        let value = value.trim();
        if name.eq_ignore_ascii_case("content-length") {
            length = Some(
                value
                    .parse()
                    .map_err(|_| HttpError::Protocol("bad Content-Length".into()))?,
            );
        } else if name.eq_ignore_ascii_case("transfer-encoding") {
            chunked = value.to_ascii_lowercase().contains("chunked");
        }
    }
    Err(HttpError::Protocol("too many headers".into()))
}

fn read_limited(r: &mut impl BufRead) -> Result<Vec<u8>, HttpError> {
    let mut body = Vec::new();
    r.take(MAX_RESPONSE_BYTES as u64 + 1)
        .read_to_end(&mut body)
        .map_err(|e| io_err(&e))?;
    if body.len() > MAX_RESPONSE_BYTES {
        return Err(HttpError::Protocol("response too large".into()));
    }
    Ok(body)
}

fn read_chunked(r: &mut impl BufRead) -> Result<Vec<u8>, HttpError> {
    let mut body = Vec::new();
    loop {
        let line = read_line(r)?;
        let size_text = line.split(';').next().unwrap_or_default().trim();
        let size = usize::from_str_radix(size_text, 16)
            .map_err(|_| HttpError::Protocol("bad chunk size".into()))?;
        if size == 0 {
            // Trailer headers until an empty line (or EOF).
            loop {
                match read_line(r) {
                    Ok(l) if !l.is_empty() => {}
                    _ => return Ok(body),
                }
            }
        }
        if body.len() + size > MAX_RESPONSE_BYTES {
            return Err(HttpError::Protocol("response too large".into()));
        }
        let start = body.len();
        body.resize(start + size, 0);
        r.read_exact(&mut body[start..]).map_err(|e| io_err(&e))?;
        let crlf = read_line(r)?;
        if !crlf.is_empty() {
            return Err(HttpError::Protocol("bad chunk terminator".into()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn parse(raw: &str) -> Result<Response, HttpError> {
        read_response(std::io::Cursor::new(raw.as_bytes().to_vec()))
    }

    #[test]
    fn reads_content_length_chunked_and_eof_bodies() {
        let r = parse("HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhelloEXTRA").expect("ok");
        assert_eq!((r.status, r.body.as_slice()), (200, &b"hello"[..]));
        let r = parse(
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\nwiki\r\n5;x=y\r\npedia\r\n0\r\n\r\n",
        )
        .expect("ok");
        assert_eq!(r.body, b"wikipedia");
        let r = parse("HTTP/1.0 404 Not Found\r\nX: y\r\n\r\nmissing").expect("ok");
        assert_eq!((r.status, r.body.as_slice()), (404, &b"missing"[..]));
    }

    #[test]
    fn rejects_malformed_responses() {
        assert!(parse("garbage\r\n\r\n").is_err());
        assert!(parse("HTTP/1.1 abc OK\r\n\r\n").is_err());
        assert!(parse("HTTP/1.1 200 OK\r\nContent-Length: x\r\n\r\n").is_err());
        assert!(parse("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\n").is_err());
        assert!(parse("HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nshort").is_err());
        assert!(parse("HTTP/1.1 200 OK\r\nno-colon\r\n\r\n").is_err());
    }

    #[test]
    fn talks_to_a_local_server() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().expect("accept");
            let mut reader = BufReader::new(s.try_clone().expect("clone"));
            let mut request = String::new();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).expect("line");
                if line == "\r\n" {
                    break;
                }
                request.push_str(&line);
            }
            let mut body = [0u8; 7];
            reader.read_exact(&mut body).expect("body");
            s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok")
                .expect("write");
            (request, body)
        });
        let r = request(
            &[addr],
            "127.0.0.1",
            "POST",
            "/api/x",
            Some(b"{\"a\":1}"),
            Duration::from_secs(2),
            Duration::from_secs(5),
        )
        .expect("response");
        assert_eq!(r.body, b"ok");
        let (head, body) = server.join().expect("server");
        assert!(head.starts_with("POST /api/x HTTP/1.1\r\n"));
        assert!(head.contains("Content-Length: 7"));
        assert_eq!(&body, b"{\"a\":1}");
    }

    #[test]
    fn refused_connection_is_unreachable_and_non_loopback_is_never_contacted() {
        // Bind then drop to get a port nothing listens on.
        let port = TcpListener::bind("127.0.0.1:0")
            .and_then(|l| l.local_addr())
            .expect("port")
            .port();
        let e = request(
            &[SocketAddr::from(([127, 0, 0, 1], port))],
            "x",
            "GET",
            "/",
            None,
            Duration::from_millis(500),
            Duration::from_secs(1),
        );
        assert!(matches!(e, Err(HttpError::Unreachable(_))), "{e:?}");
        // A non-loopback address is skipped without connecting.
        let e = request(
            &[SocketAddr::from(([192, 0, 2, 1], 80))],
            "x",
            "GET",
            "/",
            None,
            Duration::from_millis(200),
            Duration::from_secs(1),
        );
        assert_eq!(e, Err(HttpError::Unreachable("no address".into())));
    }
}
