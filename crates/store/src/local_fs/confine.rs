//! Path confinement below the data folder (04 M8, T4.2, T5.3; D3, D4).
//!
//! Every operation walks the key's components from the (canonical) data
//! folder down, one directory listing at a time:
//!
//! - a symlink, junction or other reparse point anywhere is refused
//!   ([`Error::Symlink`]); nothing is ever followed;
//! - a name exists only if the listing holds exactly that name, so a
//!   case-insensitive or normalization-insensitive file system can't map a
//!   key onto a differently spelled file;
//! - names that fold to the same string ([`model::fold`]) collide: a new
//!   name may not collide with any sibling, and an existing name that sorts
//!   after a colliding sibling is refused, as `scan` refuses it;
//! - missing folders are created one level at a time, mode 0700 (T5.5);
//! - the last component is opened with `O_NOFOLLOW` (unix) or as a reparse
//!   point and checked (Windows).
//!
//! A local process with the author's rights could still swap a component
//! between check and use; D4 accepts that (SEC5).

use std::ffi::OsString;
use std::fs::{self, File, Metadata};
use std::io;
use std::path::{Path, PathBuf};

use crate::error::{Error, Result};
use crate::key::Key;

/// What a directory entry is, links not followed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    /// A symlink, junction or other reparse point.
    Link,
    /// A folder.
    Dir,
    /// A regular file.
    File,
    /// A device, pipe or socket.
    Other,
}

/// Classifies metadata read without following links.
pub(super) fn kind(meta: &Metadata) -> Kind {
    if is_link(meta) {
        Kind::Link
    } else if meta.is_dir() {
        Kind::Dir
    } else if meta.is_file() {
        Kind::File
    } else {
        Kind::Other
    }
}

/// Whether metadata (not followed) describes a link (D4).
#[cfg(not(windows))]
pub(super) fn is_link(meta: &Metadata) -> bool {
    meta.file_type().is_symlink()
}

/// Whether metadata (not followed) describes a symlink, junction or any
/// other reparse point (D4).
#[cfg(windows)]
pub(super) fn is_link(meta: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    /// `FILE_ATTRIBUTE_REPARSE_POINT` (winnt.h).
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;
    meta.file_type().is_symlink() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

/// How a walk treats missing names and case-fold twins.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    /// `get`, `head`, `list`, `watch`: a missing name means absent; an
    /// existing name with an earlier twin is refused (as `scan` does).
    Read,
    /// `put`: as `Read` for existing names; a missing name with any twin is
    /// refused; missing folders are created if `create_dirs`.
    Write {
        /// Create missing folders (mode 0700).
        create_dirs: bool,
    },
    /// `delete`: exact names only; twins don't matter, since removing the
    /// exact entry can't touch another one.
    Delete,
}

/// One name looked up in a folder's listing.
pub(super) struct Lookup {
    /// Metadata (not followed) of the entry with exactly this name.
    pub(super) exact: Option<Metadata>,
    /// A different name with the same fold that sorts before this one.
    pub(super) earlier_twin: Option<OsString>,
    /// Any different name with the same fold, or, when the listing has
    /// neither, `name` itself if the file system still resolves it (an
    /// alias, see [`lookup`]).
    pub(super) twin: Option<OsString>,
}

