#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The SiteIndex: snapshot and deltas (05 S1, DEC-10), queries (A2),
//! headers and config as JSON (A7, DEC-20 D7, D10), drafts in the publish
//! profile (DEC-14 D9) and diagnostic origins (DEC-20 D2).

use std::collections::BTreeMap;

use proptest::prelude::*;
use render_core::diag::{E_ENTRY_ID_DUP, E_MODULE_DIAGNOSTIC, E_SITE_FILE, E_SNAPSHOT};
use render_core::{Caller, Diagnostic, EntrySummary, Origin, Query, RenderCore, Severity};
use serde_json::{Value, json};

const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn entry(front: &str, title: &str, body: &str) -> String {
    format!("+++\n{front}+++\n::: title\n{title}\n:::\n::: body\n{body}\n:::\n")
}

/// The fixture site: path -> source.
fn site() -> BTreeMap<String, String> {
    let mut m = BTreeMap::new();
    let mut put = |p: &str, s: String| {
        m.insert(p.to_owned(), s);
    };
    put(
        "_source/index.md",
        entry(
            "id = \"home\"\nmodule = \"core.page@1\"\n",
            "Home",
            "Welcome.",
        ),
    );
    put(
        "_source/blog/on-margins.md",
        String::from(
            "+++\nid = \"e1\"\nmodule = \"core.blog@1\"\ndate = 2026-12-10\n\
             tags = [\"a\", \"b\"]\nseries = \"s\"\npart = 1\n+++\n\
             ::: title\nOn *margins* and $x^2$\n:::\n\
             ::: subtitle\nA `short` one\n:::\n\
             ::: body\n![m](margin.png)\n:::\n",
        ),
    );
    put(
        "_source/blog/second.md",
        entry(
            "id = \"e2\"\nmodule = \"core.blog\"\ndate = 2026-12-11T07:32:00Z\n\
             tags = [\"a\"]\nseries = \"s\"\npart = 2.5\n",
            "Second",
            "Text.",
        ),
    );
    put(
        "_source/blogs/other.md",
        entry(
            "id = \"e3\"\nmodule = \"core.blog@1\"\ntags = [\"b\"]\n",
            "Other",
            "Text.",
        ),
    );
    put(
        "_source/blog/draft.md",
        entry(
            "id = \"e4\"\nmodule = \"core.blog@1\"\ndraft = true\ndate = 2026-12-12\n",
            "Draft",
            "Secret.",
        ),
    );
    put(
        "_source/food/soup.md",
        entry(
            "id = \"r1\"\nmodule = \"me.recipe@1\"\n[recipe]\nserves = 4\n",
            "Soup",
            "Text.",
        ),
    );
    put(
        "_source/notes/noid.md",
        entry("module = \"core.page@1\"\n", "No id", "Text."),
    );
    put(
        "_source/notes/dup.md",
        entry("id = \"e1\"\nmodule = \"core.page@1\"\n", "Dup", "Text."),
    );
    m
}

const CONFIG: &str = "url = \"https://example.org/\"\ntitle = \"Example\"\nlang = \"en\"\n\
                      citation-style = \"apa\"\ndefault-image = \"media/cover.png\"\n\n[slots]\n";

fn lock() -> String {
    format!(
        "version = 1\n\n[[module]]\nid = \"core.blog\"\nversion = \"1.0.0\"\nsha256 = \"{SHA}\"\n\
         source = \"builtin\"\neditor = \"0.1.0\"\n"
    )
}

fn manifest(id: &str, version: &str) -> String {
    format!(
        "[module]\nid = \"{id}\"\nversion = \"{version}\"\nhost-api = \"^0.1\"\n\
         format = \"blog-entry/1\"\n\n[renderer]\nwasm = \"renderer.wasm\"\nsha256 = \"{SHA}\"\n"
    )
}

#[derive(Clone, Debug)]
struct Snap {
    profile: &'static str,
    entries: BTreeMap<String, String>,
    config: Option<String>,
    lock: Option<String>,
    manifests: BTreeMap<(String, String), String>,
    files: Vec<String>,
}

impl Snap {
    fn fixture(profile: &'static str) -> Snap {
        let mut manifests = BTreeMap::new();
        manifests.insert(
            ("core.blog".to_owned(), "1.0.0".to_owned()),
            manifest("core.blog", "1.0.0"),
        );
        Snap {
            profile,
            entries: site(),
            config: Some(CONFIG.to_owned()),
            lock: Some(lock()),
            manifests,
            files: vec![
                "_source/_site/config.toml".to_owned(),
                "_source/blog/margin.png".to_owned(),
            ],
        }
    }

