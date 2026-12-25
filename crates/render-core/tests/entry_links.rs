#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Links to the author's own entries (spec §7.9; DEC-35, R4; 04 T4.7):
//! `entry:ID` links, addresses written by hand, and both in transclusion
//! copies.

use render_core::links::W_LINK_MISSING;
use render_core::{Caller, Diagnostic, Profile, RenderCore};
use serde_json::json;

/// An entry file: header lines, title and body.
fn entry(front: &str, title: &str, body: &str) -> String {
    format!("+++\n{front}+++\n::: title\n{title}\n:::\n::: body\n{body}\n:::\n")
}

/// `rest` with a target post, a draft at an address, a draft in the
/// drafts' folder and the home page.
fn core(profile: &str, rest: &[(&str, String)]) -> RenderCore {
    let mut entries: Vec<_> = [
        ("_source/index.md", entry("id = \"home\"\n", "Home", "Hi.")),
        (
            "_source/blog/maps.md",
            entry(
                "id = \"maps\"\naliases = [\"blog/no-maps\", \"notes/old\"]\n",
                "Maps",
                "Text.",
            ),
        ),
        (
            "_source/blog/idea.md",
            entry("id = \"idea\"\ndraft = true\n", "Idea", "Text."),
        ),
        (
            "_source/_drafts/d1/entry.md",
            entry("id = \"d1\"\naliases = [\"blog/was-live\"]\n", "D", "Text."),
        ),
    ]
    .into_iter()
    .collect();
    entries.extend(rest.iter().cloned());
    let entries: Vec<_> = entries
        .iter()
        .map(|(p, s)| json!({"path": p, "source": s}))
        .collect();
    let mut rc = RenderCore::new();
    rc.load(
        &serde_json::to_vec(&json!({
            "version": 1, "profile": profile, "entries": entries, "files": [],
        }))
        .unwrap(),
    )
    .unwrap();
    rc
}

fn caller(instance: &str) -> Caller {
    Caller {
        module_id: "core.blog".to_owned(),
        instance: Some(instance.to_owned()),
    }
}

/// `content.annotated` of entry `id`, as its module calls it: the whole
/// markup and the diagnostics.
fn annotated(rc: &mut RenderCore, id: &str, parts: &[(&str, &str)]) -> (String, Vec<Diagnostic>) {
    let parts: Vec<(String, String)> = parts
        .iter()
        .map(|(n, s)| ((*n).to_owned(), (*s).to_owned()))
        .collect();
    rc.enter_call(caller(id));
    let a = rc.annotated(&parts, None).unwrap();
    let notes = rc.exit_call();
    (format!("{}\n{}\n{}", a.header, a.body, a.notes), notes)
}

/// The body of entry `a`, at `path`, with `body` as its Markdown.
fn body_at(profile: &str, path: &str, body: &str) -> (String, Vec<Diagnostic>) {
    let mut rc = core(profile, &[(path, entry("id = \"a\"\n", "A", body))]);
    annotated(&mut rc, "a", &[("title", "A"), ("body", body)])
}

fn codes(ds: &[Diagnostic]) -> Vec<&str> {
    ds.iter().map(|d| d.code.as_str()).collect()
}

/// Spec §7.9: with a site loaded, an `entry:` link is the page-relative URL
/// of the entry's page, from any page, a draft's included.
#[test]
fn dec35_entry_link_is_page_relative() {
    for (path, url) in [
        ("_source/blog/a.md", "../maps/"),
        ("_source/blog/x/a.md", "../../maps/"),
        ("_source/about.md", "../blog/maps/"),
        ("_source/_drafts/a/entry.md", "../../blog/maps/"),
    ] {
        let (html, notes) = body_at("editor", path, "See [maps](entry:maps \"More\").");
        let want = format!("See <a href=\"{url}\" title=\"More\">maps</a>.");
        assert!(html.contains(&want), "{path}: {html}");
        assert!(notes.is_empty(), "{path}: {notes:?}");
    }
    let (html, _) = body_at("publish", "_source/blog/a.md", "[Home](entry:home)");
    assert!(html.contains("<a href=\"../../\">Home</a>"), "{html}");
    let (html, _) = body_at("publish", "_source/blog/a.md", "<entry:maps>");
    assert!(
        html.contains("<a href=\"../maps/\">entry:maps</a>"),
        "{html}"
    );
}

