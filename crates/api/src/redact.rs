//! Log redaction, the log file and the panic hook (04 M2;
//! security-editor-service.md "Logging and redaction"; phase 14 plan
//! decision K and task 12).
//!
//! Every formatted log line passes through [`redact`] before it reaches
//! stderr or `<data>/logs/editor.log`, whatever the field or message, so a
//! secret that slips into a log call is still masked. It masks:
//!
//! - GitHub token shapes: `ghu_`, `gho_`, `ghs_`, `ghr_`, `ghp_`,
//!   `github_pat_` and what follows;
//! - runs of 32 or more hex digits: the editor's boot, session and header
//!   tokens and capabilities (64 hex), and client secrets (40 hex);
//! - the values of `Authorization`, `Cookie`, `Set-Cookie`,
//!   `X-Camilla-Token`, `client_secret`, `password` and `token`;
//! - the URL parameters `code`, `state`, `code_verifier` and `t`: OAuth's
//!   and the boot fragment's. They are masked after `?`, `&` or `#`, and
//!   after any other non-word byte when the value is followed by `&` (a
//!   query or form body, as in `body="code=…&state=…"`), so the service's
//!   own `code=<error code>` log fields stay readable.
//!
//! Code still never logs entry text or diagnostic messages (they quote
//! entry text); it logs ids, paths and codes. The log file is 0600 in a
//! 0700 folder, at most [`LOG_CAP`] bytes, with one older file kept.

use std::borrow::Cow;
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use tracing_subscriber::fmt::MakeWriter;

/// The log file's cap before it is rotated.
pub const LOG_CAP: u64 = 10 << 20;
/// What replaces a secret.
pub const MASK: &str = "[redacted]";

const TOKEN_PREFIXES: [&str; 6] = ["ghu_", "gho_", "ghs_", "ghr_", "ghp_", "github_pat_"];
/// Header names whose whole value, to the end of the line or the closing
/// quote, is masked wherever it appears as `name: v` or `name=v`.
const HEADER_KEYS: [&str; 5] = [
    "authorization",
    "proxy-authorization",
    "cookie",
    "set-cookie",
    "x-camilla-token",
];
/// Keys whose value, one word, is masked.
const WORD_KEYS: [&str; 3] = ["client_secret", "password", "token"];
/// URL parameters whose values are masked after `?`, `&` or `#`, and
/// after any other non-word byte when they look like a query or form body
/// (`code=…&state=…`), so the service's own `code=<error code>` log
/// fields stay readable.
const URL_KEYS: [&str; 4] = ["code_verifier", "code", "state", "t"];
const MIN_HEX_RUN: usize = 32;

fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

fn is_value_end(b: u8) -> bool {
    matches!(
        b,
        b'"' | b'\'' | b'&' | b';' | b',' | b'#' | b'}' | b')' | b']'
    ) || b.is_ascii_whitespace()
}

/// Where a masked value starts after a key at `i`, and whether it runs to
/// the end of the line (a header's value) rather than one word.
fn key_at(bytes: &[u8], i: usize) -> Option<(usize, bool)> {
    let lower = |k: &str| {
        bytes.len() >= i + k.len()
            && bytes[i..i + k.len()].eq_ignore_ascii_case(k.as_bytes())
            && bytes.get(i + k.len()).is_none_or(|b| !is_word(*b))
    };
    let after_key = |len: usize| {
        // Quotes and spaces, then `=` or `:`, then quotes and spaces.
        let mut j = i + len;
        while matches!(bytes.get(j), Some(b'"' | b'\'' | b' ')) {
            j += 1;
        }
        if !matches!(bytes.get(j), Some(b'=' | b':')) {
            return None;
        }
        j += 1;
        while matches!(bytes.get(j), Some(b'"' | b'\'' | b' ')) {
            j += 1;
        }
        Some(j)
    };
    let boundary = i == 0 || !is_word(bytes[i - 1]);
    if boundary {
        for k in HEADER_KEYS {
            if lower(k) {
                return after_key(k.len()).map(|v| (v, true));
            }
        }
        for k in WORD_KEYS {
            if lower(k) {
                return after_key(k.len()).map(|v| (v, false));
            }
        }
    }
    let in_url = i > 0 && matches!(bytes[i - 1], b'?' | b'&' | b'#');
    // Re-review N5: any non-word byte, so `body="code=…&…"` and
    // `query=code=…&…` are masked too.
    if boundary {
        for k in URL_KEYS {
            if lower(k) && bytes.get(i + k.len()) == Some(&b'=') {
                let v = i + k.len() + 1;
                if in_url || value_then_ampersand(bytes, v) {
                    return Some((v, false));
                }
            }
        }
    }
    None
}

