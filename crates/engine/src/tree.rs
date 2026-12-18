//! The output tree and its git ids (02 §2.3, §3.4; 01 §3.4, §3.6 item 4;
//! 04 M8).
//!
//! [`Tree`] maps repository paths (`site/blog/on-margins/index.html`,
//! `.site/build.json`) to bytes. Every path is a [`SafePath`], and two paths
//! that differ only in case are a collision (`E-OUTPUT-COLLISION`): on a
//! case-insensitive checkout one would overwrite the other. Writing the
//! same bytes twice at one path is fine (a shared library used by many
//! pages); different bytes are a collision too.
//!
//! [`blob_id`] and [`tree_id`] compute git's object ids, so `build.json`
//! records the ids `git write-tree` would give and the determinism tests
//! compare trees the way git does.

use std::collections::BTreeMap;
use std::sync::Arc;

use model::{Diagnostic, Origin, SafePath};
use sha1::{Digest, Sha1};

use crate::codes::E_OUTPUT_COLLISION;

/// A git object id: 20 bytes of SHA-1.
pub type GitId = [u8; 20];

/// Repository paths to file bytes, sorted.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tree {
    files: BTreeMap<String, Arc<[u8]>>,
    /// Case-folded path → the path first written there.
    folded: BTreeMap<String, String>,
}

impl Tree {
    /// An empty tree.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a file. Refused with `E-OUTPUT-COLLISION` when the path isn't
    /// a [`SafePath`], when another path differs from it only in case, or
    /// when it already holds other bytes.
    pub fn insert(
        &mut self,
        path: &str,
        data: impl Into<Arc<[u8]>>,
    ) -> Result<(), Box<Diagnostic>> {
        let refuse = |why: String| {
            Box::new(
                Diagnostic::error(
                    E_OUTPUT_COLLISION,
                    format!("{path} can't be written: {why}"),
                )
                .with_origin(Origin::Host),
            )
        };
        let safe = SafePath::parse(path).map_err(|e| refuse(e.to_string()))?;
        let data: Arc<[u8]> = data.into();
        let folded = safe.folded();
        match self.folded.get(&folded) {
            Some(first) if first != path => {
                return Err(refuse(format!("{first} is already there, in another case")));
            }
            Some(_) => {
                return match self.files.get(path) {
                    Some(old) if **old == *data => Ok(()),
                    _ => Err(refuse("two outputs with different contents".to_owned())),
                };
            }
            None => {}
        }
        // A git tree can't hold a file and a folder of one name, and the
        // second would fail to write (phase 13 security review).
        let mut prefix = folded.as_str();
        while let Some((parent, _)) = prefix.rsplit_once('/') {
            if let Some(file) = self.folded.get(parent) {
                return Err(refuse(format!("{file} is a file")));
            }
            prefix = parent;
        }
        let below = format!("{folded}/");
        if let Some((k, file)) = self.folded.range(below.clone()..).next()
            && k.starts_with(&below)
        {
            return Err(refuse(format!("{file} is below it")));
        }
        self.folded.insert(folded, path.to_owned());
        self.files.insert(path.to_owned(), data);
        Ok(())
    }

    /// A file's bytes.
    pub fn get(&self, path: &str) -> Option<&[u8]> {
        self.files.get(path).map(|d| &**d)
    }

    /// Every file, sorted by path.
    pub fn files(&self) -> impl Iterator<Item = (&str, &[u8])> {
        self.files.iter().map(|(p, d)| (p.as_str(), &**d))
    }

    /// Whether the tree has no file.
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// The bytes of every file under `prefix` (a folder, `site/`).
    pub fn bytes_under(&self, prefix: &str) -> u64 {
        self.files
            .range(prefix.to_owned()..)
            .take_while(|(p, _)| p.starts_with(prefix))
            .map(|(_, d)| u64::try_from(d.len()).unwrap_or(u64::MAX))
            .fold(0, u64::saturating_add)
    }

    /// The git tree id of the files under the folder `prefix` (`site/`),
    /// paths taken relative to it, or of the whole tree for `""`.
    pub fn tree_id_under(&self, prefix: &str) -> GitId {
        tree_id(
            self.files
                .range(prefix.to_owned()..)
                .take_while(|(p, _)| p.starts_with(prefix))
                .map(|(p, d)| (&p[prefix.len()..], blob_id(d))),
        )
    }
}

/// git's blob id: SHA-1 of `blob <len>\0` and the bytes.
pub fn blob_id(data: &[u8]) -> GitId {
    let mut h = Sha1::new();
    h.update(format!("blob {}\0", data.len()).as_bytes());
    h.update(data);
    h.finalize().into()
}

/// git's tree id for files given as `(path, blob id)`, paths relative to
/// the tree with `/` between folders. Files are mode `100644` and folders
/// `40000`; entries sort as git sorts them, a folder's name compared as if
/// it ended in `/`.
pub fn tree_id<'a>(files: impl IntoIterator<Item = (&'a str, GitId)>) -> GitId {
    let mut root = Folder::default();
    for (path, id) in files {
        root.add(path, id);
    }
    root.id()
}

#[derive(Default)]
struct Folder {
    files: BTreeMap<String, GitId>,
    folders: BTreeMap<String, Folder>,
}

