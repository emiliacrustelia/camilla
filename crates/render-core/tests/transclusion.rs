#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Same-site transclusion (TR1–TR6; spec §7.1, §7.2; 01 §3.3, §5.1): the
//! SiteIndex's anchors and inbound references, `transclusion.embed`, body
//! embeds and `fragments.json`.

use render_core::transclude::W_TX_MISSING;
use render_core::{Caller, InboundKind, Origin, RenderCore};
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

/// `path|id|anchor` of each embed, `path|id|link` of each link.
fn inbound(rc: &RenderCore, id: &str, anchor: Option<&str>) -> Vec<String> {
    rc.inbound(id, anchor)
        .into_iter()
        .map(|i| {
            let how = match (i.kind, i.anchor) {
                (InboundKind::Embed, Some(a)) => a,
                (InboundKind::Link, None) => "link".to_owned(),
                other => panic!("{other:?}"),
            };
            format!("{}|{}|{how}", i.path, i.id.unwrap_or_default())
        })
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

/// A site whose base URL is `https://example.org/`, with a target post
/// `t` that moved from `blog/old` and `blog/older`, and `rest`.
fn linking(profile: &str, target: (&str, &str), rest: &[(&str, String)]) -> RenderCore {
    let mut entries = vec![json!({"path": target.0, "source": entry(target.1, "Text.")})];
    entries.extend(rest.iter().map(|(p, s)| json!({"path": p, "source": s})));
    let mut rc = RenderCore::new();
    rc.load(
        &serde_json::to_vec(&json!({
            "version": 1, "profile": profile, "entries": entries, "files": [],
            "config": "url = \"https://example.org/\"\ntitle = \"T\"\nlang = \"en\"\n\
                       citation-style = \"apa\"\n",
        }))
        .unwrap(),
    )
    .unwrap();
    rc
}

/// Entry `id` with one link to `dest`.
fn link(id: &str, dest: &str) -> String {
    entry(&format!("id = \"{id}\"\n"), &format!("See [x]({dest})."))
}

const TARGET: (&str, &str) = (
    "_source/blog/t.md",
    "id = \"t\"\naliases = [\"blog/older\", \"blog/old\"]\n",
);

/// TR6, DEC-35 (01 §3.3): `inbound` lists `entry:` links in every part, each
/// entry once, also to an entry that doesn't exist; an entry's links to
/// itself, and what only looks like the ID, are left out. With an anchor
/// only embeds count.
#[test]
fn tr6_inbound_lists_entry_links() {
    let parts = |id: &str, title: &str, subtitle: &str, note: &str| {
        format!(
            "+++\nid = \"{id}\"\n+++\n::: title\n{title}\n:::\n::: subtitle\n{subtitle}\n:::\n\
             ::: body\nA []{{ann-start=n}}b[]{{ann-end=n}}\n:::\n::: notes\n[^n]: {note}\n:::\n"
        )
    };
    let own = entry(
        "id = \"self\"\n",
        "[me](entry:self) [t](entry:t) [t](entry:t#a) <entry:t>",
    );
    let rc = linking(
        "editor",
        TARGET,
        &[
            ("_source/a1.md", link("a1", "entry:t")),
            ("_source/a2.md", link("a2", "entry:t#sec")),
            ("_source/a3.md", parts("a3", "T [x](entry:t)", "S", "N")),
            ("_source/a4.md", parts("a4", "T", "S [x](entry:t)", "N")),
            ("_source/a5.md", parts("a5", "T", "S", "N [x](entry:t)")),
            ("_source/self.md", own),
            ("_source/z1.md", link("z1", "entry:tt")),
            ("_source/z2.md", link("z2", "https://example.org/entry:t")),
        ],
    );
    assert_eq!(
        inbound(&rc, "t", None),
        [
            "a1|a1|link",
            "a2|a2|link",
            "a3|a3|link",
            "a4|a4|link",
            "a5|a5|link",
            "self|self|link"
        ]
    );
    assert_eq!(inbound(&rc, "tt", None), ["z1|z1|link"]);
    assert!(inbound(&rc, "self", None).is_empty());
    assert!(inbound(&rc, "t", Some("sec")).is_empty());
}

/// TR6, DEC-35: addresses on this site that lead to the entry count, page-
/// relative, rooted or full, the current one and the former ones; an address
/// that another post has taken over leads there.
#[test]
fn tr6_inbound_lists_current_and_former_addresses() {
    let leads = [
        "../blog/t/",
        "../blog/t/index.html#x",
        "../blog/old/",
        "../blog/older",
        "/blog/t/",
        "https://example.org/blog/t/",
        "https://EXAMPLE.org/blog/old/?q=1",
    ];
    for dest in leads {
        let rc = linking("editor", TARGET, &[("_source/a.md", link("a", dest))]);
        assert_eq!(inbound(&rc, "t", None), ["a|a|link"], "{dest}");
    }
    for dest in [
        "../blog/other/",
        "https://example.com/blog/t/",
        "https://example.org/blog/t.pdf",
        "mailto:blog@example.org",
        "#t",
    ] {
        let rc = linking("editor", TARGET, &[("_source/a.md", link("a", dest))]);
        assert!(inbound(&rc, "t", None).is_empty(), "{dest}");
    }
    let taken = [
        ("_source/a.md", link("a", "../blog/old/")),
        ("_source/b.md", link("b", "../blog/older/")),
        ("_source/blog/old.md", entry("id = \"new\"\n", "Text.")),
        (
            "_source/c.md",
            entry("id = \"u\"\naliases = [\"blog/older\"]\n", "Text."),
        ),
    ];
    let rc = linking("editor", TARGET, &taken);
    assert_eq!(inbound(&rc, "new", None), ["a|a|link"]);
    // Two posts forward from it: the newer one, by ID, gets it.
    assert_eq!(inbound(&rc, "u", None), ["b|b|link"]);
    assert!(inbound(&rc, "t", None).is_empty());
}

/// DEC-35: drafts are listed, in the drafts' folder too, and links to a
/// draft are; a publish snapshot leaves drafts out (T4.7).
#[test]
fn tr6_inbound_includes_drafts() {
    let rest = [
        ("_source/_drafts/d1/entry.md", link("d1", "entry:t")),
        (
            "_source/d2.md",
            entry("id = \"d2\"\ndraft = true\n", "[x](../blog/t/)"),
        ),
        ("_source/p.md", link("p", "entry:d1")),
    ];
    let rc = linking("editor", TARGET, &rest);
    assert_eq!(
        inbound(&rc, "t", None),
        ["_drafts/d1|d1|link", "d2|d2|link"]
    );
    assert_eq!(inbound(&rc, "d1", None), ["p|p|link"]);
    assert!(inbound(&linking("publish", TARGET, &rest), "t", None).is_empty());
    // A link to the address a draft remembers leads to it once it is
    // published again.
    let draft = (
        "_source/_drafts/t/entry.md",
        "id = \"t\"\naliases = [\"blog/t\"]\n",
    );
    let rc = linking(
        "editor",
        draft,
        &[("_source/a.md", link("a", "../blog/t/"))],
    );
    assert_eq!(inbound(&rc, "t", None), ["a|a|link"]);
}

/// DEC-35: an entry that links and embeds is listed for each, embeds first.
#[test]
fn tr6_inbound_kind_link_or_embed() {
    let both = entry("id = \"a\"\n", "[x](entry:t)\n\n![](tx:t#k)\n\n![](tx:t#j)");
    let rc = linking("editor", TARGET, &[("_source/a.md", both)]);
    assert_eq!(inbound(&rc, "t", None), ["a|a|j", "a|a|k", "a|a|link"]);
    assert_eq!(inbound(&rc, "t", Some("k")), ["a|a|k"]);
}

fn caller(instance: &str) -> Caller {
    Caller {
        module_id: "t.echo".to_owned(),
        instance: Some(instance.to_owned()),
    }
}

fn hash_of(html: &str) -> String {
    let start = html.find("data-tx-hash=\"").expect("a hash") + 14;
    html[start..start + 71].to_owned()
}

/// TR5, 01 §3.3 (phase 11 task 3): `embed` returns `div.tx` with a
/// page-relative `data-tx-src` (05 B9), the anchor, the hash and the copy
/// in the fragment profile; the hash is the copy's.
#[test]
fn tr5_embed_returns_the_copy() {
    let mut rc = core("editor", &site());
    rc.enter_call(caller("b"));
    let html = rc.embed("src", "x").unwrap();
    assert_eq!(
        html,
        format!(
            "<div class=\"tx\" data-tx-entry=\"src\" data-tx-anchor=\"x\" data-tx-src=\"../src/\" \
             data-tx-hash=\"{}\"><p>One <em>two</em>.</p></div>",
            render_core::transclude::hash("<p>One <em>two</em>.</p>")
        )
    );
    assert_eq!(
        rc.embed("src", "y").unwrap(),
        format!(
            "<div class=\"tx\" data-tx-entry=\"src\" data-tx-anchor=\"y\" data-tx-src=\"../src/\" \
             data-tx-hash=\"{}\"><h3>Three</h3></div>",
            render_core::transclude::hash("<h3>Three</h3>")
        )
    );
    assert!(rc.exit_call().is_empty());
    // Outside a call, or for a caller whose instance isn't an entry, the
    // embedding page is the root.
    assert!(
        rc.embed("src", "x")
            .unwrap()
            .contains("data-tx-src=\"blog/src/\"")
    );
    rc.enter_call(caller("notes"));
    assert!(
        rc.embed("src", "x")
            .unwrap()
            .contains("data-tx-src=\"blog/src/\"")
    );
    rc.enter_call(caller("c"));
    assert!(
        rc.embed("src", "x")
            .unwrap()
            .contains("data-tx-src=\"../../blog/src/\"")
    );
    assert!(rc.exit_call().is_empty());
    assert!(rc.exit_call().is_empty());
}

/// TR2, spec §7.2 (phase 11 decisions B, C): a missing entry or anchor, or
/// a draft source, gives the TR2 message in `div.tx` and `W-TX-MISSING` in
/// the open call, with the caller's instance as its entry; the message
/// links to the source page when that page will exist. In the publish
/// profile a draft reads as a missing entry (T4.7).
#[test]
fn tr2_missing_source_message_and_diagnostic() {
    let mut entries = site();
    entries.push((
        "_source/drafts/dr.md",
        entry(
            "id = \"dr\"\nmodule = \"core.blog@1\"\ndraft = true\n",
            "[]{anchor-block=q}Secret.",
        ),
    ));
    let mut rc = core("editor", &entries);
    rc.enter_call(caller("b"));
    let gone = rc.embed("gone", "x").unwrap();
    let no_anchor = rc.embed("src", "nope").unwrap();
    let draft = rc.embed("dr", "q").unwrap();
    assert_eq!(
        gone,
        "<div class=\"tx\" data-tx-entry=\"gone\" data-tx-anchor=\"x\"><p class=\"tx-missing\" \
         role=\"note\">This passage is no longer available.</p></div>"
    );
    assert_eq!(
        no_anchor,
        "<div class=\"tx\" data-tx-entry=\"src\" data-tx-anchor=\"nope\" data-tx-src=\"../src/\">\
         <p class=\"tx-missing\" role=\"note\">This passage is no longer on <a href=\"../src/\">\
         its page</a>.</p></div>"
    );
    assert!(draft.contains("from a draft"), "{draft}");
    assert!(!draft.contains("Secret"), "{draft}");
    let ds = rc.exit_call();
    assert_eq!(ds.len(), 3, "{ds:?}");
    for d in &ds {
        assert_eq!(d.code, W_TX_MISSING);
        assert_eq!(d.severity, render_core::Severity::Warning);
        assert_eq!(d.origin, Origin::RenderCore);
        assert_eq!(d.entry.as_ref().map(|e| e.as_str()), Some("b"));
    }
    assert!(
        ds[1].message.contains("has no anchor 'nope'"),
        "{:?}",
        ds[1]
    );

    let mut publish = core("publish", &entries);
    publish.enter_call(caller("b"));
    let draft = publish.embed("dr", "q").unwrap();
    assert_eq!(draft.replace("dr", "gone").replace("\"q\"", "\"x\""), gone);
    publish.embed("gone", "x").unwrap();
    let ds = publish.exit_call();
    assert_eq!(ds.len(), 2);
    // T4.7: a draft's diagnostic reads as a missing entry's.
    assert_eq!(ds[0].message.replace("dr#q", "gone#x"), ds[1].message);
}

/// TR5 (phase 11 acceptance): the hash changes when the anchored text
/// changes, and only then.
#[test]
fn tr5_hash_follows_the_source_text() {
    let embed = |entries: &[(&str, String)]| {
        let mut rc = core("editor", entries);
        hash_of(&rc.embed("src", "x").unwrap())
    };
    let before = embed(&site());
    let mut outside = site();
    outside[0].1 = outside[0].1.replace("## Three", "## Four");
    assert_eq!(embed(&outside), before);
    let mut inside = site();
    inside[0].1 = inside[0].1.replace("One *two*.", "One *two*!");
    assert_ne!(embed(&inside), before);
    // A delta changes it too: the cache is emptied with the snapshot.
    let mut rc = core("editor", &site());
    assert_eq!(hash_of(&rc.embed("src", "x").unwrap()), before);
    let delta = serde_json::to_vec(&json!({"version": 1, "ops": [
        {"op": "put-entry", "path": "_source/blog/src.md", "source": inside[0].1},
    ]}))
    .unwrap();
    rc.apply_delta(&delta).unwrap();
    assert_ne!(hash_of(&rc.embed("src", "x").unwrap()), before);
}

/// Spec §7.2 (phase 11 task 4): the preview's body embeds carry the copy,
/// or the TR2 message, and keep the annotation attributes (v31).
#[test]
fn tr5_body_embeds_in_the_preview() {
    let mut entries = site();
    entries.push((
        "_source/blog/ann.md",
        String::from(
            "+++\nid = \"ann\"\nmodule = \"core.blog@1\"\n+++\n::: title\nT\n:::\n::: body\n\
             []{ann-start=a}![](tx:src#x)[]{ann-end=a}\n\n![](tx:src#gone)\n:::\n\
             ::: notes\n[^a]: Covers it.\n:::\n",
        ),
    ));
    let mut rc = core("editor", &entries);
    let main = rc.render_preview("ann").unwrap().page.unwrap().main;
    assert!(
        main.contains(&format!(
            "<div class=\"ann-seg tx\" data-ann=\"a\" data-tx-entry=\"src\" data-tx-anchor=\"x\" \
             data-tx-src=\"../src/\" data-tx-hash=\"{}\"><p>One <em>two</em>.</p></div>",
            render_core::transclude::hash("<p>One <em>two</em>.</p>")
        )),
        "{main}"
    );
    assert!(
        main.contains(
            "<div class=\"ann-seg tx\" data-tx-entry=\"src\" data-tx-anchor=\"gone\" \
             data-tx-src=\"../src/\"><p class=\"tx-missing\" role=\"note\">"
        ),
        "{main}"
    );
    // In a call, the preview's W-TX-MISSING goes to it, about the entry.
    rc.enter_call(caller("b"));
    rc.render_preview("ann").unwrap();
    let ds = rc.exit_call();
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0].code, W_TX_MISSING);
    assert_eq!(ds[0].part.as_deref(), Some("body"));
    assert_eq!(ds[0].entry.as_ref().map(|e| e.as_str()), Some("ann"));
}