/// R4, DEC-35: the link follows the entry to its new address.
#[test]
fn dec35_entry_link_follows_a_move() {
    let body = "[maps](entry:maps)";
    let mut rc = core(
        "publish",
        &[("_source/a.md", entry("id = \"a\"\n", "A", body))],
    );
    let parts = [("title", "A"), ("body", body)];
    assert!(
        annotated(&mut rc, "a", &parts)
            .0
            .contains("href=\"../blog/maps/\"")
    );
    let moved = json!({"version": 1, "ops": [
        {"op": "remove-entry", "path": "_source/blog/maps.md"},
        {"op": "put-entry", "path": "_source/walks/lost.md",
         "source": entry("id = \"maps\"\n", "Maps", "Text.")},
    ]});
    rc.apply_delta(moved.to_string().as_bytes()).unwrap();
    assert!(
        annotated(&mut rc, "a", &parts)
            .0
            .contains("href=\"../walks/lost/\"")
    );
}

/// Spec §7.9: the fragment is kept, and an entry can link to its own page.
#[test]
fn dec35_fragment_kept() {
    let (html, notes) = body_at(
        "publish",
        "_source/blog/a.md",
        "[b](entry:maps#sec-two) [c](entry:a#top) [d](entry:maps#)",
    );
    assert!(
        html.contains("<a href=\"../maps/#sec-two\">b</a>"),
        "{html}"
    );
    assert!(html.contains("<a href=\"./#top\">c</a>"), "{html}");
    assert!(html.contains("<a href=\"../maps/\">d</a>"), "{html}");
    assert!(notes.is_empty(), "{notes:?}");
    // A draft's links to itself work in its preview.
    let (html, notes) = body_at("editor", "_source/_drafts/a/entry.md", "[c](entry:a#top)");
    assert!(html.contains("<a href=\"./#top\">c</a>"), "{html}");
    assert!(notes.is_empty(), "{notes:?}");
}

/// Spec §7.9: a link is allowed wherever links are: the title, the
/// subtitle, the body and the notes; and in `content.markdown`.
#[test]
fn dec35_link_in_title_and_notes() {
    let mut rc = core(
        "publish",
        &[("_source/blog/a.md", entry("id = \"a\"\n", "A", "B"))],
    );
    let parts = [
        ("title", "On [maps](entry:maps)"),
        ("subtitle", "And [home](entry:home)"),
        ("body", "One []{ann-start=n}two[]{ann-end=n}."),
        (
            "notes",
            "[^n]: See [maps](entry:maps#x) and [gone](entry:gone).",
        ),
    ];
    let (html, notes) = annotated(&mut rc, "a", &parts);
    for want in [
        "<a href=\"../maps/\">",
        "<a href=\"../../\">",
        "See <a href=\"../maps/#x\">maps</a> and <a>gone</a>.",
    ] {
        assert!(html.contains(want), "{want}: {html}");
    }
    assert_eq!(codes(&notes), [W_LINK_MISSING]);
    for profile in [
        Profile::Block,
        Profile::Note,
        Profile::Inline,
        Profile::Fragment,
    ] {
        rc.enter_call(caller("a"));
        let html = rc
            .markdown("[maps](entry:maps) [gone](entry:gone)", profile, None)
            .unwrap();
        let notes = rc.exit_call();
        assert!(
            html.contains("<a href=\"../maps/\">maps</a> <a>gone</a>"),
            "{html}"
        );
        assert_eq!(codes(&notes), [W_LINK_MISSING]);
    }
}