/// Looks `name` up in `dir`'s listing (exact bytes, plus fold twins).
///
/// If the listing doesn't hold `name` but the file system still resolves it,
/// another entry answers to it: a case-insensitive or
/// normalization-insensitive match `fold` doesn't model, or an NTFS 8.3
/// alias such as `LONGFI~1.MD`. That counts as a twin (04 M8, T5.3, D4), so
/// writes refuse it and reads still see the name as absent.
pub(super) fn lookup(dir: &Path, name: &str) -> io::Result<Lookup> {
    let folded = model::fold(name);
    let mut found = false;
    let mut earlier_twin = None;
    let mut twin = None;
    for entry in fs::read_dir(dir)? {
        let entry_name = entry?.file_name();
        if entry_name == name {
            found = true;
            continue;
        }
        if model::fold(&entry_name.to_string_lossy()) == folded {
            if earlier_twin.is_none() && entry_name.as_encoded_bytes() < name.as_bytes() {
                earlier_twin = Some(entry_name.clone());
            }
            twin.get_or_insert(entry_name);
        }
    }
    let resolved = match fs::symlink_metadata(dir.join(name)) {
        Ok(meta) => Some(meta),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    let exact = if found {
        resolved
    } else {
        twin = twin_for_missing(twin, resolved.is_some(), name);
        None
    };
    Ok(Lookup {
        exact,
        earlier_twin,
        twin,
    })
}

/// The twin to report for a name the listing doesn't hold: a fold twin if
/// there is one, else the name itself when the file system still resolves it.
/// That second case is an alias `fold` can't see, such as an NTFS 8.3 short
/// name (`LONGFI~1.md`) or a file system's own case rules (04 M8, D4).
fn twin_for_missing(fold_twin: Option<OsString>, resolves: bool, name: &str) -> Option<OsString> {
    fold_twin.or_else(|| resolves.then(|| OsString::from(name)))
}

/// The colliding twin that refuses this lookup under `mode`, if any.
fn refusing_twin(found: &Lookup, mode: Mode) -> Option<&OsString> {
    match (mode, &found.exact) {
        (Mode::Delete, _) => None,
        (Mode::Read | Mode::Write { .. }, Some(_)) => found.earlier_twin.as_ref(),
        (Mode::Read, None) => None,
        (Mode::Write { .. }, None) => found.twin.as_ref(),
    }
}

fn collision(key: &Key, parents: &[&str], twin: &OsString) -> Error {
    let mut existing = parents.join("/");
    if !existing.is_empty() {
        existing.push('/');
    }
    existing.push_str(&twin.to_string_lossy());
    Error::CaseCollision {
        key: key.clone(),
        existing,
    }
}

/// Walks `dirs` (the leading segments of `key`) below `root`, checking
/// every component. `Ok(None)` if one is missing and `mode` doesn't create.
pub(super) fn walk_dirs(
    root: &Path,
    key: &Key,
    dirs: &[&str],
    mode: Mode,
) -> Result<Option<PathBuf>> {
    let mut dir = root.to_path_buf();
    for (i, name) in dirs.iter().enumerate() {
        let found = lookup(&dir, name).map_err(|e| Error::io(key, e))?;
        if found.exact.as_ref().is_some_and(is_link) {
            return Err(Error::Symlink { key: key.clone() });
        }
        if let Some(twin) = refusing_twin(&found, mode) {
            return Err(collision(key, &dirs[..i], twin));
        }
        match &found.exact {
            Some(meta) if meta.is_dir() => {}
            Some(_) => return Err(Error::NotADirectory { key: key.clone() }),
            None if mode == (Mode::Write { create_dirs: true }) => {
                make_dir(&dir, name, key, &dirs[..i])?;
            }
            None => return Ok(None),
        }
        dir.push(name);
    }
    Ok(Some(dir))
}

/// Creates the folder `name` in `dir` (0700). If something already exists
/// there (another process won the race, or the file system mapped `name`
/// onto another entry), it is accepted only if the listing holds exactly
/// `name` as a real folder (04 M8, D4).
fn make_dir(dir: &Path, name: &str, key: &Key, parents: &[&str]) -> Result<()> {
    match create_dir(&dir.join(name)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            let found = lookup(dir, name).map_err(|e| Error::io(key, e))?;
            match found.exact.as_ref().map(kind) {
                Some(Kind::Dir) => Ok(()),
                Some(Kind::Link) => Err(Error::Symlink { key: key.clone() }),
                Some(Kind::File | Kind::Other) => Err(Error::NotADirectory { key: key.clone() }),
                None => {
                    let alias = OsString::from(name);
                    Err(collision(
                        key,
                        parents,
                        found.twin.as_ref().unwrap_or(&alias),
                    ))
                }
            }
        }
        Err(e) => Err(Error::io(key, e)),
    }
}

/// An object key resolved to its folder and file path.
#[derive(Debug)]
pub(super) struct Resolved {
    /// The folder holding the file.
    pub(super) dir: PathBuf,
    /// The file.
    pub(super) path: PathBuf,
    /// Whether a regular file exists there under exactly this name.
    pub(super) exists: bool,
}

/// Resolves an object key (not a namespace root) below `root`.
/// `Ok(None)` if a parent folder is missing and `mode` doesn't create it.
pub(super) fn resolve_file(root: &Path, key: &Key, mode: Mode) -> Result<Option<Resolved>> {
    let segments: Vec<&str> = key.segments().collect();
    if segments.len() < 2 {
        return Err(Error::NamespaceRoot { key: key.clone() });
    }
    resolve_segments(root, key, &segments, mode)
}

