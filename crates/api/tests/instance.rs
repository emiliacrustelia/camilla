//! One editor instance per data folder (phase 14 task 2, plan decision C;
//! 04 M1, T13.1, T13.2; 02 J8), and the shared-file-system check (phase 14
//! decision N).
//!
//! The second-OS-user test is Linux only and ignored by default; Linux CI
//! runs it with
//! `cargo test -p api --locked --test instance -- --ignored m1_second_os_user`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use api::instance::{self, Claim, Primary, Request, Response};
use tokio::task::JoinHandle;

fn primary(claim: Claim) -> Primary {
    match claim {
        Claim::Primary(primary) => primary,
        Claim::Running => panic!("expected to be the primary"),
    }
}

/// Serves `primary`, answering `Boot` with `boot.html` and `Status` with
/// port 1 and this pid, and counting the handler's calls in `calls`.
fn serve(primary: Primary, calls: Arc<AtomicUsize>) -> JoinHandle<()> {
    tokio::spawn(primary.serve(move |request| {
        calls.fetch_add(1, Ordering::SeqCst);
        async move {
            match request {
                Request::Boot => Response::Boot {
                    file: PathBuf::from("boot.html"),
                },
                Request::Status => Response::Status {
                    port: 1,
                    pid: std::process::id(),
                },
            }
        }
    }))
}

/// Drops a served primary and waits until it's gone (endpoint closed, lock
/// released).
async fn stop(task: JoinHandle<()>) {
    task.abort();
    let _ = task.await;
}

fn status() -> Response {
    Response::Status {
        port: 1,
        pid: std::process::id(),
    }
}

#[tokio::test]
async fn t13_1_second_claim_is_running() {
    let dir = tempfile::tempdir().unwrap();
    let run = dir.path().join("run");
    let first = primary(instance::claim(&run).unwrap());
    assert!(matches!(instance::claim(&run).unwrap(), Claim::Running));
    assert!(matches!(instance::claim(&run).unwrap(), Claim::Running));

    // J8: the OS releases the lock with its handle, so the next claim wins.
    drop(first);
    let task = serve(primary(instance::claim(&run).unwrap()), Arc::default());
    assert!(matches!(instance::claim(&run).unwrap(), Claim::Running));
    assert_eq!(
        instance::request(&run, &Request::Status).await.unwrap(),
        status()
    );

    // Dropping a serving primary releases it too.
    stop(task).await;
    primary(instance::claim(&run).unwrap());
}

#[test]
fn m1_claim_outside_a_runtime_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let err = instance::claim(&dir.path().join("run")).unwrap_err();
    assert!(err.to_string().contains("tokio runtime"), "{err}");
}

#[cfg(unix)]
#[tokio::test]
async fn t13_1_stale_socket_file_is_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let run = dir.path().join("run");
    std::fs::create_dir(&run).unwrap();
    let sock = run.join("api.sock");

    // A crashed instance leaves its socket file behind: bound, never
    // unlinked. Nothing answers on it.
    drop(std::os::unix::net::UnixListener::bind(&sock).unwrap());
    assert!(sock.exists());
    assert!(instance::request(&run, &Request::Status).await.is_err());

    let task = serve(primary(instance::claim(&run).unwrap()), Arc::default());
    assert_eq!(
        instance::request(&run, &Request::Status).await.unwrap(),
        status()
    );
    stop(task).await;
    assert!(!sock.exists(), "a dropped primary removes its socket file");

    // A plain file in its place is replaced as well.
    std::fs::write(&sock, b"leftover").unwrap();
    let task = serve(primary(instance::claim(&run).unwrap()), Arc::default());
    assert_eq!(
        instance::request(&run, &Request::Status).await.unwrap(),
        status()
    );
    stop(task).await;
}

#[cfg(unix)]
#[tokio::test]
async fn m1_run_dir_and_socket_are_owner_only() {
    use std::os::unix::fs::PermissionsExt;
    let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;

    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let run = data.join("run");
    let first = primary(instance::claim(&run).unwrap());
    assert_eq!(mode(&data), 0o700, "parents made on the way are 0700 too");
    assert_eq!(mode(&run), 0o700);
    assert_eq!(mode(&run.join("api.sock")), 0o600);
    assert_eq!(mode(&run.join("instance.lock")), 0o600);
    drop(first);

    // An existing run folder with looser modes is tightened.
    std::fs::set_permissions(&run, std::fs::Permissions::from_mode(0o755)).unwrap();
    let _second = primary(instance::claim(&run).unwrap());
    assert_eq!(mode(&run), 0o700);
    assert_eq!(mode(&run.join("api.sock")), 0o600);
    assert!(api::platform::dir_is_private(&run).unwrap());
}

