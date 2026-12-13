//! `Key`: a `SafePath` inside one of the store's namespaces (01 §5.3, 04 M8).

use std::fmt;
use std::str::FromStr;

use model::{PathError, SafePath};

/// The four store namespaces (01 §5.3).
///
/// Everything else in the data folder (`tmp/`, `git/`, `run/`) is outside
/// every namespace and can't be reached through a [`Key`] (D5, D6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Namespace {
    /// The repository working tree, drafts included (the DEC-13 draft store).
    Workspace,
    /// Installed module packages, `modules/<id>/<version>/…` (01 §2.2).
    Modules,
    /// Caches the editor can rebuild.
    Cache,
    /// Setup, jobs and excerpt check status.
    State,
}

impl Namespace {
    /// Every namespace, in key order.
    pub const ALL: [Namespace; 4] = [
        Namespace::Cache,
        Namespace::Modules,
        Namespace::State,
        Namespace::Workspace,
    ];

    /// The namespace's first path segment.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Workspace => "workspace",
            Self::Modules => "modules",
            Self::Cache => "cache",
            Self::State => "state",
        }
    }

    /// The namespace named exactly `segment` (lowercase), if any.
    pub fn from_segment(segment: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|ns| ns.as_str() == segment)
    }

    /// The namespace's root key, e.g. `workspace`: a prefix for
    /// [`Store::list`](crate::Store::list) and
    /// [`Store::watch`](crate::Store::watch).
    pub fn root(self) -> Key {
        Key {
            path: namespace_path(self),
            namespace: self,
        }
    }
}

#[expect(
    clippy::expect_used,
    reason = "the four namespace names are lowercase ASCII words, which SafePath accepts"
)]
fn namespace_path(ns: Namespace) -> SafePath {
    SafePath::parse(ns.as_str()).expect("namespace names are valid SafePaths")
}

impl fmt::Display for Namespace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A store key: a [`SafePath`] whose first segment is a [`Namespace`]
/// (01 §5.3, 04 M8).
///
/// A bare namespace (`workspace`) is a valid prefix for `list` and `watch`;
/// `get`, `head`, `put` and `delete` refuse it. Keys are never normalized:
/// a non-NFC string is refused, and the API layer normalizes input first
/// (D4).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Key {
    path: SafePath,
    namespace: Namespace,
}

/// Why a string is not a [`Key`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum KeyError {
    /// The string is not a [`SafePath`] (04 M8).
    #[error("invalid key: {0}")]
    Path(#[from] PathError),
    /// The first segment is not one of `workspace`, `modules`, `cache`,
    /// `state`.
    #[error("the key {first:?} is outside the namespaces workspace, modules, cache and state")]
    OutsideNamespaces {
        /// The first segment.
        first: String,
    },
}

impl Key {
    /// Validates `s` as a [`SafePath`] inside a namespace.
    pub fn parse(s: &str) -> Result<Self, KeyError> {
        Self::from_path(SafePath::parse(s)?)
    }

    /// Checks that a validated path starts with a namespace.
    pub fn from_path(path: SafePath) -> Result<Self, KeyError> {
        let first = path.segments().next().unwrap_or_default();
        match Namespace::from_segment(first) {
            Some(namespace) => Ok(Self { path, namespace }),
            None => Err(KeyError::OutsideNamespaces {
                first: first.to_owned(),
            }),
        }
    }

    /// The key's namespace.
    pub fn namespace(&self) -> Namespace {
        self.namespace
    }

    /// Whether the key is a bare namespace such as `workspace`.
    pub fn is_namespace_root(&self) -> bool {
        !self.path.as_str().contains('/')
    }

    /// The key as text.
    pub fn as_str(&self) -> &str {
        self.path.as_str()
    }

    /// The key as a [`SafePath`].
    pub fn as_path(&self) -> &SafePath {
        &self.path
    }

    /// The `/`-separated segments, the namespace first.
    pub fn segments(&self) -> impl Iterator<Item = &str> {
        self.path.segments()
    }

    /// The last segment.
    pub fn file_name(&self) -> &str {
        self.path.file_name()
    }

    /// The key without its last segment; `None` for a namespace root.
    pub fn parent(&self) -> Option<Key> {
        self.path.parent().map(|path| Self {
            path,
            namespace: self.namespace,
        })
    }

    /// `self/rest`, validated again as a whole.
    pub fn join(&self, rest: &str) -> Result<Key, PathError> {
        let path = SafePath::parse(&format!("{}/{rest}", self.path))?;
        Ok(Self {
            path,
            namespace: self.namespace,
        })
    }

    /// Whether `prefix` is a whole-segment prefix of this key (or equal).
    pub fn starts_with(&self, prefix: &Key) -> bool {
        self.path.starts_with(&prefix.path)
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.path.as_str())
    }
}

impl AsRef<str> for Key {
    fn as_ref(&self) -> &str {
        self.path.as_str()
    }
}

impl FromStr for Key {
    type Err = KeyError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl From<Key> for SafePath {
    fn from(key: Key) -> Self {
        key.path
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn m8_namespace_roots_and_children() {
        let root = Key::parse("workspace").unwrap();
        assert!(root.is_namespace_root());
        assert_eq!(root, Namespace::Workspace.root());
        assert!(root.parent().is_none());
        let child = root.join("_source/index.md").unwrap();
        assert_eq!(child.as_str(), "workspace/_source/index.md");
        assert_eq!(child.namespace(), Namespace::Workspace);
        assert!(child.starts_with(&root));
        assert_eq!(child.parent().unwrap().as_str(), "workspace/_source");
        assert_eq!(child.file_name(), "index.md");
    }

    #[test]
    fn m8_every_namespace_parses() {
        for ns in Namespace::ALL {
            assert_eq!(Key::parse(ns.as_str()).unwrap().namespace(), ns);
            assert_eq!(Namespace::from_segment(ns.as_str()), Some(ns));
        }
        assert_eq!(Namespace::from_segment("Workspace"), None);
    }
}
