//! The effective manifest (01 §2.4; M5, M6, DEC-9).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use model::Manifest;
use model::effective::{FoldError, MAX_CHAIN_LEN, fold};

const SHA: &str = "0000000000000000000000000000000000000000000000000000000000000000";

fn manifest(id: &str, parent: Option<&str>, renderer: bool, extra: &str) -> Manifest {
    let parent = parent
        .map(|p| format!("parent = {{ id = \"{p}\", version = \"^1\" }}\n"))
        .unwrap_or_default();
    let renderer = if renderer {
        format!("\n[renderer]\nwasm = \"renderer.wasm\"\nsha256 = \"{SHA}\"\n")
    } else {
        String::new()
    };
    Manifest::parse(&format!(
        "[module]\nid = \"{id}\"\nversion = \"1.0.0\"\n{parent}host-api = \"^0.1\"\n\
         format = \"x/1\"\n{extra}{renderer}"
    ))
    .unwrap()
}

/// 01 §2.4: renderer and editor come from the nearest module that has
/// one; limits are inherited unless the module sets its own.
#[test]
fn m5_renderer_editor_limits_nearest_wins() {
    let root = manifest(
        "core.blog",
        None,
        true,
        "\n[editor]\nmode = \"generated\"\neditor-api = 1\n\n[limits]\ndeadline-ms = 3000\n",
    );
    let child = manifest("me.recipe", Some("core.blog"), false, "");
    let e = fold(&[&child, &root]).unwrap();
    assert_eq!(e.renderer_owner.as_str(), "core.blog");
    assert_eq!(e.editor.as_ref().unwrap().0.as_str(), "core.blog");
    assert_eq!(e.deadline_ms, 3000);
    assert_eq!(
        e.chain.iter().map(|m| m.as_str()).collect::<Vec<_>>(),
        ["me.recipe", "core.blog"]
    );
    let own = manifest(
        "me.recipe",
        Some("core.blog"),
        true,
        "\n[limits]\ndeadline-ms = 500\n",
    );
    let e = fold(&[&own, &root]).unwrap();
    assert_eq!(e.renderer_owner.as_str(), "me.recipe");
    assert_eq!(e.deadline_ms, 500);
}

/// 01 §2.4: libraries, slots, contributions and checks are unions,
/// ancestors first; a same-name library is replaced by the descendant's.
#[test]
fn m5_unions_ancestors_first() {
    let root = manifest(
        "core.blog",
        None,
        true,
        "\n[[libraries]]\nname = \"timer\"\nscript = \"lib/a.js\"\n\n\
         [[libraries]]\nname = \"chart\"\nscript = \"lib/c.js\"\n\n\
         [slots]\nprovides = [\"entry-header\"]\n\n[checks]\nadd = [\"steps-visible\"]\n",
    );
    let child = manifest(
        "me.recipe",
        Some("core.blog"),
        false,
        "\n[[libraries]]\nname = \"timer\"\nscript = \"lib/b.js\"\n\n\
         [slots]\nprovides = [\"entry-header\", \"recipe-box\"]\n\n[checks]\nadd = [\"photo-fits\"]\n",
    );
    let e = fold(&[&child, &root]).unwrap();
    let libs: Vec<_> = e
        .libraries
        .iter()
        .map(|(m, l)| (m.as_str(), l.name.as_str(), l.script.as_str()))
        .collect();
    assert_eq!(
        libs,
        [
            ("me.recipe", "timer", "lib/b.js"),
            ("core.blog", "chart", "lib/c.js")
        ]
    );
    assert_eq!(e.slots_provided, ["entry-header", "recipe-box"]);
    let checks: Vec<_> = e.checks_added.iter().map(|(_, c)| c.as_str()).collect();
    assert_eq!(checks, ["steps-visible", "photo-fits"]);
}

/// 01 §2.4: `requires-js` is inherited; a module may set it to false only
/// with its own renderer.
#[test]
fn m7_requires_js_inheritance() {
    let root = manifest("core.blog", None, true, "requires-js = true\n");
    let silent = manifest("me.a", Some("core.blog"), false, "");
    assert!(fold(&[&silent, &root]).unwrap().requires_js);
    let off_no_renderer = manifest("me.a", Some("core.blog"), false, "requires-js = false\n");
    assert_eq!(
        fold(&[&off_no_renderer, &root]).unwrap_err(),
        FoldError::RequiresJsWithoutRenderer(off_no_renderer.module.id.clone())
    );
    let off_own = manifest("me.a", Some("core.blog"), true, "requires-js = false\n");
    assert!(!fold(&[&off_own, &root]).unwrap().requires_js);
}

/// The chain must be consistent, rooted, at most 8 long, and have a
/// renderer somewhere.
#[test]
fn m5_chain_shape_errors() {
    assert_eq!(fold(&[]).unwrap_err(), FoldError::Empty);
    let root = manifest("core.blog", None, true, "");
    let orphan = manifest("me.a", Some("core.other"), false, "");
    assert!(matches!(
        fold(&[&orphan, &root]).unwrap_err(),
        FoldError::Broken(..)
    ));
    let has_parent = manifest("me.a", Some("core.blog"), true, "");
    assert!(matches!(
        fold(&[&has_parent]).unwrap_err(),
        FoldError::Broken(..)
    ));
    let bare = manifest("me.bare", None, false, "");
    assert!(matches!(
        fold(&[&bare]).unwrap_err(),
        FoldError::NoRenderer(_)
    ));

    let ids: Vec<String> = (1..=MAX_CHAIN_LEN + 1)
        .map(|k| format!("t.deep-{k}"))
        .collect();
    let ms: Vec<Manifest> = ids
        .iter()
        .enumerate()
        .map(|(k, id)| manifest(id, k.checked_sub(1).map(|p| ids[p].as_str()), k == 0, ""))
        .collect();
    let mut chain: Vec<&Manifest> = ms.iter().rev().collect();
    assert!(matches!(
        fold(&chain).unwrap_err(),
        FoldError::TooDeep(_, 9)
    ));
    chain.remove(0);
    assert_eq!(fold(&chain).unwrap().chain.len(), MAX_CHAIN_LEN);
}
