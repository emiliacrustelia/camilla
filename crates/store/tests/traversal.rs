//! 04 M8 verification for `Key` (T4.2, T5.3): the shared traversal corpus,
//! refused directly and inside a namespace, plus keys outside the
//! namespaces (01 §5.3, D5, D6).

#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../../model/tests/corpus/traversal.rs"]
mod corpus;

use store::{Error, Key, KeyError, LocalFs, Namespace, Precondition, Store};

#[test]
fn m8_corpus_has_at_least_40_cases() {
    assert!(corpus::refused().len() >= 40);
}

#[test]
fn m8_corpus_refused_by_key_parse_with_its_class() {
    for (class, s) in corpus::refused() {
        match Key::parse(&s) {
            Err(KeyError::Path(e)) => assert_eq!(e.class(), class, "{s:?} failed as {e}"),
            other => panic!("{s:?}: expected a {class} path error, got {other:?}"),
        }
    }
}

#[test]
fn m8_corpus_refused_inside_every_namespace() {
    for ns in Namespace::ALL {
        for (_, s) in corpus::refused() {
            let prefixed = format!("{ns}/{s}");
            assert!(Key::parse(&prefixed).is_err(), "{prefixed:?} was accepted");
        }
    }
}

#[test]
fn m8_corpus_refused_by_key_join() {
    let root = Namespace::Workspace.root();
    for (_, s) in corpus::refused() {
        assert!(root.join(&s).is_err(), "join({s:?}) was accepted");
    }
}

#[test]
fn m8_accepted_strings_are_keys_inside_a_namespace() {
    for s in corpus::ACCEPTED {
        let key = Key::parse(&format!("workspace/{s}")).unwrap();
        assert_eq!(key.namespace(), Namespace::Workspace);
        assert!(!key.is_namespace_root());
    }
}

#[test]
fn d5_keys_outside_the_namespaces_are_refused() {
    for s in [
        "tmp",
        "tmp/put-1-1.tmp",
        "git",
        "git/HEAD",
        "git/config",
        "run/lock",
        "_x",
        "x",
        "Workspace/a",
        "WORKSPACE",
        "workspaces/a",
        "module/x",
        "site/index.html",
        "_source/index.md",
        ".github/workflows/ci.yml",
    ] {
        assert!(
            matches!(Key::parse(s), Err(KeyError::OutsideNamespaces { .. })),
            "{s:?} was not refused as outside the namespaces"
        );
    }
    // `.git` is refused by the path rules before the namespace check (D5).
    assert!(matches!(Key::parse(".git"), Err(KeyError::Path(_))));
    assert!(matches!(
        Key::parse("workspace/.git/config"),
        Err(KeyError::Path(_))
    ));
}

#[tokio::test]
async fn m8_namespace_roots_are_prefixes_not_objects() {
    let dir = tempfile::tempdir().unwrap();
    let fs = LocalFs::open(dir.path()).unwrap();
    for ns in Namespace::ALL {
        let root = ns.root();
        assert!(fs.list(&root).await.unwrap().is_empty());
        assert!(matches!(
            fs.get(&root).await,
            Err(Error::NamespaceRoot { .. })
        ));
        assert!(matches!(
            fs.head(&root).await,
            Err(Error::NamespaceRoot { .. })
        ));
        assert!(matches!(
            fs.put(&root, "x".into(), Precondition::None).await,
            Err(Error::NamespaceRoot { .. })
        ));
        assert!(matches!(
            fs.delete(&root, Precondition::None).await,
            Err(Error::NamespaceRoot { .. })
        ));
    }
}