/// Resolves the file `segments` (a key's segments, or the ones below a
/// folder that stands for the namespace) below `root`, with the checks of
/// [`resolve_file`].
pub(super) fn resolve_segments(
    root: &Path,
    key: &Key,
    segments: &[&str],
    mode: Mode,
) -> Result<Option<Resolved>> {
    let Some((name, dirs)) = segments.split_last() else {
        return Err(Error::NamespaceRoot { key: key.clone() });
    };
    let Some(dir) = walk_dirs(root, key, dirs, mode)? else {
        return Ok(None);
    };
    let found = lookup(&dir, name).map_err(|e| Error::io(key, e))?;
    let path = dir.join(name);
    let exists = match found.exact.as_ref().map(kind) {
        Some(Kind::Link) => return Err(Error::Symlink { key: key.clone() }),
        Some(Kind::Dir | Kind::Other) => return Err(Error::NotAFile { key: key.clone() }),
        Some(Kind::File) => true,
        None => false,
    };
    if let Some(twin) = refusing_twin(&found, mode) {
        return Err(collision(key, dirs, twin));
    }
    Ok(Some(Resolved { dir, path, exists }))
}

/// Opens an existing regular file for reading without following a link in
/// its last component (D4). `Ok(None)` if it vanished.
pub(super) fn open_file(path: &Path, key: &Key) -> Result<Option<File>> {
    let file = match open_no_follow(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) if is_link_error(&e) => return Err(Error::Symlink { key: key.clone() }),
        Err(e) => return Err(Error::io(key, e)),
    };
    let meta = file.metadata().map_err(|e| Error::io(key, e))?;
    match kind(&meta) {
        Kind::File => Ok(Some(file)),
        Kind::Link => Err(Error::Symlink { key: key.clone() }),
        Kind::Dir | Kind::Other => Err(Error::NotAFile { key: key.clone() }),
    }
}

/// `O_NOFOLLOW`: a link as the last component fails with `ELOOP` (D4).
/// `O_NONBLOCK`: a pipe swapped in after the check can't block the open;
/// it has no effect on regular files.
#[cfg(unix)]
fn open_no_follow(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
}

#[cfg(unix)]
fn is_link_error(e: &io::Error) -> bool {
    e.raw_os_error() == Some(libc::ELOOP)
}

/// Opens the reparse point itself, never its target; [`open_file`] then
/// refuses it by its attributes (D4).
#[cfg(windows)]
fn open_no_follow(path: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    /// `FILE_FLAG_OPEN_REPARSE_POINT` (winbase.h).
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    fs::OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

#[cfg(windows)]
fn is_link_error(_: &io::Error) -> bool {
    false
}

#[cfg(not(any(unix, windows)))]
fn open_no_follow(path: &Path) -> io::Result<File> {
    File::open(path)
}

#[cfg(not(any(unix, windows)))]
fn is_link_error(_: &io::Error) -> bool {
    false
}

/// Creates one folder, mode 0700 on unix (T5.5).
pub(super) fn create_dir(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new().mode(0o700).create(path)
    }
    // No `mut` binding: on Windows it would be unused (clippy -D warnings).
    #[cfg(not(unix))]
    fs::DirBuilder::new().create(path)
}

/// Creates a new file, mode 0600 on unix; fails if anything exists there
/// (a link included).
pub(super) fn create_new_file(path: &Path) -> io::Result<File> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

/// Sets a folder to mode 0700 if it isn't already (T5.5).
#[cfg(unix)]
pub(super) fn tighten(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mode = fs::symlink_metadata(path)?.permissions().mode();
    if mode & 0o777 != 0o700 {
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Windows: the per-user `%LOCALAPPDATA%` already carries a user-only ACL.
#[cfg(not(unix))]
pub(super) fn tighten(_path: &Path) -> io::Result<()> {
    Ok(())
}

/// Flushes a folder's entries (a rename or link into it) to disk (D6).
#[cfg(unix)]
pub(super) fn sync_dir(dir: &Path) -> io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY)
        .open(dir)?
        .sync_all()
}