/// T5.5, 04 M1: `make_private_dir` (for `<data>/logs/`, say) and the
/// `doctor` check that reads it back. On Windows the folder starts with the
/// temp folder's inherited entries, which aren't private.
#[test]
fn t5_5_make_private_dir_makes_a_folder_private() {
    use api::platform::{dir_is_private, make_private_dir};

    let dir = tempfile::tempdir().unwrap();
    let logs = dir.path().join("data").join("logs");
    std::fs::create_dir_all(&logs).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&logs, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    assert!(!dir_is_private(&logs).unwrap());
    make_private_dir(&logs).unwrap();
    assert!(dir_is_private(&logs).unwrap());
    make_private_dir(&logs).unwrap();
    assert!(dir_is_private(&logs).unwrap(), "a second call keeps it so");

    // A new folder, with its missing parents.
    let fresh = dir.path().join("a").join("b");
    make_private_dir(&fresh).unwrap();
    assert!(dir_is_private(&fresh).unwrap());

    // A file is no private folder, and isn't turned into one.
    let file = dir.path().join("file");
    std::fs::write(&file, b"x").unwrap();
    assert!(!dir_is_private(&file).unwrap());
    assert!(make_private_dir(&file).is_err());
    assert!(dir_is_private(&dir.path().join("missing")).is_err());
}

/// T5.5, 04 M1: a private folder's own entries pass the tree check, shallow
/// and deep (on unix it checks nothing; the Windows refusals have unit tests
/// in `platform::windows`).
#[test]
fn t5_5_check_private_tree_passes_an_ordinary_tree() {
    use api::platform::{check_private_tree, make_private_dir};

    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    std::fs::create_dir_all(data.join("sources").join("notes")).unwrap();
    std::fs::write(data.join("sources").join("notes").join("a.md"), b"x").unwrap();
    make_private_dir(&data.join("logs")).unwrap();
    make_private_dir(&data).unwrap();
    check_private_tree(&data, false).unwrap();
    check_private_tree(&data, true).unwrap();
}

/// 04 M1, T5.5: a symbolic link where `run/` (or any private folder) should
/// be is refused, and its target is left as it was.
#[cfg(unix)]
#[tokio::test]
async fn m1_symlinked_run_folder_is_refused() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;

    let dir = tempfile::tempdir().unwrap();
    let elsewhere = dir.path().join("elsewhere");
    std::fs::create_dir(&elsewhere).unwrap();
    std::fs::set_permissions(&elsewhere, std::fs::Permissions::from_mode(0o755)).unwrap();
    let run = dir.path().join("run");
    symlink(&elsewhere, &run).unwrap();

    let err = instance::claim(&run).unwrap_err();
    assert!(err.to_string().contains("is a symbolic link"), "{err}");
    let err = api::platform::make_private_dir(&run).unwrap_err();
    assert!(err.to_string().contains("is a symbolic link"), "{err}");
    assert_eq!(mode(&elsewhere), 0o755, "the link's target is untouched");
    assert!(!elsewhere.join("instance.lock").exists());

    // A dangling link too.
    let dangling = dir.path().join("dangling");
    symlink(dir.path().join("missing"), &dangling).unwrap();
    let err = api::platform::make_private_dir(&dangling).unwrap_err();
    assert!(err.to_string().contains("is a symbolic link"), "{err}");
    assert!(!dir.path().join("missing").exists());
}

#[cfg(unix)]
#[tokio::test]
async fn t13_1_socket_path_too_long_is_a_clear_error() {
    let dir = tempfile::tempdir().unwrap();
    let run = dir.path().join("d".repeat(120)).join("run");
    let err = instance::claim(&run).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
    assert!(
        err.to_string()
            .contains("data folder path is too long for the local socket"),
        "{err}"
    );
    assert!(!run.exists(), "nothing is created");
    let err = instance::request(&run, &Request::Status).await.unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
}

#[tokio::test]
async fn m1_request_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let run = dir.path().join("run");
    let calls = Arc::new(AtomicUsize::new(0));
    let task = serve(primary(instance::claim(&run).unwrap()), calls.clone());

    let boot = Response::Boot {
        file: PathBuf::from("boot.html"),
    };
    assert_eq!(instance::request(&run, &Request::Boot).await.unwrap(), boot);
    // Each request is a connection of its own.
    assert_eq!(instance::request(&run, &Request::Boot).await.unwrap(), boot);
    assert_eq!(
        instance::request(&run, &Request::Status).await.unwrap(),
        status()
    );
    assert_eq!(calls.load(Ordering::SeqCst), 3);

    // With the primary gone, a request fails at once rather than hangs.
    stop(task).await;
    assert!(instance::request(&run, &Request::Boot).await.is_err());
}

