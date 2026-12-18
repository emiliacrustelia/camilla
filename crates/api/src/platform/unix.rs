//! Unix: the owner-only run folder and socket with a peer-uid check (04 M1,
//! T13.1, T13.2), process hardening (04 M2) and the shared-file-system check
//! (phase 14 decision N).

// `geteuid`, `prctl`, `setrlimit` and `statfs` are C calls with no safe std
// wrapper. Each block is minimal and has a `// SAFETY:` comment
// (.claude/rules/rust.md).
#![allow(unsafe_code)]

use std::fs::{self, DirBuilder, Permissions};
use std::io;
use std::mem::offset_of;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use tokio::net::{UnixListener, UnixStream};

use super::{Hardened, Incoming};

pub(crate) type ServerStream = UnixStream;

/// The socket's file name in the run folder.
const SOCKET: &str = "api.sock";

/// Bytes in `sockaddr_un.sun_path`: 104 on macOS, 108 on Linux. A socket
/// path needs one more than its length, for the NUL.
const SUN_PATH_LEN: usize =
    size_of::<libc::sockaddr_un>() - offset_of!(libc::sockaddr_un, sun_path);

/// See [`super::privilege`]. A real uid that isn't root (a setuid-root
/// binary) can't be forged; the environment variables are a steer only, as
/// only root can clear them.
pub(crate) fn privilege() -> io::Result<super::Privilege> {
    if current_uid() != 0 {
        return Ok(super::Privilege::Normal);
    }
    // SAFETY: getuid takes no arguments, reads no memory of ours and cannot
    // fail (POSIX).
    let real = unsafe { libc::getuid() };
    let by_choice = real != 0
        || ["SUDO_USER", "SUDO_UID", "DOAS_USER", "PKEXEC_UID"]
            .iter()
            .any(|k| std::env::var_os(k).is_some());
    Ok(if by_choice {
        super::Privilege::ElevatedByChoice
    } else {
        super::Privilege::Elevated
    })
}

/// The effective uid, for `camilla doctor`'s ownership check.
pub(crate) fn current_uid() -> libc::uid_t {
    // SAFETY: geteuid takes no arguments, reads no memory of ours and cannot
    // fail (POSIX).
    unsafe { libc::geteuid() }
}

/// `<run>/api.sock`, or a clear error when it's too long for `sun_path`. A
/// socket path is never truncated: a truncated one would name another file.
fn socket_path(run: &Path) -> io::Result<PathBuf> {
    let path = run.join(SOCKET);
    let len = path.as_os_str().len();
    if len >= SUN_PATH_LEN {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "the data folder path is too long for the local socket: {} is {len} bytes, \
                 and this OS allows at most {}; use a data folder with a shorter path",
                path.display(),
                SUN_PATH_LEN - 1,
            ),
        ));
    }
    Ok(path)
}

/// Checks that the socket path fits, then makes `run` private (04 M1, T5.5).
pub(crate) fn prepare(run: &Path) -> io::Result<()> {
    socket_path(run)?;
    make_private_dir(run)
}

