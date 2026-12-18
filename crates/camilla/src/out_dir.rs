//! The `--out` folder (phase 13 decision H): empty, or marked as an
//! earlier build's output, and then replaced exactly.
//!
//! The new build is written into a sibling folder and swapped in with two
//! renames, so a failure while writing leaves the earlier build as it was
//! (phase 13 security review; 04 M8). Links are removed, never followed.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use engine::tree::Tree;

/// The marker that makes a folder `camilla build`'s to replace.
pub const MARKER: &str = ".camilla-build";
const MARKER_TEXT: &str = "camilla build output; replaced by every build\n";

/// Checks before building that `out` is missing, empty, or marked, and
/// that it neither holds nor sits inside any of `keep` (the workspace and
/// the data folder), so a mistaken `--out` is refused before anything runs.
pub fn check(out: &Path, keep: &[&Path]) -> Result<()> {
    let at = || format!("--out {}", out.display());
    match fs::symlink_metadata(out) {
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(e).with_context(at),
        Ok(m) if !m.is_dir() => bail!("--out {} isn't a folder", out.display()),
        Ok(_) => {
            if !is_ours(out)? {
                bail!(
                    "--out {} isn't empty and has no {MARKER}; give an empty folder or an \
                     earlier build's",
                    out.display()
                );
            }
        }
    }
    let resolved = resolve(out)?;
    for k in keep {
        // Resolved even when missing: the build creates the data folder
        // after this check.
        let k = resolve(k)?;
        if overlaps(&resolved, &k) {
            bail!(
                "--out {} overlaps {}; give a folder outside it",
                out.display(),
                k.display()
            );
        }
    }
    Ok(())
}

/// Replaces everything in `out` with the marker and `tree`'s files,
/// checking `out` against `keep` again first (see [`check`]).
pub fn replace(out: &Path, keep: &[&Path], tree: &Tree) -> Result<()> {
    check(out, keep)?;
    let out = resolve(out)?;
    let (Some(parent), Some(name)) = (out.parent(), out.file_name()) else {
        bail!("--out {} has no parent folder", out.display());
    };
    let name = name.to_string_lossy();
    let next = parent.join(format!(".{name}.camilla-next"));
    let old = parent.join(format!(".{name}.camilla-old"));
    clear(&next)?;
    clear(&old)?;
    if let Err(e) = write_into(&next, tree) {
        let _ = fs::remove_dir_all(&next);
        return Err(e);
    }
    let had_old = out.exists();
    if had_old && let Err(e) = fs::rename(&out, &old) {
        let _ = fs::remove_dir_all(&next);
        let hint = mount_hint(&e);
        return Err(e).with_context(|| format!("cannot move {} aside{hint}", out.display()));
    }
    if let Err(e) = fs::rename(&next, &out) {
        if had_old {
            let _ = fs::rename(&old, &out);
        }
        let hint = mount_hint(&e);
        return Err(e).with_context(|| format!("cannot move the build to {}{hint}", out.display()));
    }
    if had_old {
        // std's remove_dir_all removes links without following them.
        fs::remove_dir_all(&old).with_context(|| format!("cannot remove {}", old.display()))?;
    }
    Ok(())
}

/// What to add when a rename fails because `--out` is a mount point, such
/// as a container volume: the rename gives `EBUSY` or `EXDEV` (phase 14
/// decision N; container evaluation issue 14).
fn mount_hint(e: &std::io::Error) -> &'static str {
    match e.kind() {
        ErrorKind::ResourceBusy | ErrorKind::CrossesDevices => {
            "; --out looks like a mount point: give a folder inside it"
        }
        _ => "",
    }
}

/// Whether the folder `dir` is empty or holds the marker.
fn is_ours(dir: &Path) -> Result<bool> {
    let marked = fs::symlink_metadata(dir.join(MARKER)).is_ok_and(|m| m.is_file());
    let mut entries = fs::read_dir(dir).with_context(|| format!("--out {}", dir.display()))?;
    Ok(marked || entries.next().is_none())
}

/// Removes a leftover sibling folder of an interrupted build: only one
/// that is ours (empty or marked).
fn clear(dir: &Path) -> Result<()> {
    match fs::symlink_metadata(dir) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Ok(m) if m.is_dir() && is_ours(dir)? => {
            fs::remove_dir_all(dir).with_context(|| format!("cannot remove {}", dir.display()))
        }
        _ => bail!("{} is in the way; move it", dir.display()),
    }
}

