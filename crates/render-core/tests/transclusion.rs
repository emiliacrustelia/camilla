#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Same-site transclusion (TR1–TR6; spec §7.1, §7.2; 01 §3.3, §5.1): the
//! SiteIndex's anchors and inbound references, `transclusion.embed`, body
//! embeds and `fragments.json`.

use render_core::{Inbound, RenderCore};
use serde_json::json;

fn entry(front: &str, body: &str) -> String {
    format!("+++\n{front}+++\n::: title\nT\n:::\n::: body\n{body}\n:::\n")
}

/// The fixture site: `src` holds the anchors, the others embed them.
fn site() -> Vec<(&'static str, String)> {
    vec![
        (
            "_source/blog/src.md",
            entry(
                "id = \"src\"\nmodule = \"core.blog@1\"\n",
                "[]{anchor-start=x}One *two*.[]{anchor-end=x}\n\n[]{anchor-block=y}## Three",
            ),
        ),
        (
            "_source/blog/b.md",
            entry(
                "id = \"b\"\nmodule = \"core.blog@1\"\n",
                "![](tx:src#y)\n\n![](tx:src#x)\n\n![](tx:src#x)",
            ),
        ),
        (
            "_source/notes/c.md",
            entry(
                "id = \"c\"\nmodule = \"core.blog@1\"\ndraft = true\n",
                "![](tx:src#x)",
            ),
        ),
        (
            "_source/d.md",
            entry("module = \"core.blog@1\"\n", "![](tx:gone#z)"),
        ),
    ]
}

fn snapshot(profile: &str, entries: &[(&str, String)]) -> Vec<u8> {
    let entries: Vec<_> = entries
        .iter()
        .map(|(p, s)| json!({"path": p, "source": s}))
        .collect();
    serde_json::to_vec(&json!({
        "version": 1, "profile": profile, "entries": entries,
        "config": null, "lock": null, "manifests": [], "files": [],
    }))
    .unwrap()
}

fn core(profile: &str, entries: &[(&str, String)]) -> RenderCore {
    let mut rc = RenderCore::new();
    rc.load(&snapshot(profile, entries)).unwrap();
    rc
}

fn inbound(rc: &RenderCore, id: &str, anchor: Option<&str>) -> Vec<String> {
    rc.inbound(id, anchor)
        .into_iter()
        .map(|Inbound { path, id, anchor }| format!("{path}|{}|{anchor}", id.unwrap_or_default()))
        .collect()
}

/// TR6, 01 §5.1 (phase 11 task 6): the index knows which entries embed
/// which anchor, each once, also for a source that doesn't exist; the
/// publish profile leaves drafts out; a delta updates it like a reload.
#[test]
fn tr6_inbound_references() {
    let rc = core("editor", &site());
    assert_eq!(
        inbound(&rc, "src", Some("x")),
        ["blog/b|b|x", "notes/c|c|x"]
    );
    assert_eq!(inbound(&rc, "src", Some("y")), ["blog/b|b|y"]);
    assert_eq!(
        inbound(&rc, "src", None),
        ["blog/b|b|x", "notes/c|c|x", "blog/b|b|y"]
    );
    assert_eq!(inbound(&rc, "gone", None), ["d||z"]);
    assert!(inbound(&rc, "src", Some("nope")).is_empty());
    assert!(inbound(&rc, "sr", None).is_empty());
    assert!(inbound(&rc, "b", None).is_empty());

    let publish = core("publish", &site());
    assert_eq!(inbound(&publish, "src", Some("x")), ["blog/b|b|x"]);

    let mut rc = rc;
    let delta = serde_json::to_vec(&json!({"version": 1, "ops": [
        {"op": "remove-entry", "path": "_source/blog/b.md"},
    ]}))
    .unwrap();
    rc.apply_delta(&delta).unwrap();
    assert_eq!(inbound(&rc, "src", None), ["notes/c|c|x"]);
    assert!(RenderCore::new().inbound("src", None).is_empty());
}