/// Creates `path` (and missing parents) with mode 0700, or tightens an
/// existing folder to 0700. Refuses a symbolic link and a folder that another
/// OS user owns (04 M1, T5.5).
///
/// The checks and the `chmod` go through one handle opened with
/// `O_NOFOLLOW | O_DIRECTORY`, so the folder can't be swapped for a link
/// between them.
pub(crate) fn make_private_dir(path: &Path) -> io::Result<()> {
    if fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(super::symlink_refused(path));
    }
    DirBuilder::new().recursive(true).mode(0o700).create(path)?;
    let dir = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY)
        .open(path)
        .map_err(|e| {
            if e.raw_os_error() == Some(libc::ELOOP) {
                super::symlink_refused(path)
            } else {
                e
            }
        })?;
    let meta = dir.metadata()?;
    if meta.uid() != current_uid() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("the folder {} belongs to another OS user", path.display()),
        ));
    }
    if meta.mode() & 0o777 != 0o700 {
        dir.set_permissions(Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Whether the folder `path` names (a link is followed) is owned by the
/// current OS user and has no group or other permission bits.
pub(crate) fn dir_is_private(path: &Path) -> io::Result<bool> {
    let meta = fs::metadata(path)?;
    Ok(meta.is_dir() && meta.uid() == current_uid() && meta.mode() & 0o077 == 0)
}

/// Nothing to check: a 0700 folder keeps other users from reaching anything
/// inside it, whoever made it (T5.5).
pub(crate) fn check_private_tree(_dir: &Path, _deep: bool) -> io::Result<()> {
    Ok(())
}

/// The listening socket. Dropping it removes the socket file.
#[derive(Debug)]
pub(crate) struct Listener {
    listener: UnixListener,
    path: PathBuf,
}

/// Binds `<run>/api.sock` with mode 0600. Call it only while holding the
/// instance lock: it removes a socket file left by an instance that exited
/// without cleaning up (T13.1).
pub(crate) fn bind(run: &Path) -> io::Result<Listener> {
    let path = socket_path(run)?;
    match fs::remove_file(&path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let listener = UnixListener::bind(&path)?;
    let listener = Listener { listener, path };
    // The run folder is 0700 already, so no other user saw the socket before
    // this (M1).
    fs::set_permissions(&listener.path, Permissions::from_mode(0o600))?;
    Ok(listener)
}

impl Listener {
    /// Accepts one client and reads its uid from the kernel (`SO_PEERCRED`
    /// on Linux, `getpeereid` on macOS), so a stranger is caught whatever the
    /// file modes are (04 M1, T13.2).
    pub(crate) async fn accept(&mut self) -> io::Result<Incoming> {
        let (stream, _) = self.listener.accept().await?;
        let uid = stream.peer_cred()?.uid();
        Ok(Incoming {
            stranger: (uid != current_uid()).then_some(uid),
            stream,
        })
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        // `Primary` drops its listener before its lock, so no other instance
        // can have bound this path yet: the file is still ours.
        let _ = fs::remove_file(&self.path);
    }
}

/// Connects to `<run>/api.sock` and checks that the server runs as the
/// current OS user (04 M1). The 0700 run folder already ensures that; the
/// check costs one system call.
pub(crate) async fn connect(run: &Path) -> io::Result<UnixStream> {
    let stream = UnixStream::connect(socket_path(run)?).await?;
    if stream.peer_cred()?.uid() != current_uid() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the local socket belongs to another OS user",
        ));
    }
    Ok(stream)
}