#[tokio::test]
async fn m1_slow_client_does_not_block_others() {
    let dir = tempfile::tempdir().unwrap();
    let run = dir.path().join("run");
    let entered = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Notify::new());
    let (entered_in, release_in) = (entered.clone(), release.clone());
    let task = tokio::spawn(
        primary(instance::claim(&run).unwrap()).serve(move |request| {
            let (entered, release) = (entered_in.clone(), release_in.clone());
            async move {
                if request == Request::Boot {
                    // A slow handler: it waits until the test lets it go.
                    entered.notify_one();
                    release.notified().await;
                    return Response::Boot {
                        file: PathBuf::from("boot.html"),
                    };
                }
                status()
            }
        }),
    );

    let slow_run = run.clone();
    let slow = tokio::spawn(async move { instance::request(&slow_run, &Request::Boot).await });
    entered.notified().await;
    // A client that connects and sends nothing.
    #[cfg(unix)]
    let _silent = std::os::unix::net::UnixStream::connect(run.join("api.sock")).unwrap();

    let quick = tokio::time::timeout(
        Duration::from_secs(2),
        instance::request(&run, &Request::Status),
    )
    .await
    .expect("a slow client blocked the others");
    assert_eq!(quick.unwrap(), status());

    release.notify_one();
    assert!(matches!(
        slow.await.unwrap().unwrap(),
        Response::Boot { .. }
    ));
    stop(task).await;
}

/// Sends `bytes` on a raw connection, ends the write side, and returns all
/// the primary sent before it closed.
#[cfg(unix)]
fn raw_exchange(sock: &std::path::Path, bytes: &[u8]) -> Vec<u8> {
    use std::io::{Read, Write};
    let mut stream = std::os::unix::net::UnixStream::connect(sock).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    stream
        .set_write_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    // The primary may close before reading everything (oversized lines).
    let _ = stream.write_all(bytes);
    let _ = stream.shutdown(std::net::Shutdown::Write);
    let mut answer = Vec::new();
    match stream.read_to_end(&mut answer) {
        Ok(_) => answer,
        // Linux resets a connection closed with unread data.
        Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => answer,
        Err(e) => panic!("reading the answer failed: {e}"),
    }
}

#[cfg(unix)]
#[tokio::test]
async fn m1_oversized_or_garbage_request_gets_no_answer_or_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let run = dir.path().join("run");
    let calls = Arc::new(AtomicUsize::new(0));
    let task = serve(primary(instance::claim(&run).unwrap()), calls.clone());
    let sock = run.join("api.sock");
    let exchange = |bytes: Vec<u8>| {
        let sock = sock.clone();
        tokio::task::spawn_blocking(move || raw_exchange(&sock, &bytes))
    };
    let parse = |answer: Vec<u8>| -> Response {
        assert_eq!(answer.last(), Some(&b'\n'), "one line");
        serde_json::from_slice(&answer).unwrap()
    };

    // Not a request: an error, which never echoes the line.
    for garbage in [
        &b"not json\n"[..],
        b"{\"op\":\"shutdown\"}\n",
        b"{\"kind\":\"status\"}\n",
        b"\xff\xfe\n",
    ] {
        let answer = parse(exchange(garbage.to_vec()).await.unwrap());
        let Response::Error { message } = answer else {
            panic!("expected an error for {garbage:?}, got {answer:?}");
        };
        assert!(!message.contains("shutdown"), "{message}");
    }

    // A valid request padded to exactly 4 KiB is answered...
    let mut at_cap = b"{\"op\":\"status\"".to_vec();
    at_cap.resize(4096 - 1, b' ');
    at_cap.extend_from_slice(b"}\n");
    assert_eq!(parse(exchange(at_cap).await.unwrap()), status());
    // ...one byte more gets no answer.
    let mut over_cap = b"{\"op\":\"status\"".to_vec();
    over_cap.resize(4096, b' ');
    over_cap.extend_from_slice(b"}\n");
    assert_eq!(exchange(over_cap).await.unwrap(), b"");
    // So does a long line with no newline at all.
    assert_eq!(exchange(vec![b'x'; 64 * 1024]).await.unwrap(), b"");
    // And an empty connection.
    assert_eq!(exchange(Vec::new()).await.unwrap(), b"");
    // The end of the stream also ends a line.
    assert_eq!(
        parse(exchange(b"{\"op\":\"status\"}".to_vec()).await.unwrap()),
        status()
    );

    // The primary survived all of it, and the handler saw only the two
    // valid requests.
    assert!(!task.is_finished());
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert_eq!(
        instance::request(&run, &Request::Status).await.unwrap(),
        status()
    );
    stop(task).await;
}