/// Spec §7.2 (phase 11 task 4): `content.annotated` completes body
/// embeds relative to the caller's instance's page, and reports a missing
/// source in the call; without a snapshot it keeps the placeholder.
#[test]
fn tr5_body_embeds_in_content_annotated() {
    let parts = vec![
        ("title".to_owned(), "T".to_owned()),
        (
            "body".to_owned(),
            "![](tx:src#x)\n\n![](tx:gone#x)".to_owned(),
        ),
    ];
    let mut rc = core("editor", &site());
    rc.enter_call(caller("c"));
    let a = rc.annotated(&parts, None).unwrap();
    assert!(
        a.body.contains("data-tx-src=\"../../blog/src/\""),
        "{}",
        a.body
    );
    assert!(a.body.contains("<p>One <em>two</em>.</p>"), "{}", a.body);
    assert!(a.body.contains("tx-missing"), "{}", a.body);
    let ds = rc.exit_call();
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0].entry.as_ref().map(|e| e.as_str()), Some("c"));
    let bare = RenderCore::new().annotated(&parts, None).unwrap();
    assert!(
        bare.body.contains(render_core::render::TX_PLACEHOLDER),
        "{}",
        bare.body
    );
}

/// Spec §7.2, TR5 (phase 11 task 5): `fragments.json` holds each anchor's
/// `{hash, html}`, keys in order; an entry without anchors has none.
#[test]
fn tr5_fragments_json_shape() {
    let rc = core("editor", &site());
    let json = rc.fragments_json("src").unwrap().expect("anchors");
    let one = "<p>One <em>two</em>.</p>";
    let three = "<h3>Three</h3>";
    let h = render_core::transclude::hash;
    assert_eq!(
        json,
        format!(
            "{{\"x\":{{\"hash\":\"{}\",\"html\":\"<p>One <em>two</em>.</p>\"}},\
             \"y\":{{\"hash\":\"{}\",\"html\":\"<h3>Three</h3>\"}}}}",
            h(one),
            h(three)
        )
    );
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["x"]["html"], one);
    assert_eq!(rc.fragments_json("b").unwrap(), None);
    assert!(rc.fragments_json("gone").is_err());
    // A draft has no fragments.json in the publish profile: it has no page,
    // and its ID is unknown there, like a missing one (T4.7, DEC-28).
    let publish = core("publish", &site());
    let draft = publish.fragments_json("c").unwrap_err();
    let gone = publish.fragments_json("gone").unwrap_err();
    assert_eq!(draft.len(), 1, "{draft:?}");
    assert_eq!(draft[0].code, "E-SNAPSHOT", "{draft:?}");
    assert_eq!(draft[0].message.replace("'c'", "'gone'"), gone[0].message);
}