pub(crate) fn harden_process() -> io::Result<Hardened> {
    let dumpable_off = set_undumpable()?;
    let no_core = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: `no_core` is an initialised rlimit that outlives the call, and
    // setrlimit only reads it.
    if unsafe { libc::setrlimit(libc::RLIMIT_CORE, &no_core) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(Hardened {
        dumpable_off,
        core_dumps_off: true,
    })
}

#[cfg(target_os = "linux")]
fn set_undumpable() -> io::Result<bool> {
    let zero: libc::c_ulong = 0;
    // SAFETY: PR_SET_DUMPABLE takes integer arguments only (no pointers), so
    // prctl touches no memory of ours.
    if unsafe { libc::prctl(libc::PR_SET_DUMPABLE, zero, zero, zero, zero) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(true)
}

#[cfg(not(target_os = "linux"))]
fn set_undumpable() -> io::Result<bool> {
    Ok(false)
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn statfs(path: &Path) -> io::Result<libc::statfs> {
    use std::ffi::CString;
    use std::mem::MaybeUninit;
    use std::os::unix::ffi::OsStrExt;

    let c_path = CString::new(path.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "the path contains a NUL byte"))?;
    // SAFETY: `c_path` is NUL-terminated and `stats` has room for one
    // `statfs`, which the call only writes. It is read (`assume_init`) only
    // after the call reports success, which means it filled it.
    let stats = unsafe {
        let mut stats = MaybeUninit::<libc::statfs>::uninit();
        if libc::statfs(c_path.as_ptr(), stats.as_mut_ptr()) != 0 {
            return Err(io::Error::last_os_error());
        }
        stats.assume_init()
    };
    Ok(stats)
}

#[cfg(target_os = "linux")]
pub(crate) fn shared_filesystem(path: &Path) -> io::Result<Option<&'static str>> {
    // `f_type`'s width and sign vary by architecture; the magic numbers are
    // 32 bits.
    #[allow(clippy::unnecessary_cast)]
    let magic = statfs(path)?.f_type as u32;
    Ok(kind_from_magic(magic))
}

/// Linux `statfs` magic numbers (`linux/magic.h`, fs/smb).
#[cfg(target_os = "linux")]
fn kind_from_magic(magic: u32) -> Option<&'static str> {
    const NFS: u32 = 0x6969;
    const SMB: u32 = 0x517B;
    const CIFS: u32 = 0xFF53_4D42;
    const SMB2: u32 = 0xFE53_4D42;
    const FUSE: u32 = 0x6573_5546;
    const V9FS: u32 = 0x0102_1997;
    match magic {
        NFS => Some("nfs"),
        SMB | CIFS | SMB2 => Some("smb"),
        FUSE => Some("fuse"),
        V9FS => Some("9p"),
        _ => None,
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn shared_filesystem(path: &Path) -> io::Result<Option<&'static str>> {
    let stats = statfs(path)?;
    let name: Vec<u8> = stats
        .f_fstypename
        .iter()
        .take_while(|&&c| c != 0)
        .map(|&c| c as u8)
        .collect();
    Ok(kind_from_fstypename(&String::from_utf8_lossy(&name)))
}

/// macOS `f_fstypename` values.
#[cfg(target_os = "macos")]
fn kind_from_fstypename(name: &str) -> Option<&'static str> {
    match name {
        "nfs" => Some("nfs"),
        "smbfs" => Some("smb"),
        "webdav" => Some("webdav"),
        n if n.starts_with("osxfuse") || n.starts_with("macfuse") || n.starts_with("fuse") => {
            Some("fuse")
        }
        _ => None,
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub(crate) fn shared_filesystem(path: &Path) -> io::Result<Option<&'static str>> {
    fs::metadata(path)?;
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    // `harden_process` is process-wide, and it runs here in the unit-test
    // process. That is harmless: it only stops core files and stops *other*
    // processes from tracing this one or reading its `/proc` memory. The
    // process still reads its own `/proc/self`, and no test in this binary
    // relies on a core dump or on being traced. Child processes start
    // dumpable again at `execve`.
    #[test]
    fn m2_harden_process_turns_off_core_dumps() {
        let hardened = harden_process().unwrap();
        assert!(hardened.core_dumps_off);
        assert_eq!(hardened.dumpable_off, cfg!(target_os = "linux"));
        let mut limit = libc::rlimit {
            rlim_cur: 1,
            rlim_max: 1,
        };
        // SAFETY: `limit` is a valid rlimit that getrlimit overwrites.
        assert_eq!(unsafe { libc::getrlimit(libc::RLIMIT_CORE, &mut limit) }, 0);
        assert_eq!((limit.rlim_cur, limit.rlim_max), (0, 0));
        // A second call still succeeds: lowering 0 to 0 is allowed.
        assert_eq!(harden_process().unwrap(), hardened);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn m2_harden_process_makes_the_process_undumpable() {
        harden_process().unwrap();
        let zero: libc::c_ulong = 0;
        // SAFETY: PR_GET_DUMPABLE takes no pointers and returns the flag.
        let dumpable = unsafe { libc::prctl(libc::PR_GET_DUMPABLE, zero, zero, zero, zero) };
        assert_eq!(dumpable, 0);
    }

    #[test]
    fn t13_1_socket_path_limit_matches_the_os() {
        let expected = if cfg!(target_os = "linux") { 108 } else { 104 };
        if cfg!(any(target_os = "linux", target_os = "macos")) {
            assert_eq!(SUN_PATH_LEN, expected);
        }
        let fits = PathBuf::from("/").join("r".repeat(SUN_PATH_LEN - 2 - 1 - SOCKET.len()));
        assert_eq!(
            socket_path(&fits).unwrap().as_os_str().len(),
            SUN_PATH_LEN - 1
        );
        let over = PathBuf::from("/").join("r".repeat(SUN_PATH_LEN - 2 - SOCKET.len()));
        let err = socket_path(&over).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        assert!(
            err.to_string().contains("too long for the local socket"),
            "{err}"
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn n_linux_magic_numbers_name_shared_file_systems() {
        assert_eq!(kind_from_magic(0x6969), Some("nfs"));
        assert_eq!(kind_from_magic(0xFF53_4D42), Some("smb"));
        assert_eq!(kind_from_magic(0xFE53_4D42), Some("smb"));
        assert_eq!(kind_from_magic(0x517B), Some("smb"));
        assert_eq!(kind_from_magic(0x6573_5546), Some("fuse"));
        assert_eq!(kind_from_magic(0x0102_1997), Some("9p"));
        assert_eq!(kind_from_magic(0xEF53), None); // ext4
        assert_eq!(kind_from_magic(0x0102_1994), None); // tmpfs
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn n_macos_type_names_name_shared_file_systems() {
        assert_eq!(kind_from_fstypename("nfs"), Some("nfs"));
        assert_eq!(kind_from_fstypename("smbfs"), Some("smb"));
        assert_eq!(kind_from_fstypename("webdav"), Some("webdav"));
        assert_eq!(kind_from_fstypename("osxfuse"), Some("fuse"));
        assert_eq!(kind_from_fstypename("macfuse"), Some("fuse"));
        assert_eq!(kind_from_fstypename("fusefs"), Some("fuse"));
        assert_eq!(kind_from_fstypename("apfs"), None);
        assert_eq!(kind_from_fstypename("hfs"), None);
    }
}