/// Whether the value starting at `v` is followed by `&`: a query string or
/// form body, not a `key=value` log field.
fn value_then_ampersand(bytes: &[u8], v: usize) -> bool {
    let mut j = v;
    while j < bytes.len() && !is_value_end(bytes[j]) {
        j += 1;
    }
    bytes.get(j) == Some(&b'&')
}

/// Masks the secrets in `s` (see the module docs).
pub fn redact(s: &str) -> Cow<'_, str> {
    let bytes = s.as_bytes();
    let mut out = String::new();
    let mut copied = 0;
    let mut i = 0;
    let flush = |out: &mut String, from: usize, to: usize, copied: &mut usize| {
        out.push_str(&s[*copied..from]);
        out.push_str(MASK);
        *copied = to;
    };
    while i < bytes.len() {
        // Token prefixes, wherever they start: after an escape (`\nghu_`)
        // or a percent-encoding (`%3Dghu_`) too (security review finding 6).
        if let Some(p) = TOKEN_PREFIXES
            .iter()
            .find(|p| bytes[i..].starts_with(p.as_bytes()))
        {
            let mut j = i + p.len();
            while j < bytes.len() && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
                j += 1;
            }
            flush(&mut out, i, j, &mut copied);
            i = j;
            continue;
        }
        // Keyed values.
        if let Some((v, line)) = key_at(bytes, i) {
            let mut j = v;
            let end = |b: u8| {
                if line {
                    matches!(b, b'"' | b'\'' | b'\n' | b'\r')
                } else {
                    is_value_end(b)
                }
            };
            while j < bytes.len() && !end(bytes[j]) {
                j += 1;
            }
            if j > v {
                out.push_str(&s[copied..v]);
                out.push_str(MASK);
                copied = j;
                i = j;
                continue;
            }
        }
        // Long hex runs, whatever is next to them (`\n<hex>`, `%20<hex>`).
        if bytes[i].is_ascii_hexdigit() {
            let mut j = i;
            while j < bytes.len() && bytes[j].is_ascii_hexdigit() {
                j += 1;
            }
            if j - i >= MIN_HEX_RUN {
                flush(&mut out, i, j, &mut copied);
                i = j;
                continue;
            }
            i = j.max(i + 1);
            continue;
        }
        i += 1;
    }
    if copied == 0 {
        Cow::Borrowed(s)
    } else {
        out.push_str(&s[copied..]);
        Cow::Owned(out)
    }
}

#[derive(Debug)]
struct LogFile {
    path: PathBuf,
    file: File,
    len: u64,
}

fn open_log(path: &Path) -> io::Result<File> {
    let mut o = OpenOptions::new();
    o.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    let file = o.open(path)?;
    // `mode` applies only when the file is created: tighten an older one.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if file.metadata()?.permissions().mode() & 0o077 != 0 {
            file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        }
    }
    Ok(file)
}

impl LogFile {
    fn open(dir: &Path) -> io::Result<Self> {
        // 0700, or an owner-only DACL on Windows; a link is refused (T5.5).
        crate::platform::make_private_dir(dir)?;
        let path = dir.join("editor.log");
        let file = open_log(&path)?;
        let len = file.metadata()?.len();
        Ok(Self { path, file, len })
    }

    fn write(&mut self, line: &[u8]) {
        if self.len + line.len() as u64 > LOG_CAP {
            let old = self.path.with_extension("log.1");
            if std::fs::rename(&self.path, &old).is_ok()
                && let Ok(f) = open_log(&self.path)
            {
                self.file = f;
                self.len = 0;
            }
        }
        if self.file.write_all(line).is_ok() {
            self.len += line.len() as u64;
        }
    }
}

/// Where redacted lines go.
#[derive(Debug)]
pub struct Sink {
    stderr: bool,
    /// Set once, by [`attach_log_file`], when this process becomes the
    /// primary instance: a second `camilla open` never writes the log.
    file: OnceLock<Mutex<LogFile>>,
    /// Tests: lines kept in memory.
    memory: Option<Mutex<Vec<String>>>,
}