fn write_into(dir: &Path, tree: &Tree) -> Result<()> {
    fs::create_dir(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    fs::write(dir.join(MARKER), MARKER_TEXT).context("the --out marker")?;
    for (path, data) in tree.files() {
        // Tree paths are SafePaths (relative, no `..`), checked at insert.
        let to = dir.join(path);
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("cannot create {}", parent.display()))?;
        }
        fs::write(&to, data).with_context(|| format!("cannot write {}", to.display()))?;
    }
    Ok(())
}

/// Whether one path holds the other, comparing names case-folded as the
/// output tree does, so a case variant can't get past on a case-folding
/// file system. A false match only refuses an `--out`.
fn overlaps(a: &Path, b: &Path) -> bool {
    let folded = |p: &Path| -> Vec<String> {
        p.components()
            .map(|c| model::fold(&c.as_os_str().to_string_lossy()))
            .collect()
    };
    let (a, b) = (folded(a), folded(b));
    a.starts_with(&b) || b.starts_with(&a)
}

/// `p` as an absolute path with links resolved: the canonical form of its
/// nearest existing ancestor, then the rest as given.
fn resolve(p: &Path) -> Result<PathBuf> {
    let abs = std::path::absolute(p).with_context(|| p.display().to_string())?;
    let mut tail = Vec::new();
    let mut cur = abs.as_path();
    loop {
        if let Ok(mut c) = fs::canonicalize(cur) {
            c.extend(tail.iter().rev());
            return Ok(c);
        }
        match (cur.file_name(), cur.parent()) {
            (Some(name), Some(parent)) => {
                tail.push(name);
                cur = parent;
            }
            _ => bail!("{} can't be resolved", p.display()),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn tree(files: &[(&str, &str)]) -> Tree {
        let mut t = Tree::new();
        for (p, d) in files {
            t.insert(p, d.as_bytes().to_vec()).unwrap();
        }
        t
    }

    /// Phase 13 H: an unmarked folder with anything in it is refused.
    #[test]
    fn n_mount_point_renames_say_to_use_a_folder_inside() {
        for kind in [ErrorKind::ResourceBusy, ErrorKind::CrossesDevices] {
            assert!(mount_hint(&std::io::Error::from(kind)).contains("mount point"));
        }
        assert_eq!(
            mount_hint(&std::io::Error::from(ErrorKind::PermissionDenied)),
            ""
        );
    }

    #[test]
    fn h_out_must_be_empty_or_marked() {
        let d = tempfile::tempdir().unwrap();
        check(&d.path().join("new"), &[]).unwrap();
        check(d.path(), &[]).unwrap();
        fs::write(d.path().join("notes.txt"), "mine").unwrap();
        let e = check(d.path(), &[]).unwrap_err();
        assert!(e.to_string().contains(MARKER), "{e}");
        assert!(replace(d.path(), &[], &tree(&[])).is_err());
        assert_eq!(
            fs::read_to_string(d.path().join("notes.txt")).unwrap(),
            "mine"
        );
    }

    /// Phase 13 H, D5: the contents are replaced exactly; nothing stale
    /// survives, and no sibling folder is left behind.
    #[test]
    fn h_out_is_replaced_exactly() {
        let d = tempfile::tempdir().unwrap();
        let out = d.path().join("out");
        replace(
            &out,
            &[],
            &tree(&[("site/a/index.html", "a"), ("site/old.png", "o")]),
        )
        .unwrap();
        replace(
            &out,
            &[],
            &tree(&[("site/index.html", "b"), (".site/build.json", "{}")]),
        )
        .unwrap();
        assert!(out.join(MARKER).is_file());
        assert_eq!(
            fs::read_to_string(out.join("site/index.html")).unwrap(),
            "b"
        );
        assert!(!out.join("site/old.png").exists());
        assert!(!out.join("site/a").exists());
        assert_eq!(
            fs::read_to_string(out.join(".site/build.json")).unwrap(),
            "{}"
        );
        let left: Vec<_> = fs::read_dir(d.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(left, ["out"]);
    }

    /// 04 M8 (phase 13 security review): `--out` may neither sit inside the
    /// workspace or the data folder nor hold one.
    #[test]
    fn m8_out_may_not_overlap_the_workspace_or_data() {
        let d = tempfile::tempdir().unwrap();
        let ws = d.path().join("site");
        fs::create_dir_all(ws.join("_source")).unwrap();
        let data = d.path().join("data");
        fs::create_dir(&data).unwrap();
        for inside in [ws.join("_source/out"), data.join("x"), data.clone()] {
            let e = check(&inside, &[&ws, &data]).unwrap_err();
            assert!(
                e.to_string().contains("overlaps"),
                "{}: {e}",
                inside.display()
            );
        }
        // The workspace itself isn't empty, so it's refused before that.
        assert!(check(&ws, &[&ws, &data]).is_err());
        fs::write(d.path().join(MARKER), MARKER_TEXT).unwrap();
        let e = check(d.path(), &[&ws, &data]).unwrap_err();
        assert!(e.to_string().contains("overlaps"), "{e}");
        check(&d.path().join("out"), &[&ws, &data]).unwrap();
    }

    /// Second security review: a data folder the build has yet to create
    /// is kept apart too, and names compare case-folded.
    #[test]
    fn m8_out_overlap_sees_missing_and_case_variant_folders() {
        let d = tempfile::tempdir().unwrap();
        let ws = d.path().join("Site");
        fs::create_dir(&ws).unwrap();
        let data = d.path().join("data-not-yet");
        for inside in [data.join("x"), d.path().join("SITE/out")] {
            let e = check(&inside, &[&ws, &data]).unwrap_err();
            assert!(
                e.to_string().contains("overlaps"),
                "{}: {e}",
                inside.display()
            );
            assert!(replace(&inside, &[&ws, &data], &tree(&[])).is_err());
        }
        assert!(!data.exists());
    }

    /// Phase 13 security review: a failure while writing leaves the earlier
    /// build in place.
    #[cfg(unix)]
    #[test]
    fn h_failed_write_keeps_the_earlier_build() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let out = d.path().join("out");
        replace(&out, &[], &tree(&[("site/index.html", "first")])).unwrap();
        // The next build can't be written beside `out`.
        fs::set_permissions(d.path(), fs::Permissions::from_mode(0o555)).unwrap();
        let failed = replace(&out, &[], &tree(&[("site/index.html", "second")]));
        fs::set_permissions(d.path(), fs::Permissions::from_mode(0o755)).unwrap();
        assert!(failed.is_err());
        assert_eq!(
            fs::read_to_string(out.join("site/index.html")).unwrap(),
            "first"
        );
    }

    /// A sibling folder left by an interrupted build is cleared only when
    /// it is ours (marked); anything else there is refused and kept.
    #[test]
    fn h_only_our_leftovers_are_cleared() {
        let d = tempfile::tempdir().unwrap();
        let out = d.path().join("out");
        replace(&out, &[], &tree(&[("site/index.html", "first")])).unwrap();
        let next = d.path().join(".out.camilla-next");
        fs::create_dir(&next).unwrap();
        fs::write(next.join("mine.txt"), "keep").unwrap();
        let e = replace(&out, &[], &tree(&[("site/index.html", "second")])).unwrap_err();
        assert!(e.to_string().contains("in the way"), "{e}");
        assert_eq!(fs::read_to_string(next.join("mine.txt")).unwrap(), "keep");
        assert_eq!(
            fs::read_to_string(out.join("site/index.html")).unwrap(),
            "first"
        );
        fs::remove_file(next.join("mine.txt")).unwrap();
        fs::write(next.join(MARKER), MARKER_TEXT).unwrap();
        fs::write(next.join("half.html"), "x").unwrap();
        replace(&out, &[], &tree(&[("site/index.html", "second")])).unwrap();
        assert_eq!(
            fs::read_to_string(out.join("site/index.html")).unwrap(),
            "second"
        );
        assert!(!next.exists());
    }

    /// 04 M8: a link inside the output folder is removed, not followed.
    /// (Windows junctions aren't tested: no CI job runs these tests on
    /// Windows.)
    #[cfg(unix)]
    #[test]
    fn m8_out_links_are_removed_not_followed() {
        let d = tempfile::tempdir().unwrap();
        let keep = d.path().join("keep");
        fs::create_dir(&keep).unwrap();
        fs::write(keep.join("precious"), "p").unwrap();
        let out = d.path().join("out");
        replace(&out, &[], &tree(&[])).unwrap();
        std::os::unix::fs::symlink(&keep, out.join("site")).unwrap();
        replace(&out, &[], &tree(&[("site/index.html", "x")])).unwrap();
        assert_eq!(fs::read_to_string(keep.join("precious")).unwrap(), "p");
        assert!(fs::symlink_metadata(out.join("site")).unwrap().is_dir());
    }
}