    fn json(&self) -> Vec<u8> {
        let entries: Vec<Value> = self
            .entries
            .iter()
            .map(|(p, s)| json!({"path": p, "source": s}))
            .collect();
        let manifests: Vec<Value> = self
            .manifests
            .iter()
            .map(|((id, v), s)| json!({"id": id, "version": v, "source": s}))
            .collect();
        serde_json::to_vec(&json!({
            "version": 1,
            "profile": self.profile,
            "entries": entries,
            "config": self.config,
            "lock": self.lock,
            "manifests": manifests,
            "files": self.files,
        }))
        .unwrap()
    }

    fn core(&self) -> RenderCore {
        let mut rc = RenderCore::new();
        rc.load(&self.json()).unwrap();
        rc
    }
}

fn ids(v: &[EntrySummary]) -> Vec<&str> {
    v.iter().map(|e| e.id.as_str()).collect()
}

fn q() -> Query {
    Query::default()
}

#[test]
fn a2_query_filters() {
    let rc = Snap::fixture("editor").core();
    let find = |q: Query| ids(&rc.find(&q)).join(",");
    // Everything with an ID that keeps it, by path; no `noid`, no `dup`.
    assert_eq!(find(q()), "home,e4,e1,e2,e3,r1");
    // Module ids ignore `@major` on both sides.
    let blog = Query {
        modules: vec!["core.blog@1".into()],
        ..q()
    };
    assert_eq!(find(blog), "e4,e1,e2,e3");
    // Whole path segments.
    let prefix = |p: &str| Query {
        path_prefix: Some(p.into()),
        ..q()
    };
    assert_eq!(find(prefix("blog")), "e4,e1,e2");
    assert_eq!(find(prefix("blog/")), "e4,e1,e2");
    assert_eq!(find(prefix("blo")), "");
    assert_eq!(find(prefix("blog/second")), "e2");
    assert_eq!(find(prefix("")), "home,e4,e1,e2,e3,r1");
    let tags = Query {
        tags_all: vec!["a".into(), "b".into()],
        ..q()
    };
    assert_eq!(find(tags), "e1");
    let series = Query {
        series: Some("s".into()),
        ..q()
    };
    assert_eq!(find(series), "e1,e2");
    let w = |k: &str, v: &str| Query {
        where_eq: vec![(k.into(), v.into())],
        ..q()
    };
    assert_eq!(find(w("recipe.serves", "4")), "r1");
    assert_eq!(find(w("recipe.serves", "4.0")), "r1");
    assert_eq!(find(w("recipe.serves", "\"4\"")), "");
    assert_eq!(find(w("draft", "true")), "e4");
    assert_eq!(find(w("date", "\"2026-12-10\"")), "e1");
    assert_eq!(find(w("tags", "[\"a\",\"b\"]")), "e1");
    assert_eq!(find(w("missing", "null")), "");
    assert_eq!(find(w("part", "not json")), "");
}

#[test]
fn a2_query_order_and_limit() {
    let rc = Snap::fixture("editor").core();
    let find = |q: Query| ids(&rc.find(&q)).join(",");
    let order = |keys: &[&str]| Query {
        order_by: keys.iter().map(|k| (*k).to_owned()).collect(),
        ..q()
    };
    // Missing values last in both directions; ties by path.
    assert_eq!(find(order(&["date"])), "e1,e2,e4,home,e3,r1");
    assert_eq!(find(order(&["-date"])), "e4,e2,e1,home,e3,r1");
    assert_eq!(find(order(&["-part"])), "e2,e1,home,e4,e3,r1");
    assert_eq!(find(order(&["module", "-date"])), "e2,e4,e1,e3,home,r1");
    let limited = Query {
        limit: Some(2),
        ..order(&["-date"])
    };
    assert_eq!(find(limited), "e4,e2");
    let zero = Query {
        limit: Some(0),
        ..q()
    };
    assert_eq!(find(zero), "");
}