/// Spec §7.9, §3.2: when the target isn't on the site the `<a>` keeps its
/// place without an `href`, so the segments and annotations are the same
/// as with the link.
#[test]
fn dec35_missing_target_keeps_words_and_segments() {
    let render = |dest: &str| {
        let body = format!(
            "One []{{ann-start=n}}two [three *four*]({dest} \"T\") five[]{{ann-end=n}} \
             [again]({dest})."
        );
        let mut rc = core(
            "publish",
            &[("_source/blog/a.md", entry("id = \"a\"\n", "A", &body))],
        );
        annotated(
            &mut rc,
            "a",
            &[("title", "A"), ("body", &body), ("notes", "[^n]: N.")],
        )
    };
    let (there, none) = render("entry:maps");
    let (gone, notes) = render("entry:gone");
    assert!(none.is_empty(), "{none:?}");
    assert!(there.contains("three"), "{there}");
    assert_eq!(
        there
            .replace("<a href=\"../maps/\" title=\"T\">", "<a>")
            .replace("<a href=\"../maps/\">", "<a>"),
        gone
    );
    // Once for the two links to it, as a warning.
    assert_eq!(codes(&notes), [W_LINK_MISSING]);
    assert!(!notes[0].is_error());
    assert_eq!(notes[0].entry.as_ref().unwrap().as_str(), "a");
    // An ID that can't be one is missing too.
    let (html, notes) = body_at("publish", "_source/a.md", "[x](entry:Not-An-ID)");
    assert!(html.contains("<a>x</a>"), "{html}");
    assert_eq!(codes(&notes), [W_LINK_MISSING]);
}

/// 04 T4.7: in the publish profile the page and the warning read alike for
/// a draft, wherever its file is, and an entry that doesn't exist. The
/// editor says which it is.
#[test]
fn t4_7_draft_and_missing_read_alike() {
    let read = |profile: &str, dest: &str| {
        let (html, notes) = body_at(profile, "_source/blog/a.md", &format!("[x]({dest})"));
        assert!(html.contains("<a>x</a>"), "{dest}: {html}");
        assert_eq!(codes(&notes), [W_LINK_MISSING], "{dest}");
        notes[0].message.replace(dest, "DEST")
    };
    let gone = read("publish", "entry:gone");
    for dest in ["entry:idea", "entry:d1", "../idea/", "../nothing/"] {
        assert_eq!(read("publish", dest), gone, "{dest}");
    }
    assert!(!gone.contains("draft"), "{gone}");
    assert!(read("editor", "entry:idea").contains("draft"));
    assert!(read("editor", "entry:d1").contains("draft"));
    assert!(read("editor", "../idea/").contains("draft"));
    assert!(!read("editor", "entry:gone").contains("draft"));
}

/// Spec §7.9: with no site loaded the destination is written as it stands.
#[test]
fn dec35_no_site_leaves_destination() {
    let mut rc = RenderCore::new();
    let html = rc
        .markdown("[x](entry:maps#a) [y](../nothing/)", Profile::Block, None)
        .unwrap();
    assert!(html.contains("<a href=\"entry:maps#a\">x</a>"), "{html}");
    assert!(html.contains("<a href=\"../nothing/\">y</a>"), "{html}");
}