/// Windows can't flush a folder handle; NTFS journals the rename itself.
#[cfg(not(unix))]
pub(super) fn sync_dir(_dir: &Path) -> io::Result<()> {
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// The last line of defence when a link appears after the walk: the
    /// open itself refuses it (04 M8, D4).
    #[test]
    fn m8_open_refuses_a_final_symlink() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target.md");
        fs::write(&target, b"secret").unwrap();
        let link = dir.path().join("link.md");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let key = Key::parse("workspace/link.md").unwrap();
        assert!(matches!(open_file(&link, &key), Err(Error::Symlink { .. })));
        assert!(open_file(&target, &key).unwrap().is_some());
        assert!(open_file(&dir.path().join("none"), &key).unwrap().is_none());
    }

    #[test]
    fn m8_open_refuses_folders() {
        let dir = tempfile::tempdir().unwrap();
        let key = Key::parse("workspace/x").unwrap();
        assert!(matches!(
            open_file(dir.path(), &key),
            Err(Error::NotAFile { .. })
        ));
    }

    #[test]
    fn m8_lookup_finds_exact_names_and_fold_twins() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("Blog.md"), b"x").unwrap();
        let found = lookup(dir.path(), "blog.md").unwrap();
        // Exact only if the listing holds these bytes, on every file system.
        assert!(found.exact.is_none());
        assert_eq!(found.twin.as_deref(), Some(std::ffi::OsStr::new("Blog.md")));
        assert_eq!(
            found.earlier_twin.as_deref(),
            Some(std::ffi::OsStr::new("Blog.md"))
        );
        let found = lookup(dir.path(), "Blog.md").unwrap();
        assert!(found.exact.is_some());
        assert!(found.twin.is_none());
    }

    /// The alias rule on its own: a name the listing lacks but the file
    /// system resolves, with no fold twin, is reported as a twin itself
    /// (04 M8, D4). This is the NTFS 8.3 case, which `fold` can't see.
    #[test]
    fn m8_alias_without_a_fold_twin_is_a_twin() {
        let twin = OsString::from("Blog.md");
        assert_eq!(
            twin_for_missing(None, true, "LONGFI~1.md"),
            Some(OsString::from("LONGFI~1.md"))
        );
        assert_eq!(twin_for_missing(None, false, "x.md"), None);
        assert_eq!(
            twin_for_missing(Some(twin.clone()), true, "blog.md"),
            Some(twin.clone())
        );
        assert_eq!(
            twin_for_missing(Some(twin.clone()), false, "blog.md"),
            Some(twin)
        );
    }

    /// A name the listing doesn't hold but the file system resolves is a
    /// twin (04 M8, T5.3, D4). Checked where the temp folder is
    /// case-insensitive (default APFS treats `ß` and `ẞ` alike); `fold` maps
    /// both to `ss` too, so this exercises the combined path, and
    /// `m8_alias_without_a_fold_twin_is_a_twin` covers the alias rule alone.
    #[test]
    fn m8_lookup_treats_file_system_aliases_as_twins() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("\u{df}.md"), b"x").unwrap();
        let alias = "\u{1e9e}.md";
        if !dir.path().join(alias).exists() {
            return; // case-sensitive file system
        }
        let found = lookup(dir.path(), alias).unwrap();
        assert!(found.exact.is_none());
        let twin = found.twin.clone().expect("the alias counts as a twin");
        if model::fold("\u{df}.md") != model::fold(alias) {
            assert_eq!(twin, alias, "reported as the alias itself");
        }
        // Writes refuse it; reads see the name as absent.
        assert!(refusing_twin(&found, Mode::Write { create_dirs: true }).is_some());
        assert!(refusing_twin(&found, Mode::Read).is_none());
    }

    /// `make_dir` accepts an existing name only if the listing holds it
    /// exactly as a real folder.
    #[test]
    fn m8_make_dir_refuses_an_alias_it_did_not_create() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("\u{df}")).unwrap();
        let key = Key::parse("workspace/\u{1e9e}/x.md").unwrap();
        let alias = "\u{1e9e}";
        let insensitive = dir.path().join(alias).exists();
        let result = make_dir(dir.path(), alias, &key, &["workspace"]);
        if insensitive {
            assert!(
                matches!(result, Err(Error::CaseCollision { .. })),
                "{result:?}"
            );
        } else {
            // Case-sensitive: the folder was simply created.
            result.unwrap();
        }
        // An exact existing folder is accepted; a file is not.
        make_dir(dir.path(), "\u{df}", &key, &["workspace"]).unwrap();
        fs::write(dir.path().join("file"), b"x").unwrap();
        assert!(matches!(
            make_dir(dir.path(), "file", &key, &["workspace"]),
            Err(Error::NotADirectory { .. })
        ));
    }
}