#[test]
fn a2_entry_summary() {
    let rc = Snap::fixture("editor").core();
    let e1 = rc.get("e1").unwrap();
    assert_eq!(
        e1,
        EntrySummary {
            id: "e1".into(),
            path: "blog/on-margins".into(),
            url: "blog/on-margins/".into(),
            module: "core.blog@1".into(),
            title: "On margins and x^2".into(),
            subtitle: Some("A short one".into()),
            date: Some("2026-12-10".into()),
            tags: vec!["a".into(), "b".into()],
            series: Some("s".into()),
            part: Some(1.0),
        }
    );
    let home = rc.get("home").unwrap();
    assert_eq!((home.path.as_str(), home.url.as_str()), ("", "./"));
    assert_eq!(
        rc.get("e2").unwrap().date.as_deref(),
        Some("2026-12-11T07:32:00Z")
    );
    assert_eq!(rc.get("e2").unwrap().part, Some(2.5));
    // The duplicate never replaces the first by path order.
    assert_eq!(rc.get("e1").unwrap().path, "blog/on-margins");
    assert_eq!(rc.get("nope"), None);
}

/// Phase 12 decision K (DEC-21, 05 B9): a summary's `url` is relative to
/// the page of the open call's instance (a draft's too, in the editor), and
/// to the root outside a call or for an instance that isn't an entry.
#[test]
fn k_summary_urls_relative_to_the_calling_page() {
    let mut rc = Snap::fixture("editor").core();
    let url = |rc: &RenderCore, id: &str| rc.get(id).unwrap().url;
    let urls = |rc: &RenderCore| {
        rc.find(&q())
            .into_iter()
            .map(|e| format!("{}={}", e.id, e.url))
            .collect::<Vec<_>>()
            .join(" ")
    };
    assert_eq!(url(&rc, "e1"), "blog/on-margins/");
    let at = |instance: Option<&str>| Caller {
        module_id: "core.blog".into(),
        instance: instance.map(str::to_owned),
    };
    for (instance, home, e1, r1) in [
        (Some("e2"), "../../", "../on-margins/", "../../food/soup/"),
        (Some("e4"), "../../", "../on-margins/", "../../food/soup/"),
        (Some("r1"), "../../", "../../blog/on-margins/", "./"),
        (Some("home"), "./", "blog/on-margins/", "food/soup/"),
        (Some("nope"), "./", "blog/on-margins/", "food/soup/"),
        (None, "./", "blog/on-margins/", "food/soup/"),
    ] {
        rc.enter_call(at(instance));
        assert_eq!(
            (url(&rc, "home"), url(&rc, "e1"), url(&rc, "r1")),
            (home.to_owned(), e1.to_owned(), r1.to_owned()),
            "{instance:?}"
        );
        let found = urls(&rc);
        assert!(found.contains(&format!("e1={e1}")), "{instance:?}: {found}");
        rc.exit_call();
    }
    assert_eq!(url(&rc, "e2"), "blog/second/");
}

#[test]
fn a7_header_and_config_json() {
    let rc = Snap::fixture("editor").core();
    let h: Value = serde_json::from_str(&rc.header("e1").unwrap()).unwrap();
    assert_eq!(h["date"], "2026-12-10");
    assert_eq!(h["part"], 1);
    assert_eq!(h["tags"], json!(["a", "b"]));
    let r: Value = serde_json::from_str(&rc.header("r1").unwrap()).unwrap();
    assert_eq!(r["recipe"]["serves"], 4);
    let c: Value = serde_json::from_str(&rc.config()).unwrap();
    assert_eq!(
        c,
        json!({"url": "https://example.org/", "title": "Example", "lang": "en",
               "citation-style": "apa", "default-image": "media/cover.png", "slots": {}})
    );
    assert_eq!(RenderCore::new().config(), "{}");
}

#[test]
fn dec20_d7_non_finite_part_is_a_string() {
    let mut s = Snap::fixture("editor");
    s.entries.insert(
        "_source/x.md".into(),
        entry("id = \"x\"\npart = -inf\n", "X", "Y"),
    );
    let rc = s.core();
    let h: Value = serde_json::from_str(&rc.header("x").unwrap()).unwrap();
    assert_eq!(h["part"], "-inf");
    assert_eq!(rc.get("x").unwrap().part, Some(f64::NEG_INFINITY));
}

#[test]
fn d9_publish_profile_hides_drafts() {
    let editor = Snap::fixture("editor").core();
    let publish = Snap::fixture("publish").core();
    assert!(editor.get("e4").is_some());
    assert!(editor.header("e4").is_some());
    assert_eq!(publish.get("e4"), None);
    assert_eq!(publish.header("e4"), None);
    assert_eq!(ids(&publish.find(&q())).join(","), "home,e1,e2,e3,r1");
    let drafts = Query {
        where_eq: vec![("draft".into(), "true".into())],
        ..q()
    };
    assert!(publish.find(&drafts).is_empty());
}