impl Sink {
    fn emit(&self, line: &str) {
        if self.stderr {
            let _ = io::stderr().lock().write_all(line.as_bytes());
        }
        if let Some(f) = self.file.get() {
            f.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .write(line.as_bytes());
        }
        if let Some(m) = &self.memory {
            m.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(line.to_owned());
        }
    }

    /// A sink that keeps lines in memory (tests).
    pub fn memory() -> Arc<Self> {
        Arc::new(Self {
            stderr: false,
            file: OnceLock::new(),
            memory: Some(Mutex::new(Vec::new())),
        })
    }

    /// The lines kept in memory.
    pub fn lines(&self) -> Vec<String> {
        self.memory
            .as_ref()
            .map(|m| m.lock().unwrap_or_else(PoisonError::into_inner).clone())
            .unwrap_or_default()
    }
}

/// Buffers one formatted event and writes it, redacted, when dropped.
#[derive(Debug)]
pub struct RedactingWriter {
    sink: Arc<Sink>,
    buf: Vec<u8>,
}

impl Write for RedactingWriter {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.buf.extend_from_slice(b);
        Ok(b.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for RedactingWriter {
    fn drop(&mut self) {
        if !self.buf.is_empty() {
            let text = String::from_utf8_lossy(&self.buf);
            self.sink.emit(&redact(&text));
        }
    }
}

/// The `MakeWriter` for the subscriber.
#[derive(Debug, Clone)]
pub struct MakeRedacting(pub Arc<Sink>);

impl<'a> MakeWriter<'a> for MakeRedacting {
    type Writer = RedactingWriter;

    fn make_writer(&'a self) -> Self::Writer {
        RedactingWriter {
            sink: Arc::clone(&self.0),
            buf: Vec::new(),
        }
    }
}

/// The global sink [`init`] installed.
static GLOBAL: OnceLock<Arc<Sink>> = OnceLock::new();

/// Installs the redacting subscriber (INFO, to stderr) and the panic hook
/// for the whole process (04 M2, plan K). Call it once, first thing; the
/// log file comes later, from [`attach_log_file`].
pub fn init() -> io::Result<()> {
    let sink = Arc::new(Sink {
        stderr: true,
        file: OnceLock::new(),
        memory: None,
    });
    let subscriber = tracing_subscriber::fmt()
        .with_writer(MakeRedacting(Arc::clone(&sink)))
        .with_target(false)
        .with_max_level(tracing::Level::INFO)
        .finish();
    tracing::subscriber::set_global_default(subscriber).map_err(io::Error::other)?;
    let _ = GLOBAL.set(sink);
    std::panic::set_hook(Box::new(panic_hook));
    Ok(())
}

/// Also writes the log to `<logs>/editor.log` (0600 in a 0700 folder, 10
/// MiB, one rotated file). Only the primary instance calls it. Does nothing
/// without [`init`], or when a file is already attached.
pub fn attach_log_file(logs: &Path) -> io::Result<()> {
    if let Some(sink) = GLOBAL.get()
        && sink.file.get().is_none()
    {
        let _ = sink.file.set(Mutex::new(LogFile::open(logs)?));
    }
    Ok(())
}

/// Reports a panic through the redacting log instead of the default hook,
/// which would print the payload as it is (04 M2: "a panic hook that
/// scrubs secrets").
pub fn panic_hook(info: &std::panic::PanicHookInfo<'_>) {
    let text = info.to_string();
    tracing::error!(panic = %redact(&text), "internal error");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 04 M2: token shapes, keyed values, URL parameters and long hex runs
    /// are masked; ordinary text isn't.
    #[test]
    fn m2_redaction_masks_secrets() {
        let hex64 = "a".repeat(64);
        let cases = [
            ("token ghu_TESTTESTTEST123 here", "token [redacted] here"),
            ("x=github_pat_11AB_cd", "x=[redacted]"),
            (
                "Authorization: Bearer abc\nnext",
                "Authorization: [redacted]\nnext",
            ),
            (
                "{\"x-camilla-token\": \"zz9\"}",
                "{\"x-camilla-token\": \"[redacted]\"}",
            ),
            ("cookie=sid=1; a=b", "cookie=[redacted]"),
            ("password: hunter2 ok", "password: [redacted] ok"),
            (
                "GET /cb?code=XYZ&state=abc",
                "GET /cb?code=[redacted]&state=[redacted]",
            ),
            ("/boot#t=123", "/boot#t=[redacted]"),
            ("client_secret = s3cr3t", "client_secret = [redacted]"),
            // Security review finding 6.
            ("x\\nghu_TESTTEST y", "x\\n[redacted] y"),
            ("a%3Dghu_TESTTEST", "a%3D[redacted]"),
            ("code=XYZ&state=abc", "code=[redacted]&state=[redacted]"),
            (
                "body: state=abc&code=XYZ",
                "body: state=[redacted]&code=[redacted]",
            ),
            // Security re-review N5.
            (
                "body=\"code=XYZ&state=abc\"",
                "body=\"code=[redacted]&state=[redacted]\"",
            ),
            (
                "query=code=XYZ&state=abc",
                "query=code=[redacted]&state=[redacted]",
            ),
            ("(t=XYZ&x=1)", "(t=[redacted]&x=1)"),
        ];
        for (input, want) in cases {
            assert_eq!(redact(input), want, "{input}");
        }
        assert_eq!(redact(&format!("/p/{hex64}/x")), "/p/[redacted]/x");
        assert_eq!(redact(&format!("%20{hex64}")), "%[redacted]");
        assert_eq!(redact(&format!("\\n{hex64}z")), "\\n[redacted]z");
        let kept = [
            "request refused class=Api code=host",
            "code=session",
            "an entry can't be parsed path=_source/a.md code=E-ENV",
            "refused (code=host), state=open",
            "state of the job: build",
            "the session token is missing",
            "path=_source/blog/a.md id=01jabc",
            "deadbeef 1234",
        ];
        for k in kept {
            assert_eq!(redact(k), k);
        }
    }

    /// 04 M2: a panic's text reaches the log redacted, through the hook
    /// [`init`] installs, never as the default hook would print it.
    #[test]
    #[allow(clippy::panic)]
    fn m2_panic_hook_redacts() {
        let sink = Sink::memory();
        let sub = tracing_subscriber::fmt()
            .with_writer(MakeRedacting(Arc::clone(&sink)))
            .with_target(false)
            .finish();
        let hex = "b".repeat(64);
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(panic_hook));
        let caught = tracing::subscriber::with_default(sub, || {
            std::panic::catch_unwind(|| panic!("leaked ghu_TESTTESTTESTTEST and {hex}"))
        });
        std::panic::set_hook(previous);
        assert!(caught.is_err());
        let logged = sink.lines().concat();
        assert!(logged.contains("internal error"), "{logged}");
        assert!(logged.contains("[redacted]"), "{logged}");
        assert!(
            !logged.contains("ghu_TEST") && !logged.contains(&hex),
            "{logged}"
        );
    }

    /// 04 M2: [`init`] itself installs the redacting panic hook (security
    /// review finding 5a). A child run of this test binary calls `init` and
    /// panics with a fake token; only the redacted text may come out.
    #[test]
    fn m2_init_installs_the_redacting_panic_hook() {
        const PROBE: &str = "CAMILLA_REDACT_PANIC_PROBE";
        const TOKEN: &str = "ghu_TESTTESTTESTTESTPANIC";
        if std::env::var_os(PROBE).is_some() {
            init().unwrap();
            panic!("probe leaked {TOKEN}");
        }
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "redact::tests::m2_init_installs_the_redacting_panic_hook",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(PROBE, "1")
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        let all = format!("{stderr}{}", String::from_utf8_lossy(&out.stdout));
        assert!(!out.status.success(), "the probe didn't panic: {all}");
        assert!(stderr.contains("internal error"), "{all}");
        assert!(stderr.contains("probe leaked [redacted]"), "{all}");
        assert!(!all.contains(TOKEN), "{all}");
    }

    #[test]
    fn m2_writer_redacts_whole_events() {
        let sink = Sink::memory();
        {
            let mut w = MakeRedacting(Arc::clone(&sink)).make_writer();
            let _ = w.write_all(b"one ghu_");
            let _ = w.write_all(b"SECRET two\n");
        }
        assert_eq!(sink.lines(), ["one [redacted] two\n"]);
    }
}
