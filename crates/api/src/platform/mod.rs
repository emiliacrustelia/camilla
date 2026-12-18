//! The OS-specific parts of the editor service (phase 14 task 2, plan
//! decisions C and N; 04 M1, M2; T13.1, T13.2; 01 §1.1): process hardening,
//! the shared-file-system check, and the local endpoint of the single-instance
//! channel (a unix socket, or a Windows named pipe).
//!
//! `unsafe` lives only in the `unix` and `windows` submodules, each block as
//! small as possible with a `// SAFETY:` comment. The line protocol on top of
//! the endpoint is written once, in `crate::instance`.

use std::io;
use std::path::Path;

#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as imp;
#[cfg(unix)]
pub(crate) use unix::{Listener, ServerStream, bind, connect, current_uid, prepare};

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as imp;
#[cfg(windows)]
pub(crate) use windows::{Listener, ServerStream, bind, connect, prepare};

/// What [`harden_process`] turned off (04 M2), for `camilla doctor`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Hardened {
    /// Linux: the process is not dumpable (`PR_SET_DUMPABLE` 0), so other
    /// processes of the same user can't `ptrace` it or read its memory
    /// through `/proc`.
    pub dumpable_off: bool,
    /// Unix: `RLIMIT_CORE` is 0 (soft and hard), so a crash writes no core
    /// file with secrets in it.
    pub core_dumps_off: bool,
}

/// Turns off what would let a crash or a same-user process read secrets
/// from memory (04 M2; `security-editor-service.md`, "Process").
///
/// - Linux: `prctl(PR_SET_DUMPABLE, 0)`.
/// - Unix: `setrlimit(RLIMIT_CORE, 0/0)`. The hard limit is lowered too, so
///   the process can't raise it again.
/// - Windows: nothing yet; it returns both flags `false`.
///
/// Process-wide. Returns what it did, for `camilla doctor`.
pub fn harden_process() -> io::Result<Hardened> {
    imp::harden_process()
}

/// How much privilege this process has (04 M2, least privilege; phase 14
/// decision 6). camilla never needs to run as root or administrator, and a
/// run that does makes files a later ordinary run can't use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Privilege {
    /// An ordinary user: neither root nor elevated.
    Normal,
    /// Elevated by choice, with an ordinary way to run at hand: root through
    /// `sudo`, `doas`, `pkexec` or a setuid binary on unix; on Windows "Run as administrator" or an
    /// administrator terminal (a full token linked to a limited one).
    ElevatedByChoice,
    /// Elevated with no ordinary way to run: logged in as root on unix (a
    /// container, say); on Windows an administrator with UAC turned off, or
    /// the built-in Administrator account.
    Elevated,
}

/// This process's [`Privilege`].
///
/// - Unix: the effective user is root. A real user that isn't root (a
///   setuid binary), or `SUDO_USER`, `SUDO_UID`, `DOAS_USER` or
///   `PKEXEC_UID` set, means it came through `sudo`, `doas` or `pkexec`.
/// - Windows: the token's `TokenElevation`, then `TokenElevationType`
///   (`Full` means a linked limited token exists, so the user chose to
///   elevate).
pub fn privilege() -> io::Result<Privilege> {
    imp::privilege()
}

/// Whether `path` is on a file system where `flock` and file watching aren't
/// reliable (phase 14 decision N, the approved PROPOSAL of a `doctor`
/// warning; container evaluation issue 6). Returns its kind, or `None` for a
/// local one.
///
/// - macOS (`statfs` `f_fstypename`): `"nfs"`, `"smb"` (smbfs), `"fuse"`
///   (osxfuse, macfuse, fuse*) and `"webdav"`.
/// - Linux (`statfs` `f_type`): `"nfs"`, `"smb"` (SMB, CIFS, SMB2), `"fuse"`
///   (virtiofs included) and `"9p"`.
/// - Windows: `"network"` when the volume's drive type is `DRIVE_REMOTE`.
/// - Other unix: always `None`.
///
/// An error means `path` couldn't be examined (it doesn't exist, say).
pub fn shared_filesystem(path: &Path) -> io::Result<Option<&'static str>> {
    imp::shared_filesystem(path)
}

/// Makes the folder `path` private to the current OS user, creating it and
/// its missing parents if needed (04 M1, M2; T5.5). A symbolic link (on
/// Windows, any reparse point: a link, junction, cloud-sync placeholder, or
/// compressed or deduplicated file) is refused.
///
/// - Unix: mode 0700, set through a handle opened with `O_NOFOLLOW`. A folder
///   that another OS user owns is refused.
/// - Windows: everything after creation goes through one handle to the
///   folder itself, opened without following reparse points and without
///   `FILE_SHARE_DELETE`. The current user becomes the owner, and the folder
///   gets a protected DACL (inherited entries removed) with one entry: full
///   access for the current user, inherited by the files and folders created
///   in it and propagated to those already there. A folder owned by anyone
///   but the current user is refused; so is one owned by
///   BUILTIN\Administrators, unless they are the process token's default
///   owner (an elevated run). A folder that is already private is left as it
///   is. Before a folder first becomes private, its whole tree must pass
///   the checks of [`check_private_tree`], with the strict owner rule above,
///   so propagation never runs over a link or an entry another account
///   made; after propagation, the whole tree is
///   checked again, reading every entry. If that second walk fails, the
///   folder itself is private, and the error names the entry. A drive that
///   can't keep permissions (FAT, exFAT) is an error that asks for NTFS.
pub fn make_private_dir(path: &Path) -> io::Result<()> {
    imp::make_private_dir(path)
}