/// A copy that can't be made (raw HTML deeper than the sanitizer takes)
/// gives its own TR2 message, and the source's other anchors still embed,
/// whichever comes first in the call (04 M6, M9).
#[test]
fn tr2_one_failed_copy_leaves_the_other_anchors() {
    let deep = format!(
        "[]{{anchor-start=deep}}Start.\n\n<div>{}x{}</div>\n\nEnd[]{{anchor-end=deep}}.\n\n\
         []{{anchor-block=ok}}Fine.",
        "<span>".repeat(200),
        "</span>".repeat(200)
    );
    let entries = vec![(
        "_source/blog/deep.md",
        entry("id = \"deep\"\nmodule = \"core.blog@1\"\n", &deep),
    )];
    let mut rc = core("editor", &entries);
    rc.enter_call(caller("b"));
    let failed = rc.embed("deep", "deep").unwrap();
    let ok = rc.embed("deep", "ok").unwrap();
    let ds = rc.exit_call();
    assert!(
        failed.contains(render_core::transclude::COPY_TEXT),
        "{failed}"
    );
    assert!(!failed.contains("<span"), "{failed}");
    assert!(ok.contains("<p>Fine.</p>"), "{ok}");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert!(ds[0].message.contains("can't be made"), "{:?}", ds[0]);
    let err = rc.fragments_json("deep").unwrap_err();
    assert!(err[0].message.starts_with("anchor 'deep': "), "{err:?}");
}

