//! The editor service end to end over real TCP: `camilla open
//! --no-browser`, the boot exchange, the second instance, `doctor`, the
//! stop on SIGTERM, and the M2 canary (01 §6.4; 04 M1, M2, T1.1, T13.1;
//! phase 14 tasks 2, 10, 13; plan decisions C, F, L, N).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// A fake GitHub token that must never come out anywhere (04 M2).
const CANARY: &str = "ghu_TESTTESTTESTTESTTESTTESTTESTTEST";

struct Res {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}

impl Res {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// One HTTP/1.1 request over a fresh connection. `head` holds the extra
/// header lines, each ending in CRLF.
fn http(port: u16, method: &str, path: &str, host: &str, head: &str, body: &str) -> Res {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    write!(
        s,
        "{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n{head}Content-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut raw = Vec::new();
    s.read_to_end(&mut raw).unwrap();
    let text = String::from_utf8_lossy(&raw).into_owned();
    let (head, rest) = text.split_once("\r\n\r\n").unwrap();
    let mut lines = head.split("\r\n");
    let status = lines
        .next()
        .unwrap()
        .split(' ')
        .nth(1)
        .unwrap()
        .parse()
        .unwrap();
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| l.split_once(": "))
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
    let chunked = headers
        .iter()
        .any(|(k, v)| k.eq_ignore_ascii_case("transfer-encoding") && v.contains("chunked"));
    let body = if chunked {
        unchunk(rest)
    } else {
        rest.to_owned()
    };
    Res {
        status,
        headers,
        body,
    }
}

fn unchunk(mut s: &str) -> String {
    let mut out = String::new();
    while let Some((size, rest)) = s.split_once("\r\n") {
        let n = usize::from_str_radix(size.trim(), 16).unwrap();
        if n == 0 {
            break;
        }
        out.push_str(&rest[..n]);
        s = &rest[n + 2..];
    }
    out
}

/// The value of `"token":"…"` in a JSON body.
fn token_in(body: &str) -> String {
    let at = body.find("\"token\":\"").unwrap() + 9;
    body[at..at + 64].to_owned()
}

fn camilla(data: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_camilla"));
    c.env(store::DATA_DIR_ENV, data)
        .env_remove("RUST_LOG")
        .stdin(Stdio::null());
    c
}

/// Reads a pipe to its end on a thread.
fn drain(r: impl Read + Send + 'static) -> JoinHandle<String> {
    std::thread::spawn(move || {
        let mut s = String::new();
        let _ = BufReader::new(r).read_to_string(&mut s);
        s
    })
}

/// The boot file named on a `camilla open --no-browser` line, and the port
/// and token in it.
fn boot_file(line: &str) -> (PathBuf, u16, String) {
    let file = PathBuf::from(line.trim().rsplit_once(": ").unwrap().1);
    let html = std::fs::read_to_string(&file).unwrap();
    assert!(!html.contains("<script"), "{html}");
    let at = html.find("url=http://127.0.0.1:").unwrap() + "url=http://127.0.0.1:".len();
    let (port, rest) = html[at..].split_once("/boot#t=").unwrap();
    (file, port.parse().unwrap(), rest[..64].to_owned())
}

struct Session {
    cookie: String,
    token: String,
}

fn redeem(port: u16, boot: &str) -> Res {
    let origin = format!("http://127.0.0.1:{port}");
    http(
        port,
        "POST",
        "/api/v1/boot",
        &format!("127.0.0.1:{port}"),
        &format!(
            "Origin: {origin}\r\nSec-Fetch-Site: same-origin\r\nContent-Type: application/json\r\n"
        ),
        &format!("{{\"token\":\"{boot}\"}}"),
    )
}

fn api(port: u16, s: &Session, method: &str, path: &str, extra: &str, body: &str) -> Res {
    http(
        port,
        method,
        path,
        &format!("127.0.0.1:{port}"),
        &format!(
            "Cookie: {}\r\nX-Camilla-Token: {}\r\nSec-Fetch-Site: same-origin\r\n{extra}",
            s.cookie, s.token
        ),
        body,
    )
}

fn wait_exit(child: &mut Child, limit: Duration) -> std::process::ExitStatus {
    let start = Instant::now();
    loop {
        if let Some(st) = child.try_wait().unwrap() {
            return st;
        }
        assert!(start.elapsed() < limit, "camilla didn't stop");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Every file under `dir`, as text.
fn texts(dir: &Path) -> Vec<(PathBuf, String)> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(dir) else {
        return out;
    };
    for e in rd.flatten() {
        let p = e.path();
        if e.file_type().unwrap().is_dir() {
            out.extend(texts(&p));
        } else if let Ok(b) = std::fs::read(&p) {
            out.push((p, String::from_utf8_lossy(&b).into_owned()));
        }
    }
    out
}

/// 01 §6.4, 04 M1, M2, T13.1, phase 14 decisions C, F, L, N: the whole
/// local flow over TCP, then the canary search.
#[test]
fn f_open_boot_second_instance_doctor_stop_and_canary() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    // The canary in the site config, on a line that doesn't parse: the
    // author's own text goes to the editor (the snapshot, later its
    // errors), but no log or state file holds it.
    std::fs::create_dir_all(data.join("workspace/_source/_site")).unwrap();
    std::fs::write(data.join(store::DATA_FOLDER_MARKER), b"").unwrap();
    std::fs::write(
        data.join("workspace/_source/_site/config.toml"),
        format!("title = \"T\"\ngithub-token = {CANARY}\n"),
    )
    .unwrap();
    let mut child = camilla(&data)
        .args(["open", "--no-browser"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let stderr = drain(child.stderr.take().unwrap());
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    stdout.read_line(&mut line).unwrap();
    assert!(
        line.starts_with("open this file in your browser: "),
        "{line:?}"
    );
    let stdout = drain(stdout);
    let (file, port, boot) = boot_file(&line);
    let host = format!("127.0.0.1:{port}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&file).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "the boot file is owner-only (F)");
    }

    // T1.1: a rebinding Host is refused on the real listener.
    assert_eq!(http(port, "GET", "/boot", "localhost", "", "").status, 403);
    let page = http(port, "GET", "/boot", &host, "", "");
    assert_eq!(page.status, 200);
    assert!(
        page.header("content-security-policy")
            .unwrap()
            .contains("frame-ancestors 'none'")
    );

    // The boot exchange: once, and the file goes.
    let res = redeem(port, &boot);
    assert_eq!(res.status, 200, "{}", res.body);
    let cookie = res.header("set-cookie").unwrap();
    assert!(cookie.contains("HttpOnly") && cookie.contains("SameSite=Strict"));
    let s = Session {
        cookie: cookie.split(';').next().unwrap().to_owned(),
        token: token_in(&res.body),
    };
    assert_eq!(redeem(port, &boot).status, 401);
    let start = Instant::now();
    while file.exists() {
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "the boot file stayed"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    let status = api(port, &s, "GET", "/api/v1/status", "", "");
    assert_eq!(status.status, 200);
    assert!(status.body.contains("\"rev\""), "{}", status.body);
    // The config holding the canary was gathered (its only file).
    assert!(status.body.contains("\"files\":1"), "{}", status.body);

    // The canary goes in everywhere a client can put it.
    let refused = [
        http(
            port,
            "GET",
            &format!("/api/v1/status?code={CANARY}&state={CANARY}"),
            &host,
            &format!("Authorization: Bearer {CANARY}\r\nCookie: gh={CANARY}\r\n"),
            "",
        ),
        http(
            port,
            "GET",
            &format!("/{CANARY}"),
            &format!("{CANARY}.example"),
            "",
            "",
        ),
        redeem(port, CANARY),
        api(
            port,
            &s,
            "GET",
            &format!("/api/v1/{CANARY}"),
            &format!("X-Extra: {CANARY}\r\n"),
            "",
        ),
        api(
            port,
            &s,
            "POST",
            "/api/v1/auth/logout",
            "Origin: null\r\nContent-Type: application/json\r\n",
            &format!("{{\"token\":\"{CANARY}\"}}"),
        ),
    ];
    for r in &refused {
        assert!(r.status >= 400, "{}", r.status);
        assert!(
            !r.body.contains(CANARY),
            "an error echoed the canary: {}",
            r.body
        );
    }

    // T13.1: a second `open` gets a boot file from the running instance.
    let second = camilla(&data)
        .args(["open", "--no-browser"])
        .output()
        .unwrap();
    assert!(
        second.status.success(),
        "{}",
        String::from_utf8_lossy(&second.stderr)
    );
    let out = String::from_utf8_lossy(&second.stdout).into_owned();
    assert!(out.starts_with("camilla is already running; "), "{out}");
    let (_, port2, boot2) = boot_file(&out);
    assert_eq!(port2, port);
    let res = redeem(port, &boot2);
    assert_eq!(res.status, 200);
    let s2 = Session {
        cookie: res
            .header("set-cookie")
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_owned(),
        token: token_in(&res.body),
    };

    // `doctor` sees the running instance (L, N).
    let doctor = camilla(&data).arg("doctor").output().unwrap();
    let report = String::from_utf8_lossy(&doctor.stdout).into_owned();
    assert!(doctor.status.success(), "{report}");
    assert!(
        report.contains(&format!("camilla is running (process {})", child.id())),
        "{report}"
    );
    assert!(
        report.contains("file system: the data folder is on a local file system"),
        "{report}"
    );

    // A write, then the feed from the rev at the start, so the canary grep
    // below reads real events (security review finding 5b).
    let at = status.body.find("\"rev\":\"").unwrap() + 7;
    let rev = &status.body[at..at + status.body[at..].find('"').unwrap()];
    let origin = format!("Origin: http://127.0.0.1:{port}\r\nContent-Type: application/json\r\n");
    let created = api(
        port,
        &s,
        "POST",
        "/api/v1/entries",
        &origin,
        "{\"module\":\"t.page@0\",\"path\":\"notes/a\",\"change\":\"c-1\"}",
    );
    assert_eq!(created.status, 201, "{}", created.body);
    let since = format!("/api/v1/changes?since={rev}&wait=0");
    let changes = api(port, &s, "GET", &since, "", "");
    assert_eq!(changes.status, 200);
    assert!(changes.body.contains("snapshot.delta"), "{}", changes.body);
    assert_eq!(
        api(port, &s2, "POST", "/api/v1/auth/logout", &origin, "{}").status,
        200
    );
    assert_eq!(api(port, &s, "GET", "/api/v1/status", "", "").status, 401);

    // N: SIGTERM stops it like Ctrl-C, removing the socket and boot files.
    #[cfg(unix)]
    {
        let killed = Command::new("kill")
            .args(["-TERM", &child.id().to_string()])
            .status()
            .unwrap();
        assert!(killed.success());
        let st = wait_exit(&mut child, Duration::from_secs(15));
        assert!(st.success(), "{st:?}");
        let run = data.join("run");
        let left: Vec<_> = std::fs::read_dir(&run)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with("boot-") || n == "api.sock")
            .collect();
        assert!(left.is_empty(), "{left:?}");
    }
    #[cfg(not(unix))]
    {
        child.kill().unwrap();
        wait_exit(&mut child, Duration::from_secs(15));
    }
    let stderr = stderr.join().unwrap();
    let stdout = stdout.join().unwrap();
    assert!(stderr.contains("listening on 127.0.0.1"), "{stderr}");

    // M2 canary: no secret in the logs, stderr, stdout, state/, the feed or
    // the doctor report.
    let mut places = vec![
        ("stderr".into(), stderr),
        ("stdout".into(), stdout),
        ("changes".into(), changes.body),
        ("doctor".into(), report),
        ("second open".into(), out),
    ];
    for (p, t) in texts(&data.join("logs"))
        .into_iter()
        .chain(texts(&data.join("state")))
    {
        places.push((p.display().to_string(), t));
    }
    assert!(
        places.iter().any(|(p, _)| p.ends_with("editor.log")),
        "no log file was written"
    );
    let sid = s.cookie.trim_start_matches("sid=").to_owned();
    let secrets = [CANARY, &boot, &boot2, &s.token, &s2.token, &sid];
    for (place, text) in &places {
        for secret in secrets {
            assert!(!text.contains(secret), "a secret is in {place}");
        }
    }
}