#[test]
fn n_shared_filesystem_is_none_for_a_temp_dir() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(api::platform::shared_filesystem(dir.path()).unwrap(), None);
    assert!(api::platform::shared_filesystem(&dir.path().join("missing")).is_err());
}

/// Set by `m1_second_os_user_is_refused` for the `peer_probe` it runs as
/// another OS user: the socket to probe.
#[cfg(target_os = "linux")]
const PEER_SOCKET_ENV: &str = "CAMILLA_PEER_TEST_SOCKET";
/// Starts the probe's verdict line on its stdout.
#[cfg(target_os = "linux")]
const VERDICT: &str = "PEER-PROBE: ";

/// 04 M1, T13.2: a second OS user who *can* reach the socket gets no answer,
/// because the primary checks the peer's uid. File modes are opened up here
/// so that only the uid check is left to refuse it. Needs passwordless
/// `sudo -n -u nobody`; it fails, never skips, without it.
#[cfg(target_os = "linux")]
#[ignore = "needs passwordless sudo; Linux CI runs it"]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn m1_second_os_user_is_refused() {
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;
    let chmod = |p: &std::path::Path, mode| {
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode)).unwrap();
    };

    let sudo = Command::new("sudo")
        .args(["-n", "-u", "nobody", "true"])
        .status();
    assert!(
        matches!(sudo, Ok(s) if s.success()),
        "m1_second_os_user_is_refused needs passwordless `sudo -n -u nobody`: {sudo:?}"
    );

    // Under /tmp, not TMPDIR: `nobody` must be able to traverse the parents.
    let dir = tempfile::tempdir_in("/tmp").unwrap();
    let run = dir.path().join("run");
    let calls = Arc::new(AtomicUsize::new(0));
    let task = serve(primary(instance::claim(&run).unwrap()), calls.clone());

    // claim made `run` 0700 and the socket 0600. Open both (and the temp
    // folder above) to everyone, in this test only.
    let sock = run.join("api.sock");
    chmod(dir.path(), 0o755);
    chmod(&run, 0o777);
    chmod(&sock, 0o666);

    // The probe is this test binary, copied where `nobody` can run it.
    let bin = tempfile::tempdir_in("/tmp").unwrap();
    chmod(bin.path(), 0o755);
    let exe = bin.path().join("probe");
    std::fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
    chmod(&exe, 0o755);

    let mut probe = Command::new("sudo");
    probe
        .current_dir(bin.path())
        .args(["-n", "-u", "nobody", "env"])
        .arg(format!("{PEER_SOCKET_ENV}={}", sock.display()))
        .arg(&exe)
        .args(["--exact", "peer_probe", "--ignored", "--nocapture"]);
    let output = tokio::task::spawn_blocking(move || probe.output())
        .await
        .unwrap()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "the probe failed: {stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let verdict = stdout
        .lines()
        .find_map(|line| line.strip_prefix(VERDICT))
        .unwrap_or_else(|| panic!("the probe printed no verdict: {stdout}"));
    assert_eq!(verdict, "closed without an answer");
    assert_eq!(
        calls.load(Ordering::SeqCst),
        0,
        "no request reached the handler"
    );

    // The owner is still answered.
    assert_eq!(
        instance::request(&run, &Request::Status).await.unwrap(),
        status()
    );
    stop(task).await;
}

/// The other user's side of `m1_second_os_user_is_refused`, which runs it
/// with `CAMILLA_PEER_TEST_SOCKET` set. It connects, sends a `Status`
/// request and prints what it got. A raw client on purpose:
/// `instance::request` would refuse another user's server before sending.
#[cfg(target_os = "linux")]
#[ignore = "run by m1_second_os_user_is_refused as another OS user"]
#[test]
fn peer_probe() {
    use std::io::{Read, Write};
    let Some(sock) = std::env::var_os(PEER_SOCKET_ENV) else {
        println!(
            "peer_probe: {PEER_SOCKET_ENV} is unset; only m1_second_os_user_is_refused runs it"
        );
        return;
    };
    let verdict = match std::os::unix::net::UnixStream::connect(&sock) {
        Err(e) => format!("could not connect: {e}"),
        Ok(mut stream) => {
            stream
                .set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            let _ = stream.write_all(b"{\"op\":\"status\"}\n");
            let mut answer = Vec::new();
            match stream.read_to_end(&mut answer) {
                Ok(0) => "closed without an answer".to_owned(),
                Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => {
                    "closed without an answer".to_owned()
                }
                Ok(_) => format!("answered: {}", String::from_utf8_lossy(&answer)),
                Err(e) => format!("read failed: {e}"),
            }
        }
    };
    println!("{VERDICT}{verdict}");
}
