#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The publish view (D9, DEC-15, DEC-20 D10; 04 M12(a), T4.7, T6.9): what a
//! save commit may carry, and that drafts and their media stay local. Fails
//! closed on envelope and header errors, and on a published entry over a
//! budget (DEC-24).

use render_core::{PublishFiles, RenderCore};
use serde_json::json;

fn entry(front: &str, body: &str) -> String {
    format!("+++\n{front}+++\n::: title\nT\n:::\n::: body\n{body}\n:::\n")
}

fn core(entries: &[(&str, String)], config: Option<&str>, files: &[&str]) -> RenderCore {
    let entries: Vec<_> = entries
        .iter()
        .map(|(p, s)| json!({"path": p, "source": s}))
        .collect();
    let snap = json!({"version": 1, "profile": "publish", "entries": entries,
                      "config": config, "files": files});
    let mut rc = RenderCore::new();
    rc.load(snap.to_string().as_bytes()).unwrap();
    rc
}

const CONFIG: &str = "url = \"https://example.org/\"\ntitle = \"T\"\nlang = \"en\"\n\
                      citation-style = \"apa\"\ndefault-image = \"media/cover.png\"\n";

fn fixture() -> (Vec<(&'static str, String)>, Vec<&'static str>) {
    let entries = vec![
        (
            "_source/blog/live.md",
            entry(
                "id = \"live\"\nimage = \"hero.jpg\"\n",
                "![a](a.png) ![b](../shared/b.png \"t\") ![c](my%20c.png#x)\n\n\
                 ![d](https://example.org/d.png) ![](tx:secret#a) ![p](cite:k)\n\n\
                 ![e](../../outside.png) ![f](/abs.png) ![g](draft.md)\n\n\
                 ![h](draft%2Emd) ![i](%2e%2e/%2e%2e/outside.png) ![j](%2Fabs.png)",
            ),
        ),
        (
            "_source/blog/draft.md",
            entry(
                "id = \"draft\"\ndraft = true\n",
                "![s](secret.png) ![a](a.png)",
            ),
        ),
        ("_source/index.md", entry("id = \"home\"\n", "Hello.")),
    ];
    let files = vec![
        "_source/_site/config.toml",
        "_source/_site/modules.lock",
        "_source/blog/a.png",
        "_source/blog/hero.jpg",
        "_source/blog/my c.png",
        "_source/blog/secret.png",
        "_source/blog/unused.png",
        "_source/shared/b.png",
        "_source/media/cover.png",
        "_source/media/other.png",
        "_source/outside.png",
        "_source/abs.png",
        "_source/blog/live.md",
    ];
    (entries, files)
}

#[test]
fn m12_carry_and_local_only() {
    let (entries, files) = fixture();
    let rc = core(&entries, Some(CONFIG), &files);
    assert!(rc.diagnostics().is_empty(), "{:?}", rc.diagnostics());
    let PublishFiles { carry, local_only } = rc.publish_view().unwrap();
    assert_eq!(
        carry,
        [
            "_source/_site/config.toml",
            "_source/_site/modules.lock",
            "_source/blog/a.png",
            "_source/blog/hero.jpg",
            "_source/blog/live.md",
            "_source/blog/my c.png",
            "_source/index.md",
            "_source/media/cover.png",
        ]
    );
    assert_eq!(
        local_only,
        [
            "_source/abs.png",
            "_source/blog/draft.md",
            "_source/blog/secret.png",
            "_source/blog/unused.png",
            "_source/media/other.png",
            "_source/outside.png",
            // `../shared/b.png` leaves the entry's directory (R6, 04 M8).
            "_source/shared/b.png",
        ]
    );
}

#[test]
fn t4_7_draft_entry_and_draft_only_media_are_absent() {
    let (entries, files) = fixture();
    let view = core(&entries, None, &files).publish_view().unwrap();
    assert!(
        !view
            .carry
            .iter()
            .any(|f| f.contains("draft") || f.contains("secret"))
    );
    assert!(
        view.local_only
            .contains(&"_source/blog/draft.md".to_owned())
    );
    // Without a config, the default image is not carried.
    assert!(
        view.local_only
            .contains(&"_source/media/cover.png".to_owned())
    );
}

#[test]
fn t4_7_live_entry_marked_draft_disappears() {
    let (mut entries, files) = fixture();
    let rc = core(&entries, Some(CONFIG), &files);
    assert!(
        rc.publish_view()
            .unwrap()
            .carry
            .contains(&"_source/blog/live.md".to_owned())
    );
    entries[0].1 = entries[0].1.replacen("+++\n", "+++\ndraft = true\n", 1);
    let rc = core(&entries, Some(CONFIG), &files);
    let view = rc.publish_view().unwrap();
    for gone in [
        "_source/blog/live.md",
        "_source/blog/hero.jpg",
        "_source/blog/a.png",
    ] {
        assert!(!view.carry.contains(&gone.to_owned()), "{gone}");
        assert!(view.local_only.contains(&gone.to_owned()), "{gone}");
    }
    // The same through a delta.
    let mut rc = core(&fixture().0, Some(CONFIG), &files);
    let delta = json!({"version": 1, "ops": [
        {"op": "put-entry", "path": "_source/blog/live.md", "source": entries[0].1}]});
    rc.apply_delta(delta.to_string().as_bytes()).unwrap();
    assert_eq!(rc.publish_view().unwrap(), view);
}

#[test]
fn dec20_d10_default_image_is_carried() {
    let rc = core(
        &[("_source/index.md", entry("id = \"home\"\n", "Hi."))],
        Some(CONFIG),
        &["_source/media/cover.png", "_source/media/other.png"],
    );
    let view = rc.publish_view().unwrap();
    assert_eq!(view.carry, ["_source/index.md", "_source/media/cover.png"]);
    assert_eq!(view.local_only, ["_source/media/other.png"]);
}

#[test]
fn m12_fails_closed_on_a_wrongly_typed_draft() {
    let (mut entries, files) = fixture();
    entries[1].1 = entries[1].1.replace("draft = true", "draft = \"yes\"");
    let err = core(&entries, Some(CONFIG), &files)
        .publish_view()
        .unwrap_err();
    assert_eq!(err.len(), 1);
    assert_eq!(err[0].code, "E-HEADER-TYPE");
    assert!(err[0].message.starts_with("_source/blog/draft.md: "));
    // An envelope error fails closed too.
    entries[1].1 = "::: title\nT\n:::\n".to_owned();
    let err = core(&entries, Some(CONFIG), &files)
        .publish_view()
        .unwrap_err();
    assert_eq!(err[0].code, "E-ENV");
    // No snapshot: no view.
    assert!(RenderCore::new().publish_view().is_err());
}

/// An entry over the source cap still has its envelope and header
/// checked, so the publish view fails closed on it as on any other entry
/// (04 M12(a); phase 08 decision D; security review of phase 08).
#[test]
fn m12_fails_closed_on_an_oversized_entry() {
    let pad = "x".repeat(render_core::annotate::MAX_SOURCE_BYTES);
    let (mut entries, files) = fixture();
    entries[1].1 = entries[1]
        .1
        .replace("draft = true", "draft = \"yes\"")
        .replace("::: body\n", &format!("::: body\n{pad}\n"));
    let err = core(&entries, Some(CONFIG), &files)
        .publish_view()
        .unwrap_err();
    // Its `draft` flag can't be read, so it isn't known to be a draft, and
    // its size blocks too (DEC-24).
    let codes: Vec<&str> = err.iter().map(|d| d.code.as_str()).collect();
    assert_eq!(codes, ["E-HEADER-TYPE", "E-BUDGET"], "{err:?}");
    assert!(
        err.iter()
            .all(|d| d.message.starts_with("_source/blog/draft.md: "))
    );
    // An unclosed front matter fails closed too.
    entries[1].1 = format!("+++\nid = \"draft\"\n::: title\nT\n:::\n::: body\n{pad}\n:::\n");
    let err = core(&entries, Some(CONFIG), &files)
        .publish_view()
        .unwrap_err();
    assert_eq!(err[0].code, "E-ENV", "{err:?}");
    // A well-formed draft over the cap stays a draft: not carried.
    let (mut entries, files) = fixture();
    entries[1].1 = entries[1]
        .1
        .replace("::: body\n", &format!("::: body\n{pad}\n"));
    let view = core(&entries, Some(CONFIG), &files).publish_view().unwrap();
    assert!(
        !view.carry.iter().any(|f| f.ends_with("draft.md")),
        "{:?}",
        view.carry
    );
    // Its media weren't read, and stay local (security review of DEC-24).
    assert!(
        view.local_only
            .contains(&"_source/blog/secret.png".to_owned()),
        "{:?}",
        view.local_only
    );
}

/// A published entry over a budget can't be rendered, and its parts,
/// notes included, weren't read for media: the publish view fails closed
/// on it, naming the file (04 M12(a); DEC-24). A draft over the cap stays
/// local, as above.
#[test]
fn dec24_fails_closed_on_a_published_entry_over_a_budget() {
    let pad = "x".repeat(render_core::annotate::MAX_SOURCE_BYTES);
    let (mut entries, files) = fixture();
    entries[0].1 = entries[0]
        .1
        .replace("::: body\n", &format!("::: body\n{pad}\n"));
    let err = core(&entries, Some(CONFIG), &files)
        .publish_view()
        .unwrap_err();
    assert_eq!(err.len(), 1, "{err:?}");
    assert_eq!(err[0].code, "E-BUDGET");
    assert!(
        err[0].message.starts_with("_source/blog/live.md: "),
        "{err:?}"
    );
    // Over the cap through its notes: the same.
    let (mut entries, files) = fixture();
    entries[0]
        .1
        .push_str(&format!("::: notes\n[^a]: {pad}\n:::\n"));
    let err = core(&entries, Some(CONFIG), &files)
        .publish_view()
        .unwrap_err();
    assert_eq!(err[0].code, "E-BUDGET", "{err:?}");
    // Over the table-cell cap, a padded table of 49 KiB: the same, and the
    // site loads (DEC-24 follow-up).
    let (mut entries, files) = fixture();
    let table = format!(
        "|{}\n|{}\n{}",
        "a|".repeat(64),
        "-|".repeat(64),
        "x\n".repeat(4095)
    );
    entries[0].1 = entries[0]
        .1
        .replace("::: body\n", &format!("::: body\n{}\n", table.repeat(6)));
    let err = core(&entries, Some(CONFIG), &files)
        .publish_view()
        .unwrap_err();
    let codes: Vec<&str> = err.iter().map(|d| d.code.as_str()).collect();
    assert_eq!(codes, ["E-BUDGET"], "{err:?}");
    // Over another budget, block nesting deeper than 32: the same.
    let (mut entries, files) = fixture();
    let deep = format!("{}a", "> ".repeat(33));
    entries[0].1 = entries[0]
        .1
        .replace("::: body\n", &format!("::: body\n{deep}\n\n"));
    let err = core(&entries, Some(CONFIG), &files)
        .publish_view()
        .unwrap_err();
    let codes: Vec<&str> = err.iter().map(|d| d.code.as_str()).collect();
    assert_eq!(codes, ["E-BUDGET"], "{err:?}");
    assert!(
        err[0].message.starts_with("_source/blog/live.md: "),
        "{err:?}"
    );
}

#[test]
fn m12_media_in_notes_are_carried() {
    let src = "::: title\nT\n:::\n::: body\nB[]{ann-start=a}x[]{ann-end=a}\n:::\n\
               ::: notes\n[^a]: See ![n](note.png).\n\n[^b]: ![m](more.png)\n:::\n";
    let rc = core(
        &[("_source/index.md", src.to_owned())],
        None,
        &["_source/note.png", "_source/more.png", "_source/other.png"],
    );
    let view = rc.publish_view().unwrap();
    assert_eq!(
        view.carry,
        ["_source/index.md", "_source/more.png", "_source/note.png"]
    );
    assert_eq!(view.local_only, ["_source/other.png"]);
}

/// Spec §7.5 (phase 10 decision, the user, 2026-12-15): a placed excerpt's
/// `copy` file is carried like an image, so the published page's image
/// isn't broken (04 M12(a)). An `omit` item's file, a `copy` item no
/// element uses (phase 10 security review), and the files of a capture
/// that isn't placed stay local.
#[test]
fn m12_placed_excerpt_copies_are_carried() {
    let capture = |id: &str, file: &str| {
        format!(
            "[{id}]\nref = \"essay2025\"\nsource = \"https://example.org/essay\"\n\
             captured = 2026-12-10T14:03:00Z\n\
             html = '''<p>The margin is where readers think.</p>\
             <img src=\"https://example.org/{file}\" alt=\"A margin\">\
             <img src=\"https://example.org/ad.png\" alt=\"Ad\">'''\n\n\
             [{id}.selector.quote]\nexact = \"is where readers think\"\n\n\
             [[{id}.media]]\nsrc = \"https://example.org/{file}\"\nchoice = \"copy\"\n\
             file = \"{file}\"\n\n\
             [[{id}.media]]\nsrc = \"https://example.org/ad.png\"\nchoice = \"omit\"\n\n\
             [[{id}.media]]\nsrc = \"https://example.org/old.png\"\nchoice = \"copy\"\n\
             file = \"{id}-unused.png\"\n\n"
        )
    };
    let src = format!(
        "+++\nid = \"ex\"\n+++\n::: title\nT\n:::\n::: body\nAs one essay puts it:\n\n\
         ![](ex:q1)\n:::\n::: references\n[essay2025]\ntype = \"webpage\"\n\
         title = \"Thinking in the Margin\"\nURL = \"https://example.org/essay\"\n:::\n\
         ::: excerpts\n{}{}:::\n",
        capture("q1", "q1-fig1.png"),
        capture("q2", "q2-fig1.png"),
    );
    let rc = core(
        &[("_source/blog/ex.md", src)],
        None,
        &[
            "_source/blog/q1-fig1.png",
            "_source/blog/q2-fig1.png",
            "_source/blog/ad.png",
            "_source/blog/q1-unused.png",
        ],
    );
    let view = rc.publish_view().unwrap();
    assert_eq!(
        view.carry,
        ["_source/blog/ex.md", "_source/blog/q1-fig1.png"]
    );
    assert_eq!(
        view.local_only,
        [
            "_source/blog/ad.png",
            "_source/blog/q1-unused.png",
            "_source/blog/q2-fig1.png"
        ]
    );
}
