//! A plain folder read as the `workspace` namespace (phase 13 decision H:
//! `site-editor build <folder>`; 04 M8, D4).
//!
//! [`WorkspaceFolder`] reads a site's working tree that isn't in a data
//! folder, such as the test sites under `tests/sites/`. Keys are the same
//! as the Store's (`workspace/_source/…`), and every read goes through
//! the same confinement as [`LocalFs`](crate::LocalFs): links refused at
//! every component, names matched exactly, case-fold twins refused, the
//! last component opened without following a link. It never writes.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bytes::Bytes;

use super::blocking;
use super::confine::{self, Mode};
use super::scan::{self, Listing};
use crate::error::{Error, Result};
use crate::key::{Key, Namespace};

/// A folder that stands for the `workspace` namespace, read-only.
#[derive(Debug, Clone)]
pub struct WorkspaceFolder {
    root: Arc<PathBuf>,
}

impl WorkspaceFolder {
    /// Opens `root`, which must be an existing folder (not a link to one).
    /// It is canonicalized once (D4).
    pub fn open(root: impl AsRef<Path>) -> Result<Self> {
        let given = root.as_ref();
        let at = given.display().to_string();
        let meta = fs::symlink_metadata(given).map_err(|e| Error::io(&at, e))?;
        if confine::is_link(&meta) {
            return Err(Error::Symlink {
                key: Namespace::Workspace.root(),
            });
        }
        if !meta.is_dir() {
            return Err(Error::NotADirectory {
                key: Namespace::Workspace.root(),
            });
        }
        let root = fs::canonicalize(given).map_err(|e| Error::io(&at, e))?;
        Ok(Self {
            root: Arc::new(root),
        })
    }

    /// The canonical folder.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Lists the folder `prefix` (`workspace`, `workspace/_source`) like
    /// [`LocalFs::scan`](crate::LocalFs::scan): every regular file with a
    /// valid key, sorted, and what was refused.
    pub async fn scan(&self, prefix: &Key) -> Result<Listing> {
        let root = Arc::clone(&self.root);
        let prefix = prefix.clone();
        blocking(prefix.to_string(), move || {
            let segments = below_namespace(&prefix)?;
            scan::scan_segments(&root, &prefix, &segments)
        })
        .await
    }

    /// Reads the file at `key`, or `None` if there is none.
    pub async fn get(&self, key: &Key) -> Result<Option<Bytes>> {
        let root = Arc::clone(&self.root);
        let key = key.clone();
        blocking(key.to_string(), move || read(&root, &key)).await
    }
}

/// `key`'s segments below `workspace/`.
fn below_namespace(key: &Key) -> Result<Vec<&str>> {
    if key.namespace() != Namespace::Workspace {
        return Err(Error::OutsideFolder { key: key.clone() });
    }
    Ok(key.segments().skip(1).collect())
}