/// Security review: a draft that holds a duplicated ID first by path. In
/// the publish profile nothing of the draft is exposed, and its published
/// twin, the duplicate, stays hidden too (T4.7, DEC-20 D7).
#[test]
fn t4_7_draft_holding_a_duplicate_id_exposes_nothing() {
    let mut snap = Snap::fixture("publish");
    snap.entries.insert(
        "_source/a/draft.md".to_owned(),
        entry("id = \"twin\"\ndraft = true\n", "Secret title", "Secret."),
    );
    snap.entries.insert(
        "_source/b/live.md".to_owned(),
        entry("id = \"twin\"\n", "Live title", "Text."),
    );
    let rc = snap.core();
    assert_eq!(rc.get("twin"), None);
    assert_eq!(rc.header("twin"), None);
    let all = rc.find(&q());
    assert!(!ids(&all).contains(&"twin"), "{:?}", ids(&all));
    assert!(all.iter().all(|e| !e.title.contains("Secret")));
    let by_title = Query {
        where_eq: vec![("id".into(), "\"twin\"".into())],
        ..q()
    };
    assert!(rc.find(&by_title).is_empty());
}

/// DEC-35, 04 M12(a): a draft in the drafts' folder with a post's ID (a
/// copied file) doesn't take the ID from the post, whatever the paths'
/// order, so it can't keep the post off the site; the draft gets the
/// report.
#[test]
fn m12_folder_draft_never_takes_a_posts_id() {
    for profile in ["editor", "publish"] {
        let mut snap = Snap::fixture(profile);
        snap.entries.insert(
            "_source/_drafts/twin/entry.md".to_owned(),
            entry("id = \"twin\"\n", "Secret title", "Secret."),
        );
        snap.entries.insert(
            "_source/zoo.md".to_owned(),
            entry("id = \"twin\"\n", "Live title", "Text."),
        );
        let rc = snap.core();
        assert_eq!(rc.get("twin").unwrap().title, "Live title", "{profile}");
        let dups: Vec<_> = rc
            .diagnostics()
            .into_iter()
            .filter(|d| {
                d.diagnostic.code == E_ENTRY_ID_DUP && d.diagnostic.message.contains("twin")
            })
            .collect();
        assert_eq!(dups.len(), 1);
        assert_eq!(
            dups[0].file.as_deref(),
            Some("_source/_drafts/twin/entry.md")
        );
    }
}

/// DEC-35, D9: the editor and the preview see a draft in the drafts'
/// folder like any other entry, under its folder's name.
#[test]
fn dec35_editor_sees_folder_drafts() {
    let mut snap = Snap::fixture("editor");
    snap.entries.insert(
        "_source/_drafts/d9/entry.md".to_owned(),
        entry("id = \"d9\"\nmodule = \"core.blog@1\"\n", "Idea", "Text."),
    );
    let rc = snap.core();
    let got = rc.get("d9").unwrap();
    assert_eq!(got.path, "_drafts/d9");
    assert_eq!(got.title, "Idea");
    // Another file name in the folder, or a deeper one, is no entry.
    for bad in [
        "_source/_drafts/d9/other.md",
        "_source/_drafts/d9/x/entry.md",
    ] {
        let mut snap = Snap::fixture("editor");
        snap.entries
            .insert(bad.to_owned(), entry("id = \"d9\"\n", "T", "B"));
        let mut rc = RenderCore::new();
        let err = rc.load(&snap.json()).unwrap_err();
        assert_eq!(err[0].code, E_SNAPSHOT, "{bad}");
    }
}

/// 04 M9: `find` returns at most 5,000 results, whatever `limit` says.
#[test]
fn m9_find_is_capped_at_5000() {
    let mut snap = Snap::fixture("editor");
    for i in 0..5_010 {
        snap.entries.insert(
            format!("_source/many/e{i:05}.md"),
            entry(&format!("id = \"m{i}\"\n"), "T", "B"),
        );
    }
    let rc = snap.core();
    for limit in [None, Some(u32::MAX), Some(6_000)] {
        let got = rc.find(&Query { limit, ..q() });
        assert_eq!(
            got.len(),
            render_core::query::MAX_QUERY_RESULTS,
            "{limit:?}"
        );
    }
    assert_eq!(
        rc.find(&Query {
            limit: Some(7),
            ..q()
        })
        .len(),
        7
    );
}