/// Checks the entries inside the private folder `dir`: the direct entries,
/// or with `deep` the whole tree (04 M1, M2; T5.5). The folder's own
/// permissions don't cover an entry that another account made before the
/// folder became private, or changed or moved in since: propagation keeps an
/// entry's owner and explicit entries, doesn't enter a folder with a
/// protected DACL, and a same-volume move keeps the entry's old DACL. With
/// bypass traverse checking (on by default), another account can open such
/// an entry by its full path.
///
/// Pass a canonical path (on Windows the verbatim `\\?\` form that
/// `fs::canonicalize` gives), so no link among its parent folders redirects
/// the walk.
///
/// - Unix: `Ok(())`, checking nothing; a 0700 folder already keeps other
///   users from reaching anything inside it.
/// - Windows: each entry is opened without following reparse points, only to
///   read its attributes and security. It is refused if:
///   - it is a reparse point: a link, junction, cloud-sync placeholder, or
///     compressed (WOF) or deduplicated file;
///   - its owner is neither the current user nor BUILTIN\Administrators
///     (phase 14 decision 6, option b: an elevated run, editor or git
///     leaves entries Administrators own). [`make_private_dir`]'s walks,
///     the folder itself and the pipe accept Administrators only when they
///     are the process token's default owner, as in an elevated run;
///   - its DACL is null (every account allowed everything);
///   - any entry of its DACL, inherited ones included, is an allow for an
///     account other than the current user, LocalSystem (S-1-5-18) or
///     BUILTIN\Administrators (S-1-5-32-544), or of a type that isn't a
///     plain allow or deny (an object or callback entry, say). Deny entries
///     are fine;
///   - it can't be opened to read its permissions.
///
///   A refused folder isn't looked into. An allow entry for
///   BUILTIN\Administrators is always accepted, since an administrator can
///   reach any file anyway and the entry gives them nothing new.
///
/// `deep: false` is cheap enough for every start. Before [`make_private_dir`]
/// first makes a folder private it walks the whole tree the same way, except
/// that on an unprotected DACL it reads only the explicit entries, since
/// propagation is about to replace the inherited ones; below a folder with a
/// protected DACL, which propagation doesn't enter, it reads every entry.
/// After propagation it walks the whole tree again, reading every entry.
/// The error names the entry and says another account made or changed it.
pub fn check_private_tree(dir: &Path, deep: bool) -> io::Result<()> {
    imp::check_private_tree(dir, deep)
}

/// Whether the folder `path` names is private to the current OS user, for
/// `camilla doctor` (04 M1, T5.5). A link is followed.
///
/// - Unix: owned by the current user, with no group or other permission
///   bits.
/// - Windows: owned by the current user, with a protected DACL whose only
///   entry gives the current user full access, inherited by the files and
///   folders made inside.
///
/// `false` for a file. An error means `path` couldn't be examined.
pub fn dir_is_private(path: &Path) -> io::Result<bool> {
    imp::dir_is_private(path)
}

/// The error for a symbolic link where a private folder must be. (Windows
/// has its own, which names junctions too.)
#[cfg(unix)]
fn symlink_refused(path: &Path) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        format!(
            "{} is a symbolic link; camilla needs a real folder there",
            path.display()
        ),
    )
}

/// An accepted local connection (04 M1, T13.2).
#[derive(Debug)]
pub(crate) struct Incoming {
    pub(crate) stream: ServerStream,
    /// The peer's uid when it isn't the current OS user's. Always `None` on
    /// Windows, where the pipe's DACL admits only the current user.
    pub(crate) stranger: Option<u32>,
}

/// The Windows pipe name for a canonical run folder: `\\.\pipe\camilla-`
/// plus the first 16 hex digits of the SHA-256 of `canonical_path` (on
/// Windows, the path's UTF-16 code units, little-endian), so each data folder
/// has its own pipe (phase 14 decision C).
#[cfg(any(windows, test))]
fn pipe_name_for(canonical_path: &[u8]) -> String {
    use sha2::{Digest, Sha256};

    let digest = Sha256::digest(canonical_path);
    let hex: String = digest[..8].iter().map(|b| format!("{b:02x}")).collect();
    format!(r"\\.\pipe\camilla-{hex}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn c_pipe_name_is_per_folder_and_fixed_length() {
        let a = pipe_name_for(b"C:\\Users\\a\\camilla\\run");
        let b = pipe_name_for(b"C:\\Users\\b\\camilla\\run");
        assert_ne!(a, b);
        assert_eq!(a, pipe_name_for(b"C:\\Users\\a\\camilla\\run"));
        let hex = a.strip_prefix(r"\\.\pipe\camilla-").unwrap();
        assert_eq!(hex.len(), 16);
        assert!(hex.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')));
        // SHA-256 of the empty input starts e3b0c44298fc1c14.
        assert_eq!(pipe_name_for(b""), r"\\.\pipe\camilla-e3b0c44298fc1c14");
    }
}