/// Phase 11 security review (TB8): a copy whose range splits raw HTML is
/// balanced on its own, so it can't leave `div.tx` open or close it early,
/// in `embed`, in body embeds and in `fragments.json`; script and handlers
/// in raw HTML don't reach a copy (04 M6, M7).
#[test]
fn tr5_raw_html_in_a_copy_is_balanced() {
    let entries = vec![
        (
            "_source/blog/raw.md",
            entry(
                "id = \"raw\"\nmodule = \"core.blog@1\"\n",
                "[]{anchor-start=open}Before.\n\n<div class=\"note\">\n\nInside \
                 []{anchor-end=open}text.\n\n</div>\n\n[]{anchor-block=close}</div>\n\n\
                 A []{anchor-start=bold}<b>bold[]{anchor-end=bold} text</b> \
                 []{anchor-start=img}<img src=\"x.png\" onerror=\"alert(1)\">[]{anchor-end=img}.",
            ),
        ),
        (
            "_source/blog/page.md",
            entry(
                "id = \"page\"\nmodule = \"core.blog@1\"\n",
                "![](tx:raw#open)\n\n![](tx:raw#close)\n\nAfter.",
            ),
        ),
    ];
    let mut rc = core("editor", &entries);
    let open = rc.embed("raw", "open").unwrap();
    assert!(open.ends_with("</div></div>"), "{open}");
    assert_eq!(
        open.matches("<div").count(),
        open.matches("</div>").count(),
        "{open}"
    );
    let close = rc.embed("raw", "close").unwrap();
    assert_eq!(
        close.matches("<div").count(),
        close.matches("</div>").count(),
        "{close}"
    );
    let bold = rc.embed("raw", "bold").unwrap();
    assert!(bold.contains("<b>bold</b>"), "{bold}");
    let img = rc.embed("raw", "img").unwrap();
    // From the root (no caller), the picture points at the source page's
    // file (phase 13 decision E).
    assert!(img.contains("<img src=\"blog/raw/x.png\">"), "{img}");
    assert!(!img.contains("onerror"), "{img}");
    let main = rc.render_preview("page").unwrap().page.unwrap().main;
    assert!(main.contains("<p>After.</p>"), "{main}");
    let json = rc.fragments_json("raw").unwrap().expect("anchors");
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    for (anchor, f) in v.as_object().unwrap() {
        let html = f["html"].as_str().unwrap();
        assert_eq!(
            html.matches("<div").count(),
            html.matches("</div>").count(),
            "{anchor}: {html}"
        );
        assert!(!html.contains("onerror"), "{anchor}: {html}");
        assert_eq!(f["hash"], render_core::transclude::hash(html));
    }
}