impl Folder {
    fn add(&mut self, path: &str, id: GitId) {
        match path.split_once('/') {
            Some((dir, rest)) => self
                .folders
                .entry(dir.to_owned())
                .or_default()
                .add(rest, id),
            None => {
                self.files.insert(path.to_owned(), id);
            }
        }
    }

    fn id(&self) -> GitId {
        // (sort key, mode, name, id)
        let mut entries: Vec<(Vec<u8>, &str, &str, GitId)> = self
            .files
            .iter()
            .map(|(n, id)| (n.as_bytes().to_vec(), "100644", n.as_str(), *id))
            .collect();
        for (n, f) in &self.folders {
            let mut key = n.as_bytes().to_vec();
            key.push(b'/');
            entries.push((key, "40000", n.as_str(), f.id()));
        }
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        let mut body = Vec::new();
        for (_, mode, name, id) in entries {
            body.extend_from_slice(mode.as_bytes());
            body.push(b' ');
            body.extend_from_slice(name.as_bytes());
            body.push(0);
            body.extend_from_slice(&id);
        }
        let mut h = Sha1::new();
        h.update(format!("tree {}\0", body.len()).as_bytes());
        h.update(&body);
        h.finalize().into()
    }
}

/// A git id as 40 lowercase hex digits.
pub fn hex(id: &GitId) -> String {
    id.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    /// Ids from `git hash-object` and `git write-tree` (git 2.x).
    #[test]
    fn x1_blob_and_tree_ids_match_git() {
        assert_eq!(
            hex(&blob_id(b"")),
            "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391"
        );
        assert_eq!(
            hex(&blob_id(b"hello\n")),
            "ce013625030ba8dba906f756967f9e9ca394464a"
        );
        // a = "hello\n", sub.txt = "x", sub/b/e = "", sub/z = "y": the
        // folder `sub` sorts after the file `sub.txt`, as `sub/` > `sub.`.
        let mut t = Tree::new();
        t.insert("a", b"hello\n".to_vec()).unwrap();
        t.insert("sub/z", b"y".to_vec()).unwrap();
        t.insert("sub.txt", b"x".to_vec()).unwrap();
        t.insert("sub/b/e", Vec::new()).unwrap();
        assert_eq!(
            hex(&t.tree_id_under("")),
            "84124e323286ab4a38e1d3ec285ed00ac41e5950"
        );
    }

    #[test]
    fn m8_tree_refuses_case_twins_and_unsafe_paths() {
        let mut t = Tree::new();
        t.insert("site/blog/Fig.png", b"1".to_vec()).unwrap();
        let d = t.insert("site/blog/fig.png", b"1".to_vec()).unwrap_err();
        assert_eq!(d.code, E_OUTPUT_COLLISION);
        assert!(d.message.contains("site/blog/Fig.png"), "{d:?}");
        for bad in ["site/../x", "/site/x", "site/a\\b", ""] {
            assert_eq!(
                t.insert(bad, b"x".to_vec()).unwrap_err().code,
                E_OUTPUT_COLLISION,
                "{bad}"
            );
        }
    }

    /// Phase 13 security review: a file and a folder of one name are
    /// refused, in either order.
    #[test]
    fn m8_tree_refuses_a_file_and_a_folder_of_one_name() {
        let mut t = Tree::new();
        t.insert("site/a", b"1".to_vec()).unwrap();
        let d = t.insert("site/a/b.png", b"2".to_vec()).unwrap_err();
        assert_eq!(d.code, E_OUTPUT_COLLISION);
        assert!(d.message.contains("site/a is a file"), "{d:?}");
        let mut t = Tree::new();
        t.insert("site/b/c/d.png", b"1".to_vec()).unwrap();
        t.insert("site/b.png", b"1".to_vec()).unwrap();
        let d = t.insert("site/B", b"2".to_vec()).unwrap_err();
        assert!(d.message.contains("site/b/c/d.png is below it"), "{d:?}");
    }

    #[test]
    fn m8_tree_allows_the_same_bytes_twice_only() {
        let mut t = Tree::new();
        t.insert("site/shared/a.js", b"x".to_vec()).unwrap();
        t.insert("site/shared/a.js", b"x".to_vec()).unwrap();
        let d = t.insert("site/shared/a.js", b"y".to_vec()).unwrap_err();
        assert_eq!(d.code, E_OUTPUT_COLLISION);
        assert_eq!(t.get("site/shared/a.js"), Some(&b"x"[..]));
    }

    #[test]
    fn x1_subtree_ids_and_sizes_ignore_other_folders() {
        let mut t = Tree::new();
        t.insert("site/index.html", b"<p>".to_vec()).unwrap();
        t.insert("site/a/b.png", b"12".to_vec()).unwrap();
        t.insert("sitex/c", b"9".to_vec()).unwrap();
        t.insert(".site/build.json", b"{}".to_vec()).unwrap();
        let mut alone = Tree::new();
        alone.insert("index.html", b"<p>".to_vec()).unwrap();
        alone.insert("a/b.png", b"12".to_vec()).unwrap();
        assert_eq!(t.tree_id_under("site/"), alone.tree_id_under(""));
        assert_eq!(t.bytes_under("site/"), 5);
    }
}
