#![allow(clippy::unwrap_used, clippy::expect_used)]
//! `editor.check-address` and `editor.suggest-address` (01 §3.5, §5.1; R4,
//! DEC-35).

use proptest::prelude::*;
use render_core::{AddressState, RenderCore};
use serde_json::json;

use AddressState::{Forwards, Free, InUse, Refused, Remembered};

/// An entry file with `id`, `aliases` and more header lines.
fn entry(id: &str, aliases: &[&str], more: &str) -> String {
    let aliases = if aliases.is_empty() {
        String::new()
    } else {
        format!("aliases = {}\n", json!(aliases))
    };
    format!(
        "+++\nid = \"{id}\"\n{aliases}{more}+++\n::: title\nThe *{id}* post\n:::\n\
         ::: body\nText.\n:::\n"
    )
}

fn draft(id: &str) -> String {
    format!("_source/_drafts/{id}/entry.md")
}

fn core(profile: &str, entries: &[(String, String)]) -> RenderCore {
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

/// The home page; `m`, a post that moved here from two addresses; `r`, a
/// draft that remembers `blog/was-r` and was at `blog/before` earlier; and
/// `h`, a draft made by hand at an ordinary path.
fn site() -> RenderCore {
    core(
        "editor",
        &[
            ("_source/index.md".to_owned(), entry("home", &[], "")),
            (
                "_source/blog/maps.md".to_owned(),
                entry("m", &["blog/no-maps", "notes/m"], ""),
            ),
            (draft("r"), entry("r", &["blog/before", "blog/was-r"], "")),
            (
                "_source/blog/hand.md".to_owned(),
                entry("h", &[], "draft = true\n"),
            ),
            (draft("n"), entry("n", &[], "")),
        ],
    )
}

/// The state, and the holder's ID.
fn check(rc: &RenderCore, path: &str, id: &str) -> (AddressState, Option<String>) {
    let c = rc.check_address(path, id);
    assert_eq!(c.reason.is_some(), c.state == Refused, "{path}: {c:?}");
    assert_eq!(
        c.holder.is_some(),
        matches!(c.state, InUse | Forwards | Remembered),
        "{path}: {c:?}"
    );
    (c.state, c.holder.and_then(|h| h.id))
}

fn by(id: &str) -> Option<String> {
    Some(id.to_owned())
}

/// 01 §5.1: each state, with the entry concerned.
#[test]
fn dec35_check_each_state() {
    let rc = site();
    assert_eq!(check(&rc, "blog/new", "n"), (Free, None));
    assert_eq!(check(&rc, "blog/maps", "n"), (InUse, by("m")));
    assert_eq!(check(&rc, "blog/no-maps", "n"), (Forwards, by("m")));
    assert_eq!(check(&rc, "notes/m", "n"), (Forwards, by("m")));
    assert_eq!(check(&rc, "blog/was-r", "n"), (Remembered, by("r")));
    assert_eq!(check(&rc, "blog/hand", "n"), (Remembered, by("h")));
    // Only a draft's last alias is remembered.
    assert_eq!(check(&rc, "blog/before", "n"), (Free, None));
    // A folder of posts is no address of its own.
    assert_eq!(check(&rc, "blog", "n"), (Free, None));
    let holder = rc.check_address("blog/was-r", "n").holder.unwrap();
    assert_eq!(holder.path, "_drafts/r");
    assert_eq!(holder.title, "The r post");
}

/// 01 §5.1: an entry's own addresses, present and former, are free to it.
#[test]
fn dec35_check_own_address_is_free() {
    let rc = site();
    for (path, id) in [
        ("blog/maps", "m"),
        ("blog/no-maps", "m"),
        ("notes/m", "m"),
        ("blog/was-r", "r"),
        ("blog/hand", "h"),
    ] {
        assert_eq!(check(&rc, path, id), (Free, None), "{path}");
    }
    // An ID the site doesn't have owns nothing.
    assert_eq!(check(&rc, "blog/maps", "gone"), (InUse, by("m")));
}

/// DEC-20 D3: what can't be an address is refused with a reason; the home
/// page keeps its own, and nothing else becomes the home page.
#[test]
fn dec35_check_refused() {
    let rc = site();
    for path in [
        "",
        "/blog/a",
        "blog/",
        "blog//a",
        "../a",
        "Blog/a",
        "a b",
        "a.html",
        "_drafts/n",
        "index",
        "blog/index",
        "shared/a",
        "con",
        "a?b",
        "a\u{301}",
        &"x".repeat(201),
    ] {
        assert_eq!(check(&rc, path, "n"), (Refused, None), "{path}");
    }
    assert_eq!(check(&rc, "start", "home"), (Refused, None));
    assert_eq!(rc.suggest_address("Start", "home"), None);
    let no_site = RenderCore::new();
    assert_eq!(check(&no_site, "a", "n"), (Free, None));
    assert_eq!(check(&no_site, "A", "n"), (Refused, None));
}

/// DEC-20 D3, 04 M8: two addresses that differ only in Unicode case are the
/// same one.
#[test]
fn dec35_check_case_folded_twin() {
    let rc = core(
        "editor",
        &[
            (
                "_source/stra\u{df}e.md".to_owned(),
                entry("a", &["οδός"], ""),
            ),
            (draft("n"), entry("n", &[], "")),
        ],
    );
    assert_eq!(check(&rc, "strasse", "n"), (InUse, by("a")));
    assert_eq!(check(&rc, "οδόσ", "n"), (Forwards, by("a")));
    assert_eq!(
        rc.suggest_address("Strasse", "n").as_deref(),
        Some("strasse-2")
    );
}

/// 01 §5.1: once a post has moved, its old address only forwards, so
/// another entry can have it; moving back makes it the post's again.
#[test]
fn dec35_check_after_a_move() {
    let mut rc = site();
    let moved = json!({"version": 1, "ops": [
        {"op": "remove-entry", "path": "_source/blog/maps.md"},
        {"op": "put-entry", "path": "_source/blog/lost.md",
         "source": entry("m", &["blog/no-maps", "blog/maps"], "")},
    ]});
    rc.apply_delta(moved.to_string().as_bytes()).unwrap();
    assert_eq!(check(&rc, "blog/maps", "n"), (Forwards, by("m")));
    assert_eq!(check(&rc, "blog/lost", "n"), (InUse, by("m")));
    assert_eq!(check(&rc, "blog/maps", "m"), (Free, None));
    // Deleted: all of them are free.
    let gone = json!({"version": 1, "ops": [
        {"op": "remove-entry", "path": "_source/blog/lost.md"},
    ]});
    rc.apply_delta(gone.to_string().as_bytes()).unwrap();
    for path in ["blog/maps", "blog/lost", "blog/no-maps"] {
        assert_eq!(check(&rc, path, "n"), (Free, None), "{path}");
    }
}

/// 01 §5.1: a post at the address beats a forward, a forward beats a draft
/// that remembers it, and of two alike the newer entry counts, by ID.
#[test]
fn dec35_check_two_holders() {
    let post = |path: &str| format!("_source/{path}.md");
    let all = [
        (draft("d1"), entry("d1", &["x"], "")),
        (draft("d2"), entry("d2", &["x"], "")),
        (post("f1"), entry("f1", &["x"], "")),
        (post("f2"), entry("f2", &["x"], "")),
        (post("x"), entry("a", &[], "")),
    ];
    for (n, want) in [
        (1, (Remembered, "d1")),
        (2, (Remembered, "d2")),
        (3, (Forwards, "f1")),
        (4, (Forwards, "f2")),
        (5, (InUse, "a")),
    ] {
        let rc = core("editor", &all[..n]);
        assert_eq!(check(&rc, "x", "new"), (want.0, by(want.1)), "{n}");
    }
    // A draft made by hand that is there comes before one that remembers it,
    // whatever their IDs: whoever takes the address sends it away (04 M8).
    let here = (post("x"), entry("c", &[], "draft = true\n"));
    let mut drafts = all[..2].to_vec();
    drafts.push(here.clone());
    assert_eq!(
        check(&core("editor", &drafts), "x", "new"),
        (Remembered, by("c"))
    );
    drafts.push(all[2].clone());
    assert_eq!(
        check(&core("editor", &drafts), "x", "new"),
        (Forwards, by("f1"))
    );
    // Without d2's own claim, d1's is left.
    let rc = core("editor", &all[..2]);
    assert_eq!(check(&rc, "x", "d2"), (Remembered, by("d1")));
}

/// 04 T4.7: a publish snapshot doesn't tell about drafts.
#[test]
fn t4_7_publish_view_has_no_remembered_addresses() {
    let entries = [(draft("r"), entry("r", &["blog/was-r"], ""))];
    let rc = core("publish", &entries);
    assert_eq!(check(&rc, "blog/was-r", "n"), (Free, None));
}

/// R4, DEC-35: from the title as written, its markup removed, skipping what
/// other entries use, forward from and remember.
#[test]
fn dec35_suggest_skips_taken_addresses() {
    let rc = core(
        "editor",
        &[
            ("_source/maps.md".to_owned(), entry("a", &["maps-2"], "")),
            (draft("r"), entry("r", &["maps-9", "maps-3"], "")),
            (
                "_source/maps-4.md".to_owned(),
                entry("h", &[], "draft = true\n"),
            ),
            (draft("n"), entry("n", &[], "")),
        ],
    );
    let suggest = |title: &str, id: &str| rc.suggest_address(title, id);
    assert_eq!(suggest("Maps", "n").as_deref(), Some("maps-5"));
    assert_eq!(suggest("Maps", "gone").as_deref(), Some("maps-5"));
    // Its own address isn't taken.
    assert_eq!(suggest("Maps", "a").as_deref(), Some("maps"));
    assert_eq!(
        suggest("*On* [the](entry:a) Caf\u{e9}'s `map`s", "n").as_deref(),
        Some("on-the-cafes-maps")
    );
    assert_eq!(suggest("  ?! ", "n"), None);
    assert_eq!(suggest("", "n"), None);
}

/// DEC-35: a draft gets the address it remembers back, whatever its title
/// is now, unless a post has taken it. Of two drafts that remember one, the
/// first to publish gets it, so both are offered it.
#[test]
fn dec35_suggest_the_remembered_address() {
    let r = (draft("r"), entry("r", &["blog/old", "blog/was-r"], ""));
    let at = |path: &str, id: &str, aliases: &[&str]| {
        (format!("_source/{path}.md"), entry(id, aliases, ""))
    };
    let suggest = |rest: &[(String, String)], id: &str| {
        let mut all = vec![r.clone()];
        all.extend_from_slice(rest);
        core("editor", &all).suggest_address("New title", id)
    };
    assert_eq!(suggest(&[], "r").as_deref(), Some("blog/was-r"));
    let used = [at("blog/was-r", "a", &[])];
    assert_eq!(suggest(&used, "r").as_deref(), Some("new-title"));
    let forwards = [at("b", "a", &["blog/was-r"])];
    assert_eq!(suggest(&forwards, "r").as_deref(), Some("new-title"));
    let two = [(draft("s"), entry("s", &["blog/was-r"], ""))];
    assert_eq!(suggest(&two, "r").as_deref(), Some("blog/was-r"));
    assert_eq!(suggest(&two, "s").as_deref(), Some("blog/was-r"));
    let hand = [(
        "_source/blog/hand.md".to_owned(),
        entry("h", &["blog/x"], "draft = true\n"),
    )];
    assert_eq!(suggest(&hand, "h").as_deref(), Some("blog/hand"));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// DEC-35: a suggestion is always free, or the entry's own remembered
    /// address that another draft remembers too.
    #[test]
    fn dec35_a_suggestion_is_free(
        entries in proptest::collection::vec(
            ("[ab](-[23])?", proptest::collection::vec("[ab](-[23])?", 0..3), 0u8..3),
            0..8,
        ),
        title in "[AaBb?]{0,2}",
    ) {
        let mut all = std::collections::BTreeMap::new();
        for (i, (path, aliases, kind)) in entries.iter().enumerate() {
            let id = format!("e{i}");
            let aliases: Vec<&str> = aliases.iter().map(String::as_str).collect();
            let (file, more) = match kind {
                0 => (draft(&id), ""),
                1 => (format!("_source/{path}.md"), "draft = true\n"),
                _ => (format!("_source/{path}.md"), ""),
            };
            all.entry(file).or_insert_with(|| entry(&id, &aliases, more));
        }
        let all: Vec<_> = all.into_iter().collect();
        let rc = core("editor", &all);
        for i in 0..=entries.len() {
            let id = format!("e{i}");
            if let Some(path) = rc.suggest_address(&title, &id) {
                let state = rc.check_address(&path, &id).state;
                let own = rc.suggest_address("", &id).as_deref() == Some(&path);
                prop_assert!(state == Free || (own && state == Remembered), "{path} {state:?}");
            }
        }
    }
}