#[test]
fn dec20_d7_duplicate_ids_keep_the_first_by_path() {
    let rc = Snap::fixture("editor").core();
    // The fixture's only diagnostic (its config, lock and manifest parse).
    assert_eq!(rc.diagnostics().len(), 1, "{:?}", rc.diagnostics());
    let dups: Vec<_> = rc
        .diagnostics()
        .into_iter()
        .filter(|d| d.diagnostic.code == E_ENTRY_ID_DUP)
        .collect();
    assert_eq!(dups.len(), 1);
    assert_eq!(dups[0].file.as_deref(), Some("_source/notes/dup.md"));
    assert_eq!(dups[0].diagnostic.origin, Origin::RenderCore);
    assert_eq!(dups[0].diagnostic.severity, Severity::Error);
}

#[test]
fn spec_1_3_title_blank_line_is_e_env_with_part_range() {
    let mut s = Snap::fixture("editor");
    s.entries.insert(
        "_source/x.md".into(),
        "+++\r\nid = \"x\"\r\n+++\r\n::: title\r\na\r\n  \r\nb\r\n:::\r\n::: body\r\nB\r\n:::\r\n"
            .into(),
    );
    let rc = s.core();
    let d: Vec<_> = rc
        .diagnostics()
        .into_iter()
        .filter(|d| d.file.as_deref() == Some("_source/x.md"))
        .collect();
    assert_eq!(d.len(), 1, "{d:?}");
    let d = &d[0].diagnostic;
    assert_eq!(d.code, "E-ENV");
    assert_eq!(d.part.as_deref(), Some("title"));
    assert_eq!(d.entry.as_ref().map(|e| e.as_str()), Some("x"));
    // Relative to the title's first stored byte: `a\r\n` is 3 bytes.
    assert_eq!(d.range, render_core::ByteRange::new(3, 5).ok());
    assert_eq!(d.origin, Origin::RenderCore);
}

