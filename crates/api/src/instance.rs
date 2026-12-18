//! One editor instance per data folder (phase 14 task 2, plan decision C;
//! 04 M1, T13.1, T13.2; 01 §1.1; 02 J8).
//!
//! The first process to take `<run>/instance.lock` is the primary: it
//! listens on a local endpoint that only the current OS user can use (unix:
//! `<run>/api.sock`, 0600 in a 0700 folder, with a peer-uid check; Windows: a
//! named pipe with an owner-only DACL that refuses remote clients). A later
//! process gets [`Claim::Running`] and asks the primary with [`request`],
//! for example for a fresh boot file. The OS releases the lock when the
//! primary exits, however it exits (J8).
//!
//! The protocol is one JSON line each way, then the connection closes.

use std::fs::{File, OpenOptions};
use std::future::{Future, poll_fn};
use std::io;
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::time::Duration;

use futures::FutureExt;
use futures::stream::{FuturesUnordered, StreamExt};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

use crate::platform::{self, Incoming};

/// The lock file's name in the run folder.
const LOCK: &str = "instance.lock";
/// The longest request line, newline excluded (04 M1).
const MAX_REQUEST: usize = 4 * 1024;
/// The longest answer line a client reads, newline excluded.
const MAX_RESPONSE: usize = 64 * 1024;
/// The primary's limit for reading a request and for writing its answer,
/// and the client's limit for its whole exchange.
const IO_TIMEOUT: Duration = Duration::from_secs(5);
/// Clients handled at once. More wait in the OS backlog.
const MAX_CLIENTS: usize = 64;
/// The pause after a failed accept (out of file descriptors, say).
const ACCEPT_BACKOFF: Duration = Duration::from_millis(100);
/// The answer to a line that isn't a [`Request`]. It never echoes the line.
const BAD_REQUEST: &str = "not a request: send one JSON line such as {\"op\":\"status\"}";

/// A request to the running instance: one JSON line, `{"op":"boot"}` or
/// `{"op":"status"}` (04 M1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "kebab-case")]
pub enum Request {
    /// Ask for a fresh one-time boot token, in a 0600 boot file (01 §6.4).
    Boot,
    /// Report the HTTP port and the process id.
    Status,
}

/// The running instance's answer: one JSON line tagged by `kind`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Response {
    /// The path of a fresh 0600 boot file the client opens (or prints).
    Boot { file: PathBuf },
    /// The running instance's HTTP port and process id.
    Status { port: u16, pid: u32 },
    /// The request wasn't served; `message` says why, without echoing it.
    Error { message: String },
}

/// The outcome of [`claim`].
#[derive(Debug)]
pub enum Claim {
    /// This process holds the instance lock and the local endpoint.
    Primary(Primary),
    /// Another process holds the lock: ask it with [`request`].
    Running,
}

/// The primary instance: the held lock and the bound endpoint. Dropping it
/// closes the endpoint (removing the unix socket file) and then releases the
/// lock.
#[derive(Debug)]
pub struct Primary {
    // Fields drop in declaration order: the endpoint goes while the lock is
    // still held, so its cleanup can't touch a successor's socket.
    listener: platform::Listener,
    run: PathBuf,
    _lock: File,
}

/// Claims the single instance for the run folder `run` (`<data>/run`, phase
/// 14 decision C; 04 M1, T13.1).
///
/// Makes `run` private with [`platform::make_private_dir`] (unix: 0700, and
/// one owned by another OS user is refused; Windows: an owner-only DACL; a
/// symbolic link is refused on both), then takes `<run>/instance.lock` with
/// [`File::try_lock`]. If another process holds it, returns
/// [`Claim::Running`]. Otherwise it removes a stale socket file and binds
/// the endpoint: unix `<run>/api.sock` with mode 0600; Windows the named
/// pipe `\\.\pipe\camilla-<first 16 hex digits of the SHA-256 of the
/// canonical run path>`, with a DACL for the current user only,
/// `PIPE_REJECT_REMOTE_CLIENTS` and `FILE_FLAG_FIRST_PIPE_INSTANCE`.
///
/// Call it inside a tokio runtime, which the endpoint registers with. Fails
/// with `InvalidInput` when `<run>/api.sock` is too long for a unix socket
/// address (`sun_path`: 104 bytes on macOS, 108 on Linux); the path is never
/// truncated.
///
/// The lock file is opened close-on-exec (std's default), so a child process
/// never keeps the lock after the primary exits.
pub fn claim(run: &Path) -> io::Result<Claim> {
    if tokio::runtime::Handle::try_current().is_err() {
        return Err(io::Error::other(
            "instance::claim needs a tokio runtime for its listener",
        ));
    }
    platform::prepare(run)?;
    let lock = open_lock(&run.join(LOCK))?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) => return Ok(Claim::Running),
        Err(std::fs::TryLockError::Error(e)) => return Err(e),
    }
    let listener = platform::bind(run)?;
    Ok(Claim::Primary(Primary {
        listener,
        run: run.to_path_buf(),
        _lock: lock,
    }))
}

