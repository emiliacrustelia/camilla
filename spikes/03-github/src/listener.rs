//! One-shot loopback listener for the manifest and OAuth redirects
//! (DEC-2, DEC-3, 04 M2 "one-shot callback listeners", T6.2).
//!
//! Binds `127.0.0.1:0`, answers only requests whose `Host` is exactly this
//! listener (a DNS-rebinding guard), serves an optional start page at `/`,
//! and returns the query of the first request to `callback_path`. The
//! listener is dropped on return, so a second callback can't be delivered.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

use crate::log;

pub struct Loopback {
    listener: TcpListener,
    pub port: u16,
}

pub struct Callback {
    pub params: BTreeMap<String, String>,
}

impl Loopback {
    pub fn bind() -> Result<Loopback, String> {
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| format!("bind: {e}"))?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        Ok(Loopback { listener, port })
    }

    /// Serves `start_page` at `/` until a request reaches `callback_path`, or the timeout.
    pub fn wait(
        self,
        start_page: Option<&str>,
        callback_path: &str,
        timeout: Duration,
    ) -> Result<Callback, String> {
        let deadline = Instant::now() + timeout;
        let host = format!("127.0.0.1:{}", self.port);
        loop {
            if Instant::now() > deadline {
                return Err("timed out waiting for the callback".into());
            }
            let (stream, _) = match self.listener.accept() {
                Ok(s) => s,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(100));
                    continue;
                }
                Err(e) => return Err(format!("accept: {e}")),
            };
            match handle(stream, &host, start_page, callback_path) {
                Ok(Some(cb)) => return Ok(cb),
                Ok(None) => {}
                Err(e) => log::line(&format!("listener: ignored a request ({e})")),
            }
        }
    }
}

fn handle(
    stream: TcpStream,
    host: &str,
    start_page: Option<&str>,
    callback_path: &str,
) -> Result<Option<Callback>, String> {
    stream.set_nonblocking(false).map_err(|e| e.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .map_err(|e| e.to_string())?;
    let mut reader = BufReader::new(stream.try_clone().map_err(|e| e.to_string())?);
    let mut request_line = String::new();
    reader
        .read_line(&mut request_line)
        .map_err(|e| e.to_string())?;
    let mut host_header = None;
    loop {
        let mut h = String::new();
        if reader.read_line(&mut h).map_err(|e| e.to_string())? == 0 || h == "\r\n" || h == "\n" {
            break;
        }
        if let Some((k, v)) = h.split_once(':')
            && k.eq_ignore_ascii_case("host")
        {
            host_header = Some(v.trim().to_string());
        }
    }
    let mut parts = request_line.split_whitespace();
    let (method, target) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    log::line(&format!(
        "listener: {method} {}",
        crate::redact::url(&format!("http://{host}{target}"))
    ));
    if host_header.as_deref() != Some(host) {
        respond(stream, 421, "text/plain", "wrong host")?;
        return Err(format!("Host header {host_header:?} refused"));
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    if method == "GET"
        && path == "/"
        && let Some(page) = start_page
    {
        respond(stream, 200, "text/html; charset=utf-8", page)?;
        return Ok(None);
    }
    if method == "GET" && path == callback_path {
        respond(
            stream,
            200,
            "text/html; charset=utf-8",
            "<!doctype html><title>Done</title><p>Done. You can close this tab.</p>",
        )?;
        return Ok(Some(Callback {
            params: parse_query(query),
        }));
    }
    respond(stream, 404, "text/plain", "not found")?;
    Ok(None)
}

fn respond(mut stream: TcpStream, code: u16, ctype: &str, body: &str) -> Result<(), String> {
    let reason = match code {
        200 => "OK",
        404 => "Not Found",
        _ => "Misdirected Request",
    };
    let head = format!(
        "HTTP/1.1 {code} {reason}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream
        .write_all(head.as_bytes())
        .and_then(|_| stream.write_all(body.as_bytes()))
        .map_err(|e| e.to_string())
}

pub fn parse_query(q: &str) -> BTreeMap<String, String> {
    q.split('&')
        .filter(|kv| !kv.is_empty())
        .map(|kv| {
            let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
            (decode(k), decode(v))
        })
        .collect()
}

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => {
                let hex = std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz");
                match u8::from_str_radix(hex, 16) {
                    Ok(v) => {
                        out.push(v);
                        i += 2;
                    }
                    Err(_) => out.push(b'%'),
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Percent-encodes a query value.
pub fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// After `wait` returns, the port must refuse connections (one-shot).
pub fn port_is_closed(port: u16) -> bool {
    TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_millis(500)).is_err()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    fn get(port: u16, host: &str, target: &str) -> String {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(
            s,
            "GET {target} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        out
    }

    #[test]
    fn t62_one_shot_listener_returns_query_and_closes() {
        let lb = Loopback::bind().unwrap();
        let port = lb.port;
        let host = format!("127.0.0.1:{port}");
        let client = std::thread::spawn(move || {
            let wrong = get(port, "evil.example:80", "/callback?code=x&state=y");
            let page = get(port, &host, "/");
            let done = get(port, &host, "/callback?code=a%2Bb&state=s1");
            (wrong, page, done)
        });
        let cb = lb
            .wait(Some("<p>start</p>"), "/callback", Duration::from_secs(10))
            .unwrap();
        let (wrong, page, done) = client.join().unwrap();
        assert!(wrong.starts_with("HTTP/1.1 421"), "rebinding guard");
        assert!(page.contains("<p>start</p>"));
        assert!(done.starts_with("HTTP/1.1 200"));
        assert_eq!(cb.params["code"], "a+b");
        assert_eq!(cb.params["state"], "s1");
        assert!(
            port_is_closed(port),
            "listener must be gone after one callback"
        );
    }

    #[test]
    fn encode_decode_round_trip() {
        let s = "a b&c=d/é";
        assert_eq!(decode(&encode(s)), s);
    }
}