fn read(root: &Path, key: &Key) -> Result<Option<Bytes>> {
    let segments = below_namespace(key)?;
    let Some(resolved) = confine::resolve_segments(root, key, &segments, Mode::Read)? else {
        return Ok(None);
    };
    if !resolved.exists {
        return Ok(None);
    }
    let Some(mut file) = confine::open_file(&resolved.path, key)? else {
        return Ok(None);
    };
    let mut body = Vec::new();
    file.read_to_end(&mut body).map_err(|e| Error::io(key, e))?;
    Ok(Some(Bytes::from(body)))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use crate::local_fs::scan::RefusedReason;

    fn key(s: &str) -> Key {
        Key::parse(s).unwrap()
    }

    fn site() -> (tempfile::TempDir, WorkspaceFolder) {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("_source/blog")).unwrap();
        fs::write(dir.path().join("_source/blog/a.md"), "A").unwrap();
        fs::write(dir.path().join("README.md"), "R").unwrap();
        let f = WorkspaceFolder::open(dir.path()).unwrap();
        (dir, f)
    }

    /// Phase 13 H: the folder reads as `workspace/…`, sorted.
    #[tokio::test]
    async fn h_folder_reads_as_the_workspace() {
        let (_d, f) = site();
        let l = f.scan(&key("workspace")).await.unwrap();
        let keys: Vec<&str> = l.items.iter().map(|m| m.key.as_str()).collect();
        assert_eq!(keys, ["workspace/README.md", "workspace/_source/blog/a.md"]);
        assert!(l.refused.is_empty());
        let only: Vec<String> = f
            .scan(&key("workspace/_source"))
            .await
            .unwrap()
            .items
            .into_iter()
            .map(|m| m.key.to_string())
            .collect();
        assert_eq!(only, ["workspace/_source/blog/a.md"]);
        let a = f
            .get(&key("workspace/_source/blog/a.md"))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(&a[..], b"A");
        assert!(
            f.get(&key("workspace/_source/none.md"))
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            f.get(&key("workspace/_source/no/none.md"))
                .await
                .unwrap()
                .is_none()
        );
    }

    /// 04 M8: only the workspace namespace.
    #[tokio::test]
    async fn m8_folder_refuses_other_namespaces() {
        let (_d, f) = site();
        for k in ["modules/x/1.0.0/package.sitemod", "state/a"] {
            let e = f.get(&key(k)).await.unwrap_err();
            assert!(matches!(e, Error::OutsideFolder { .. }), "{k}: {e:?}");
        }
        let e = f.scan(&key("cache")).await.unwrap_err();
        assert!(matches!(e, Error::OutsideFolder { .. }), "{e:?}");
    }

    /// 04 M8, D4: links are refused when listing and reading, the folder
    /// itself included; case twins are refused.
    #[cfg(unix)]
    #[tokio::test]
    async fn m8_folder_refuses_links_and_case_twins() {
        let (d, f) = site();
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("secret"), "S").unwrap();
        std::os::unix::fs::symlink(
            outside.path().join("secret"),
            d.path().join("_source/blog/pic.png"),
        )
        .unwrap();
        std::os::unix::fs::symlink(outside.path(), d.path().join("_source/out")).unwrap();
        let l = f.scan(&key("workspace")).await.unwrap();
        let refused: Vec<(&str, &RefusedReason)> = l
            .refused
            .iter()
            .map(|r| (r.path.as_str(), &r.reason))
            .collect();
        assert!(
            matches!(
                refused[..],
                [
                    ("workspace/_source/blog/pic.png", RefusedReason::Symlink),
                    ("workspace/_source/out", RefusedReason::Symlink),
                ]
            ),
            "{refused:?}"
        );
        for k in [
            "workspace/_source/blog/pic.png",
            "workspace/_source/out/secret",
        ] {
            let e = f.get(&key(k)).await.unwrap_err();
            assert!(matches!(e, Error::Symlink { .. }), "{k}: {e:?}");
        }
        // A case twin, where the file system can hold one (not macOS's
        // default): the later name is refused, as LocalFs refuses it.
        fs::write(d.path().join("_source/blog/A.md"), "twin").unwrap();
        if fs::read_dir(d.path().join("_source/blog")).unwrap().count() == 3 {
            let l = f.scan(&key("workspace/_source/blog")).await.unwrap();
            assert!(
                l.refused
                    .iter()
                    .any(|r| r.path == "workspace/_source/blog/a.md"
                        && matches!(r.reason, RefusedReason::CaseCollision { .. })),
                "{:?}",
                l.refused
            );
            let e = f
                .get(&key("workspace/_source/blog/a.md"))
                .await
                .unwrap_err();
            assert!(matches!(e, Error::CaseCollision { .. }), "{e:?}");
        }
        let link = outside.path().join("ws");
        std::os::unix::fs::symlink(d.path(), &link).unwrap();
        assert!(matches!(
            WorkspaceFolder::open(&link).unwrap_err(),
            Error::Symlink { .. }
        ));
        assert!(matches!(
            WorkspaceFolder::open(d.path().join("README.md")).unwrap_err(),
            Error::NotADirectory { .. }
        ));
    }
}