fn open_lock(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

impl Primary {
    /// Accepts clients until dropped (04 M1, T13.2). For each one:
    ///
    /// - a peer that isn't the current OS user is closed without an answer
    ///   and logged at warn (unix; on Windows the DACL keeps it out);
    /// - it reads one line of at most 4 KiB within 5 s; a longer line, a
    ///   timeout or an empty connection is closed without an answer;
    /// - a line that isn't a [`Request`] gets [`Response::Error`]; a request
    ///   goes to `handler`;
    /// - it writes the [`Response`] as one JSON line (within 5 s) and closes.
    ///
    /// Clients are handled concurrently (up to 64 at once), so a slow one
    /// never blocks the others. Dropping the future drops the clients in
    /// flight. A panic in `handler` closes that client and is logged; serving
    /// goes on.
    pub async fn serve<H, F>(mut self, handler: H)
    where
        H: Fn(Request) -> F + Send + Sync + 'static,
        F: Future<Output = Response> + Send,
    {
        let handler = &handler;
        let mut clients = FuturesUnordered::new();
        loop {
            tokio::select! {
                incoming = self.listener.accept(), if clients.len() < MAX_CLIENTS => match incoming {
                    Ok(Incoming { stream, stranger: None }) => {
                        clients.push(AssertUnwindSafe(answer(stream, handler)).catch_unwind());
                    }
                    // Dropping the stream closes it without an answer.
                    Ok(Incoming { stranger: Some(uid), .. }) => tracing::warn!(
                        peer_uid = uid,
                        run = %self.run.display(),
                        "refused a local client from another OS user",
                    ),
                    Err(error) => {
                        tracing::warn!(%error, "accepting a local client failed");
                        tokio::time::sleep(ACCEPT_BACKOFF).await;
                    }
                },
                Some(done) = clients.next(), if !clients.is_empty() => {
                    if done.is_err() {
                        tracing::error!("a local request handler panicked; its client was closed");
                    }
                }
            }
        }
    }
}

/// Asks the running instance once (5 s timeout overall). An error means no
/// answer: nothing listens, the endpoint is served by another OS user (unix:
/// the socket peer's uid; Windows: the user of the pipe server's process and
/// the pipe's owner; 04 M1), the connection closed early, or the answer isn't
/// a [`Response`].
pub async fn request(run: &Path, req: &Request) -> io::Result<Response> {
    let mut line = serde_json::to_vec(req).map_err(io::Error::other)?;
    line.push(b'\n');
    let exchange = async {
        let mut stream = platform::connect(run).await?;
        write_all(&mut stream, &line).await?;
        match read_line(&mut stream, MAX_RESPONSE).await? {
            Line::Complete(answer) => serde_json::from_slice(&answer).map_err(|e| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("the running instance's answer is not a response: {e}"),
                )
            }),
            Line::Empty => Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "the running instance closed the connection without an answer",
            )),
            Line::TooLong => Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "the running instance's answer is over 64 KiB",
            )),
        }
    };
    tokio::time::timeout(IO_TIMEOUT, exchange)
        .await
        .unwrap_or_else(|_| {
            Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "the running instance did not answer within 5 s",
            ))
        })
}

/// One client's exchange on the primary's side. Never panics on what the
/// client sends; failures close the connection and log at debug.
async fn answer<S, H, F>(mut stream: S, handler: &H)
where
    S: AsyncRead + AsyncWrite + Unpin,
    H: Fn(Request) -> F,
    F: Future<Output = Response>,
{
    let line = match tokio::time::timeout(IO_TIMEOUT, read_line(&mut stream, MAX_REQUEST)).await {
        Ok(Ok(Line::Complete(line))) => line,
        Ok(Ok(Line::Empty)) => return,
        Ok(Ok(Line::TooLong)) => {
            tracing::debug!("closed a local request over 4 KiB without an answer");
            return;
        }
        Ok(Err(error)) => {
            tracing::debug!(%error, "reading a local request failed");
            return;
        }
        Err(_) => {
            tracing::debug!("closed a local client that sent no request within 5 s");
            return;
        }
    };
    let response = match serde_json::from_slice::<Request>(&line) {
        Ok(request) => handler(request).await,
        Err(_) => Response::Error {
            message: BAD_REQUEST.to_owned(),
        },
    };
    let written = tokio::time::timeout(IO_TIMEOUT, async {
        write_all(&mut stream, &encode(&response)).await?;
        poll_fn(|cx| Pin::new(&mut stream).poll_shutdown(cx)).await
    })
    .await;
    match written {
        Ok(Ok(())) => {}
        Ok(Err(error)) => tracing::debug!(%error, "writing a local answer failed"),
        Err(_) => tracing::debug!("a local client did not take its answer within 5 s"),
    }
}