/// Phase 11 security review (04 M9): anchors may overlap, so
/// `fragments.json` is capped at 16 MiB, counted as it is made.
#[test]
fn m9_fragments_json_is_capped() {
    let starts: String = (0..20)
        .map(|i| format!("[]{{anchor-start=a{i}}}"))
        .collect();
    let ends: String = (0..20).map(|i| format!("[]{{anchor-end=a{i}}}")).collect();
    let body = format!("{starts}{}{ends}", "word ".repeat(180_000));
    let entries = vec![(
        "_source/blog/big.md",
        entry("id = \"big\"\nmodule = \"core.blog@1\"\n", &body),
    )];
    let rc = core("editor", &entries);
    let err = rc.fragments_json("big").unwrap_err();
    assert_eq!(err.len(), 1, "{err:?}");
    assert_eq!(err[0].code, "E-BUDGET");
}

/// 04 M9 (phase 11 security re-review): JSON escapes can make
/// `fragments.json` longer than its HTML; past 16 MiB of JSON it is
/// `E-BUDGET` even when the HTML fits.
#[test]
fn m9_fragments_json_escapes_count_toward_the_cap() {
    let starts: String = (0..14)
        .map(|i| format!("[]{{anchor-start=a{i}}}"))
        .collect();
    let ends: String = (0..14).map(|i| format!("[]{{anchor-end=a{i}}}")).collect();
    // Each tab is two bytes in JSON.
    let body = format!("{starts}x{}{ends}", "a\t".repeat(450_000));
    let entries = vec![(
        "_source/blog/tabs.md",
        entry("id = \"tabs\"\nmodule = \"core.blog@1\"\n", &body),
    )];
    let mut rc = core("editor", &entries);
    let copy = rc.embed("tabs", "a0").unwrap();
    assert!(copy.matches('\t').count() > 400_000, "tabs kept");
    assert!(14 * copy.len() <= 16 * 1024 * 1024, "the HTML fits");
    let err = rc.fragments_json("tabs").unwrap_err();
    assert_eq!(err.len(), 1, "{err:?}");
    assert_eq!(err[0].code, "E-BUDGET");
}

