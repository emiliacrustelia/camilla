//! The `--out` folder (phase 13 decision H): empty, or marked as an
//! earlier build's output, and then replaced exactly.

use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use anyhow::{Context, Result, bail};
use engine::tree::Tree;

/// The marker that makes a folder `site-editor build`'s to replace.
pub const MARKER: &str = ".site-editor-build";
const MARKER_TEXT: &str = "site-editor build output; replaced by every build\n";

/// Checks before building that `out` is missing, empty, or marked, so a
/// mistaken `--out` (a home folder, the workspace) is refused before
/// anything runs.
pub fn check(out: &Path) -> Result<()> {
    let entries = match fs::read_dir(out) {
        Ok(e) => e,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e).with_context(|| format!("--out {}", out.display())),
    };
    let meta = fs::symlink_metadata(out).with_context(|| format!("--out {}", out.display()))?;
    if !meta.is_dir() {
        bail!("--out {} isn't a folder", out.display());
    }
    let marked = fs::symlink_metadata(out.join(MARKER)).is_ok_and(|m| m.is_file());
    if !marked && entries.count() > 0 {
        bail!(
            "--out {} isn't empty and has no {MARKER}; give an empty folder or an earlier build's",
            out.display()
        );
    }
    Ok(())
}

/// Replaces everything in `out` with the marker and `tree`'s files.
/// Links in `out` are removed, never followed.
pub fn replace(out: &Path, tree: &Tree) -> Result<()> {
    check(out)?;
    fs::create_dir_all(out).with_context(|| format!("--out {}", out.display()))?;
    for entry in fs::read_dir(out).with_context(|| format!("--out {}", out.display()))? {
        let path = entry?.path();
        let meta = fs::symlink_metadata(&path)?;
        if meta.is_dir() {
            fs::remove_dir_all(&path)
        } else {
            fs::remove_file(&path)
        }
        .with_context(|| format!("cannot remove {}", path.display()))?;
    }
    fs::write(out.join(MARKER), MARKER_TEXT).context("the --out marker")?;
    for (path, data) in tree.files() {
        // Tree paths are SafePaths (relative, no `..`), checked at insert.
        let to = out.join(path);
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("cannot create {}", parent.display()))?;
        }
        fs::write(&to, data).with_context(|| format!("cannot write {}", to.display()))?;
    }
    Ok(())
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
    fn h_out_must_be_empty_or_marked() {
        let d = tempfile::tempdir().unwrap();
        check(&d.path().join("new")).unwrap();
        check(d.path()).unwrap();
        fs::write(d.path().join("notes.txt"), "mine").unwrap();
        let e = check(d.path()).unwrap_err();
        assert!(e.to_string().contains(MARKER), "{e}");
        assert!(replace(d.path(), &tree(&[])).is_err());
        assert_eq!(
            fs::read_to_string(d.path().join("notes.txt")).unwrap(),
            "mine"
        );
    }

    /// Phase 13 H, D5: the contents are replaced exactly; nothing stale
    /// survives.
    #[test]
    fn h_out_is_replaced_exactly() {
        let d = tempfile::tempdir().unwrap();
        let out = d.path().join("out");
        replace(
            &out,
            &tree(&[("site/a/index.html", "a"), ("site/old.png", "o")]),
        )
        .unwrap();
        replace(
            &out,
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
    }

    /// 04 M8: a link inside the output folder is removed, not followed.
    #[cfg(unix)]
    #[test]
    fn m8_out_links_are_removed_not_followed() {
        let d = tempfile::tempdir().unwrap();
        let keep = d.path().join("keep");
        fs::create_dir(&keep).unwrap();
        fs::write(keep.join("precious"), "p").unwrap();
        let out = d.path().join("out");
        replace(&out, &tree(&[])).unwrap();
        std::os::unix::fs::symlink(&keep, out.join("site")).unwrap();
        replace(&out, &tree(&[("site/index.html", "x")])).unwrap();
        assert_eq!(fs::read_to_string(keep.join("precious")).unwrap(), "p");
        assert!(fs::symlink_metadata(out.join("site")).unwrap().is_dir());
    }
}