#[test]
fn snapshot_errors() {
    let mut rc = RenderCore::new();
    let code = |r: Result<(), Vec<Diagnostic>>| r.unwrap_err()[0].code.clone();
    assert_eq!(code(rc.load(b"not json")), E_SNAPSHOT);
    assert_eq!(
        code(rc.load(br#"{"version":2,"profile":"editor"}"#)),
        E_SNAPSHOT
    );
    assert_eq!(
        code(rc.load(br#"{"version":1,"profile":"editor","extra":1}"#)),
        E_SNAPSHOT
    );
    let bad_path = json!({"version": 1, "profile": "editor",
        "entries": [{"path": "_source/../x.md", "source": ""}]});
    assert_eq!(code(rc.load(bad_path.to_string().as_bytes())), E_SNAPSHOT);
    let folded = json!({"version": 1, "profile": "editor", "entries": [
        {"path": "_source/A.md", "source": entry("id = \"a\"\n", "A", "B")},
        {"path": "_source/a.md", "source": entry("id = \"b\"\n", "A", "B")}]});
    assert_eq!(code(rc.load(folded.to_string().as_bytes())), E_SNAPSHOT);
    let outside = json!({"version": 1, "profile": "editor", "files": ["site/x.png"]});
    assert_eq!(code(rc.load(outside.to_string().as_bytes())), E_SNAPSHOT);
    // A delta before any snapshot.
    assert_eq!(
        code(rc.apply_delta(br#"{"version":1,"ops":[]}"#)),
        E_SNAPSHOT
    );
    // A failed load keeps the previous state.
    let mut rc = Snap::fixture("editor").core();
    assert!(rc.load(b"{}").is_err());
    assert!(rc.get("e1").is_some());
}

#[test]
fn site_file_errors_are_diagnostics() {
    let mut s = Snap::fixture("editor");
    s.config = Some("url = 1\n".into());
    let rc = s.core();
    assert_eq!(rc.config(), "{}");
    let d = rc.diagnostics();
    let site: Vec<_> = d
        .iter()
        .filter(|d| d.diagnostic.code == E_SITE_FILE)
        .collect();
    assert_eq!(site.len(), 1);
    assert_eq!(site[0].file.as_deref(), Some("_source/_site/config.toml"));
}

#[test]
fn delta_failures_are_atomic() {
    let mut rc = Snap::fixture("editor").core();
    let before = format!("{rc:?}");
    let delta = json!({"version": 1, "ops": [
        {"op": "put-entry", "path": "_source/new.md", "source": entry("id = \"n\"\n", "N", "B")},
        {"op": "remove-entry", "path": "_source/missing.md"}]});
    assert_eq!(
        rc.apply_delta(delta.to_string().as_bytes()).unwrap_err()[0].code,
        E_SNAPSHOT
    );
    assert_eq!(format!("{rc:?}"), before);
    let delta = json!({"version": 1, "ops": [
        {"op": "remove-manifest", "id": "me.nope", "version": "1.0.0"}]});
    assert!(rc.apply_delta(delta.to_string().as_bytes()).is_err());
    let delta = json!({"version": 1, "ops": [{"op": "rename-entry"}]});
    assert!(rc.apply_delta(delta.to_string().as_bytes()).is_err());
    let delta = json!({"version": 1, "ops": [
        {"op": "put-entry", "path": "_source/BLOG/second.md", "source": ""}]});
    assert!(rc.apply_delta(delta.to_string().as_bytes()).is_err());
    assert_eq!(format!("{rc:?}"), before);
}

/// Everything observable about a RenderCore.
fn observe(rc: &RenderCore) -> String {
    let all = rc.find(&q());
    let headers: Vec<Option<String>> = all.iter().map(|e| rc.header(&e.id)).collect();
    format!(
        "{rc:?}\n{all:?}\n{headers:?}\n{}\n{:?}\n{:?}",
        rc.config(),
        rc.publish_view(),
        rc.diagnostics()
    )
}

#[test]
fn s1_delta_equals_reload() {
    let a = Snap::fixture("editor");
    let mut rc = a.core();
    let mut b = a.clone();
    let new_entry = entry(
        "id = \"n\"\nmodule = \"core.blog@1\"\n",
        "New",
        "![x](x.png)",
    );
    let changed = entry(
        "id = \"e2\"\nmodule = \"core.page\"\ndraft = true\n",
        "Changed",
        "B",
    );
    let delta = json!({"version": 1, "ops": [
        {"op": "put-entry", "path": "_source/new.md", "source": new_entry},
        {"op": "put-entry", "path": "_source/blog/second.md", "source": changed},
        {"op": "remove-entry", "path": "_source/blog/on-margins.md"},
        {"op": "put-config", "source": "url = \"https://example.org/\"\ntitle = \"T2\"\nlang = \"de\"\ncitation-style = \"chicago\"\n"},
        {"op": "put-lock", "source": "version = 1\n"},
        {"op": "put-manifest", "id": "me.recipe", "version": "1.2.0", "source": manifest("me.recipe", "1.2.0")},
        {"op": "remove-manifest", "id": "core.blog", "version": "1.0.0"},
        {"op": "put-files", "files": ["_source/x.png", "_source/_site/config.toml"]}]});
    rc.apply_delta(delta.to_string().as_bytes()).unwrap();
    b.entries.insert("_source/new.md".into(), new_entry);
    b.entries.insert("_source/blog/second.md".into(), changed);
    b.entries.remove("_source/blog/on-margins.md");
    b.config = Some("url = \"https://example.org/\"\ntitle = \"T2\"\nlang = \"de\"\ncitation-style = \"chicago\"\n".into());
    b.lock = Some("version = 1\n".into());
    b.manifests.insert(
        ("me.recipe".into(), "1.2.0".into()),
        manifest("me.recipe", "1.2.0"),
    );
    b.manifests.remove(&("core.blog".into(), "1.0.0".into()));
    b.files = vec!["_source/x.png".into(), "_source/_site/config.toml".into()];
    assert_eq!(observe(&rc), observe(&b.core()));
    assert_eq!(
        serde_json::from_str::<Value>(&rc.config()).unwrap()["citation-style"],
        "chicago"
    );
    // The duplicate `e1` is now the only `e1`.
    assert_eq!(rc.get("e1").unwrap().path, "notes/dup");
    assert!(
        rc.diagnostics()
            .iter()
            .all(|d| d.diagnostic.code != E_ENTRY_ID_DUP)
    );
}

#[derive(Clone, Debug)]
enum TestOp {
    Put(usize, usize),
    Remove(usize),
    Files(Vec<usize>),
}

const PATHS: [&str; 4] = [
    "_source/a.md",
    "_source/b/c.md",
    "_source/b.md",
    "_source/index.md",
];

fn source(i: usize) -> String {
    match i % 5 {
        0 => entry("id = \"x\"\n", "X", "![p](p.png)"),
        1 => entry("id = \"y\"\ndraft = true\n", "Y", "![q](../q.png)"),
        2 => entry("draft = \"yes\"\n", "Bad", "B"),
        3 => "::: title\nonly\n:::\n".to_owned(),
        _ => entry("id = \"x\"\ntags = [\"t\"]\n", "X2", "B"),
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// 05 S1: any sequence of deltas leaves the same state as loading the
    /// resulting snapshot.
    #[test]
    fn s1_delta_sequences_equal_reload(ops in proptest::collection::vec(
        prop_oneof![
            (0..PATHS.len(), 0..5usize).prop_map(|(p, s)| TestOp::Put(p, s)),
            (0..PATHS.len()).prop_map(TestOp::Remove),
            proptest::collection::vec(0..4usize, 0..4).prop_map(TestOp::Files),
        ],
        0..12,
    )) {
        let files = ["_source/p.png", "_source/q.png", "_source/b/p.png", "_source/_site/x.toml"];
        let mut snap = Snap {
            profile: "publish",
            entries: BTreeMap::new(),
            config: None,
            lock: None,
            manifests: BTreeMap::new(),
            files: Vec::new(),
        };
        let mut rc = snap.core();
        for op in ops {
            let (json, ok) = match &op {
                TestOp::Put(p, s) => {
                    snap.entries.insert(PATHS[*p].to_owned(), source(*s));
                    (json!({"op": "put-entry", "path": PATHS[*p], "source": source(*s)}), true)
                }
                TestOp::Remove(p) => {
                    let ok = snap.entries.remove(PATHS[*p]).is_some();
                    (json!({"op": "remove-entry", "path": PATHS[*p]}), ok)
                }
                TestOp::Files(f) => {
                    snap.files = f.iter().map(|&i| files[i].to_owned()).collect();
                    (json!({"op": "put-files", "files": snap.files}), true)
                }
            };
            let delta = json!({"version": 1, "ops": [json]});
            let r = rc.apply_delta(delta.to_string().as_bytes());
            prop_assert_eq!(r.is_ok(), ok);
            prop_assert_eq!(observe(&rc), observe(&snap.core()));
        }
    }
}

#[test]
fn dec20_d2_module_origin_and_refusals() {
    let mut rc = Snap::fixture("editor").core();
    rc.enter_call(Caller {
        module_id: "core.blog".into(),
        instance: Some("e1".into()),
    });
    rc.report(Diagnostic::warning("W-SHORT", "short"));
    rc.enter_call(Caller {
        module_id: "me.recipe".into(),
        instance: None,
    });
    rc.report(Diagnostic::error("E-BAD", "bad"));
    // Prefix and severity disagree: refused.
    rc.report(Diagnostic::error("W-WRONG", "wrong"));
    let inner = rc.exit_call();
    assert_eq!(inner.len(), 2);
    assert_eq!(inner[0].origin.to_string(), "module:me.recipe");
    assert_eq!(inner[0].entry, None);
    assert_eq!(inner[1].code, E_MODULE_DIAGNOSTIC);
    assert_eq!(inner[1].origin, Origin::RenderCore);
    assert!(inner[1].message.contains("me.recipe"));
    let outer = rc.exit_call();
    assert_eq!(outer.len(), 1);
    assert_eq!(outer[0].origin.to_string(), "module:core.blog");
    assert_eq!(outer[0].entry.as_ref().map(|e| e.as_str()), Some("e1"));
    // Outside any call: refused, and kept until the next load.
    rc.report(Diagnostic::warning("W-LATE", "late"));
    let stray: Vec<_> = rc
        .diagnostics()
        .into_iter()
        .filter(|d| d.diagnostic.code == E_MODULE_DIAGNOSTIC)
        .collect();
    assert_eq!(stray.len(), 1);
    assert_eq!(rc.exit_call()[0].code, E_MODULE_DIAGNOSTIC);
    // render-core's own diagnostics are attributed to render-core.
    assert!(
        rc.diagnostics()
            .iter()
            .all(|d| d.diagnostic.origin == Origin::RenderCore)
    );
}