/// T4.7 (phase 11 security review): a draft has no `fragments.json` in
/// any profile; in the publish profile, `content.annotated`'s body embed of
/// a draft shows the generic message, and neither it nor `W-TX-MISSING`
/// says that the source is a draft.
#[test]
fn t4_7_drafts_stay_out_of_copies() {
    let mut entries = site();
    entries.push((
        "_source/drafts/dr.md",
        entry(
            "id = \"dr\"\nmodule = \"core.blog@1\"\ndraft = true\n",
            "[]{anchor-block=q}Secret.",
        ),
    ));
    assert_eq!(core("editor", &entries).fragments_json("dr").unwrap(), None);
    let parts = vec![
        ("title".to_owned(), "T".to_owned()),
        ("body".to_owned(), "![](tx:dr#q)".to_owned()),
    ];
    let mut rc = core("publish", &entries);
    rc.enter_call(caller("b"));
    let a = rc.annotated(&parts, None).unwrap();
    assert!(
        a.body.contains(render_core::transclude::MISSING_TEXT),
        "{}",
        a.body
    );
    assert!(
        !a.body.contains("Secret") && !a.body.contains("draft"),
        "{}",
        a.body
    );
    let ds = rc.exit_call();
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0].code, W_TX_MISSING);
    assert!(!ds[0].message.contains("draft"), "{}", ds[0].message);
}