/// `response` as one JSON line.
fn encode(response: &Response) -> Vec<u8> {
    // Only a boot file path that isn't UTF-8 fails to encode.
    let mut line = serde_json::to_vec(response).unwrap_or_else(|_| {
        br#"{"kind":"error","message":"the answer could not be encoded"}"#.to_vec()
    });
    line.push(b'\n');
    line
}

/// What [`read_line`] found.
#[derive(Debug, PartialEq, Eq)]
enum Line {
    /// A line, without its newline. End of stream also ends a line.
    Complete(Vec<u8>),
    /// The stream ended before any byte.
    Empty,
    /// More than the limit before a newline. Nothing past the limit is read.
    TooLong,
}

/// Reads one line of at most `max` bytes (newline excluded), never reading
/// more than `max + 1` bytes, so an oversized line costs no more memory.
/// Bytes after the newline are ignored.
async fn read_line<S: AsyncRead + Unpin>(stream: &mut S, max: usize) -> io::Result<Line> {
    let mut line = Vec::new();
    let mut chunk = [0u8; 1024];
    loop {
        // `line.len() <= max` here, so `room >= 1`.
        let room = (max + 1 - line.len()).min(chunk.len());
        let n = read_some(stream, &mut chunk[..room]).await?;
        if n == 0 {
            return Ok(if line.is_empty() {
                Line::Empty
            } else {
                Line::Complete(line)
            });
        }
        let got = &chunk[..n];
        if let Some(end) = got.iter().position(|&b| b == b'\n') {
            line.extend_from_slice(&got[..end]);
            return Ok(if line.len() > max {
                Line::TooLong
            } else {
                Line::Complete(line)
            });
        }
        line.extend_from_slice(got);
        if line.len() > max {
            return Ok(Line::TooLong);
        }
    }
}

/// One read (tokio's `io-util` extension traits aren't enabled).
async fn read_some<S: AsyncRead + Unpin>(stream: &mut S, buf: &mut [u8]) -> io::Result<usize> {
    poll_fn(|cx| {
        let mut read = ReadBuf::new(&mut buf[..]);
        Pin::new(&mut *stream)
            .poll_read(cx, &mut read)
            .map_ok(|()| read.filled().len())
    })
    .await
}

async fn write_all<S: AsyncWrite + Unpin>(stream: &mut S, mut bytes: &[u8]) -> io::Result<()> {
    while !bytes.is_empty() {
        let n = poll_fn(|cx| Pin::new(&mut *stream).poll_write(cx, bytes)).await?;
        if n == 0 {
            return Err(io::ErrorKind::WriteZero.into());
        }
        bytes = &bytes[n..];
    }
    poll_fn(|cx| Pin::new(&mut *stream).poll_flush(cx)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn m1_wire_format_is_one_tagged_json_object() {
        assert_eq!(
            serde_json::to_string(&Request::Boot).unwrap(),
            r#"{"op":"boot"}"#
        );
        assert_eq!(
            serde_json::to_string(&Request::Status).unwrap(),
            r#"{"op":"status"}"#
        );
        let status = Response::Status { port: 8080, pid: 7 };
        assert_eq!(
            serde_json::to_string(&status).unwrap(),
            r#"{"kind":"status","port":8080,"pid":7}"#
        );
        let boot = Response::Boot {
            file: PathBuf::from("boot.html"),
        };
        assert_eq!(
            serde_json::to_string(&boot).unwrap(),
            r#"{"kind":"boot","file":"boot.html"}"#
        );
        assert!(serde_json::from_str::<Request>(r#"{"op":"shutdown"}"#).is_err());
        let line = encode(&status);
        assert_eq!(line.last(), Some(&b'\n'));
        assert_eq!(line.iter().filter(|&&b| b == b'\n').count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn m1_unencodable_answer_becomes_an_error_line() {
        use std::os::unix::ffi::OsStrExt;
        let file = PathBuf::from(std::ffi::OsStr::from_bytes(b"/tmp/\xff.html"));
        let line = encode(&Response::Boot { file });
        let back: Response = serde_json::from_slice(&line).unwrap();
        assert!(matches!(back, Response::Error { .. }), "{back:?}");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn m1_read_line_caps_and_splits() {
        use tokio::net::UnixStream;

        async fn read_after(input: &[u8], max: usize) -> Line {
            let (mut a, mut b) = UnixStream::pair().unwrap();
            write_all(&mut a, input).await.unwrap();
            drop(a);
            read_line(&mut b, max).await.unwrap()
        }
        assert_eq!(read_after(b"", 8).await, Line::Empty);
        assert_eq!(
            read_after(b"abc\nrest", 8).await,
            Line::Complete(b"abc".to_vec())
        );
        assert_eq!(read_after(b"abc", 8).await, Line::Complete(b"abc".to_vec()));
        assert_eq!(
            read_after(b"12345678\n", 8).await,
            Line::Complete(b"12345678".to_vec())
        );
        assert_eq!(read_after(b"123456789\n", 8).await, Line::TooLong);
        assert_eq!(read_after(&[b'x'; 5000], MAX_REQUEST).await, Line::TooLong);
    }
}