/// Spec §7.9 and decision C (2026-12-25): a page-relative address written
/// by hand stays when a page is there, now or through a former address of
/// a post, and loses its link when none is. A full web address, a rooted
/// one and a place on the page stay. A draft without an address keeps its
/// relative addresses.
#[test]
fn dec35_handwritten_address_without_page() {
    let kept = [
        "../maps/",
        "../maps",
        "../maps/#x",
        "../maps/index.html",
        "../../",
        "../no-maps/",
        "../../notes/old/",
        "./",
        "#here",
        "/blog/nothing/",
        "https://example.org/blog/nothing/",
        "mailto:a@example.org",
    ];
    for dest in kept {
        let (html, notes) = body_at("publish", "_source/blog/a.md", &format!("[x]({dest})"));
        assert!(
            html.contains(&format!("<a href=\"{dest}\">x</a>")),
            "{html}"
        );
        assert!(notes.is_empty(), "{dest}: {notes:?}");
    }
    // A draft's former address doesn't forward.
    for dest in ["../nothing/", "../was-live/", "../../../up/", "maps/"] {
        let (html, notes) = body_at("publish", "_source/blog/a.md", &format!("[x]({dest})"));
        assert!(html.contains("<a>x</a>"), "{dest}: {html}");
        assert_eq!(codes(&notes), [W_LINK_MISSING], "{dest}");
    }
    let (html, notes) = body_at("editor", "_source/_drafts/a/entry.md", "[x](../nothing/)");
    assert!(html.contains("<a href=\"../nothing/\">x</a>"), "{html}");
    assert!(notes.is_empty(), "{notes:?}");
}

/// Spec §7.9: a link to a file isn't covered.
#[test]
fn dec35_file_link_untouched() {
    for dest in ["paper.pdf", "../files/paper.pdf#p2", "../../feed.xml"] {
        let (html, notes) = body_at("publish", "_source/blog/a.md", &format!("[x]({dest})"));
        assert!(
            html.contains(&format!("<a href=\"{dest}\">x</a>")),
            "{html}"
        );
        assert!(notes.is_empty(), "{dest}: {notes:?}");
    }
}

/// Spec §7.9, §7.1: in a transclusion copy a link to a page is rebased as
/// pictures are, so it leads where it does on the source page; the source's
/// `fragments.json` keeps it relative to the source page, and the hash is
/// that copy's (TR5). Other links stay (phase 28).
#[test]
fn dec35_link_in_copy_is_rebased() {
    let source = "[]{anchor-start=k}[m](entry:maps#s) [h](../maps/) [g](entry:gone) \
                  [f](paper.pdf) [w](https://example.org/) [o](#here)[]{anchor-end=k}";
    let mut rc = core(
        "publish",
        &[
            ("_source/blog/src.md", entry("id = \"src\"\n", "S", source)),
            (
                "_source/about.md",
                entry("id = \"a\"\n", "A", "![](tx:src#k)"),
            ),
        ],
    );
    let (html, notes) = annotated(&mut rc, "a", &[("title", "A"), ("body", "![](tx:src#k)")]);
    let rest = "<a>g</a> <a href=\"paper.pdf\">f</a> \
                <a href=\"https://example.org/\">w</a> <a href=\"#here\">o</a>";
    let want = format!(
        "<p><a href=\"../blog/src/../maps/#s\">m</a> \
         <a href=\"../blog/src/../maps/\">h</a> {rest}</p>"
    );
    assert!(html.contains(&want), "{html}");
    // The source page reports its links, not every page with a copy.
    assert!(notes.is_empty(), "{notes:?}");
    let json = rc.fragments("src").unwrap().unwrap();
    let json: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(
        json["k"]["html"],
        format!("<p><a href=\"../maps/#s\">m</a> <a href=\"../maps/\">h</a> {rest}</p>")
    );
    let hash = json["k"]["hash"].as_str().unwrap();
    assert!(html.contains(&format!("data-tx-hash=\"{hash}\"")), "{html}");
}

/// 04 M9: a page of many dead links reports a bounded number of them.
#[test]
fn m9_dead_links_are_reported_up_to_a_cap() {
    let body: String = (0..500).map(|i| format!("[x](entry:g{i}) ")).collect();
    let (html, notes) = body_at("publish", "_source/a.md", &body);
    assert_eq!(html.matches("<a>x</a>").count(), 500);
    assert_eq!(notes.len(), 100);
    assert!(notes.last().unwrap().message.contains("aren't listed"));
}
