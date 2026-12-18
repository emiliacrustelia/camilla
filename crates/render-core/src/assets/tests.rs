//! Asset tests (R6, R7, requirement M5; 04 M8; phase 13).

use serde_json::{Value, json};

use super::*;
use crate::{Caller, RenderCore};

const ROOT: &str = "[module]\nid = \"t.root\"\nversion = \"1.2.0\"\nhost-api = \"^0.1\"\n\
    format = \"root/1\"\n[renderer]\nwasm = \"renderer.wasm\"\n\
    sha256 = \"0000000000000000000000000000000000000000000000000000000000000000\"\n";
const CHILD: &str = "[module]\nid = \"t.kid\"\nversion = \"0.3.1\"\n\
    parent = { id = \"t.root\", version = \"^1.1\" }\nhost-api = \"^0.1\"\nformat = \"kid/1\"\n";

pub(super) fn lock() -> String {
    let mut s = String::from("version = 1\n");
    for (id, v) in [("t.kid", "0.3.1"), ("t.root", "1.2.0")] {
        s.push_str(&format!(
            "[[module]]\nid = \"{id}\"\nversion = \"{v}\"\nsha256 = \"{}\"\nsource = \"package\"\n",
            "0".repeat(64)
        ));
    }
    s
}

pub(super) fn entry(front: &str, body: &str) -> String {
    format!("+++\n{front}+++\n::: title\nT\n:::\n::: body\n{body}\n:::\n")
}

pub(super) fn file(path: &str, mime: &str, size: Option<(u32, u32)>) -> Value {
    let mut f = json!({"path": path, "bytes": 1234, "mime": mime});
    if let Some((w, h)) = size {
        f["width"] = json!(w);
        f["height"] = json!(h);
    }
    f
}

pub(super) fn png(path: &str) -> Value {
    file(path, "image/png", Some((640, 480)))
}

/// A publish site: `blog/a` (module `t.kid`), the root (`t.root`), the
/// top-level `about` and a draft `blog/d`; module assets in both modules.
pub(super) fn site(profile: &str, files: Value) -> RenderCore {
    site_with(profile, files, &[])
}

/// [`site`] with `more` entries (path, source).
pub(super) fn site_with(profile: &str, files: Value, more: &[(String, String)]) -> RenderCore {
    let mut snap = json!({
        "version": 1, "profile": profile, "lock": lock(),
        "manifests": [
            {"id": "t.root", "version": "1.2.0", "source": ROOT, "assets": [
                file("icons/rss.svg", "image/svg+xml", Some((16, 16))),
                file("icons/both.png", "image/png", Some((1, 1))),
                file("page.html", "text/html", None),
            ]},
            {"id": "t.kid", "version": "0.3.1", "source": CHILD, "assets": [
                file("icons/both.png", "image/png", Some((2, 2))),
                file("kid only.png", "image/png", Some((3, 3))),
            ]},
        ],
        "files": files,
        "config": "url = \"https://example.org/\"\ntitle = \"T\"\nlang = \"en\"\ncitation-style = \"chicago\"\n",
        "entries": [
            {"path": "_source/blog/a.md", "source": entry("id = \"a\"\nmodule = \"t.kid@0\"\n", "B")},
            {"path": "_source/blog/d.md",
             "source": entry("id = \"d\"\nmodule = \"t.kid@0\"\ndraft = true\n", "B")},
            {"path": "_source/index.md", "source": entry("id = \"home\"\nmodule = \"t.root@1\"\n", "B")},
            {"path": "_source/about.md", "source": entry("id = \"about\"\nmodule = \"t.root@1\"\n", "B")},
        ],
    });
    if let Some(list) = snap["entries"].as_array_mut() {
        for (path, source) in more {
            list.push(json!({"path": path, "source": source}));
        }
    }
    let mut rc = RenderCore::new();
    let loaded = rc.load(&serde_json::to_vec(&snap).unwrap_or_default());
    assert!(loaded.is_ok(), "{loaded:?}");
    rc
}

pub(super) fn files() -> Value {
    json!([
        png("_source/blog/fig.png"),
        png("_source/blog/img/fig.png"),
        png("_source/blog/a b.png"),
        png("_source/blog/UP.PNG"),
        png("_source/cover.png"),
        png("_source/_hidden.png"),
        png("_source/media/x.png"),
        file("_source/blog/clip.mp4", "video/mp4", Some((1920, 1080))),
        file("_source/blog/doc.pdf", "application/pdf", None),
        file("_source/blog/x.html", "text/html", None),
        file("_source/blog/x.js", "text/javascript", None),
        file("_source/blog/x.xml", "application/xml", None),
        "_source/blog/bare.png",
        "_source/blog/x.md",
    ])
}

pub(super) fn call(rc: &mut RenderCore, module: &str, instance: Option<&str>) {
    rc.enter_call(Caller {
        module_id: module.to_owned(),
        instance: instance.map(str::to_owned),
    });
}

fn code(r: &Result<Asset, Diagnostic>) -> &str {
    r.as_ref().err().map_or("ok", |d| d.code.as_str())
}

/// R6, R7: a relative reference is a file next to the entry; its URL is
/// relative to the entry's page (the media are copied below it),
/// percent-encoded, with the metadata the snapshot gives.
#[test]
fn r6_relative_reference_resolves_next_to_the_entry() {
    let mut rc = site("publish", files());
    call(&mut rc, "t.kid", Some("a"));
    for (reference, url) in [
        ("fig.png", "fig.png"),
        ("./img/fig.png#x", "img/fig.png"),
        ("img/../fig.png?v=2", "fig.png"),
        ("a b.png", "a%20b.png"),
        ("a%20b.png", "a%20b.png"),
    ] {
        let a = rc.resolve_asset(reference).expect(reference);
        assert_eq!(a.url, url, "{reference}");
        assert_eq!(
            (a.mime.as_str(), a.bytes, a.width, a.height),
            ("image/png", 1234, Some(640), Some(480))
        );
    }
    let v = rc.resolve_asset("clip.mp4").expect("video");
    assert_eq!((v.mime.as_str(), v.width), ("video/mp4", Some(1920)));
    let p = rc.resolve_asset("doc.pdf").expect("pdf");
    assert_eq!((p.width, p.height), (None, None));
}

/// 04 M8: `..` above the entry's folder, a URL, a `data:` URI and an
/// absolute path (also percent-encoded) don't resolve.
#[test]
fn m8_resolve_refuses_parent_dir() {
    let mut rc = site("publish", files());
    call(&mut rc, "t.kid", Some("a"));
    for reference in [
        "../cover.png",
        "img/../../cover.png",
        "%2E%2E/cover.png",
        "https://example.org/fig.png",
        "data:image/png;base64,AAAA",
        "javascript:alert(1)",
        "/blog/fig.png",
        "%2Fblog/fig.png",
        "\\blog\\fig.png",
        "",
        "#x",
        "%zz.png",
    ] {
        let r = rc.resolve_asset(reference);
        assert_eq!(code(&r), E_ASSET_MISSING, "{reference}: {r:?}");
    }
}

/// L5: a top-level entry's media are one file in `_source/`, not
/// `_`-prefixed and not `.md`; another entry's folder is out of reach.
#[test]
fn l5_top_level_entry_resolves_one_segment() {
    let mut rc = site("publish", files());
    for instance in ["home", "about"] {
        call(&mut rc, "t.root", Some(instance));
        assert_eq!(
            rc.resolve_asset("cover.png").map(|a| a.url).as_deref(),
            Ok("cover.png")
        );
        for reference in [
            "blog/fig.png",
            "media/x.png",
            "_hidden.png",
            "./blog/../cover.png/x",
        ] {
            let r = rc.resolve_asset(reference);
            assert_eq!(code(&r), E_ASSET_MISSING, "{instance}: {reference}");
        }
        rc.exit_call();
    }
}

/// 04 M8, phase 13 decision C: only media types resolve, compared
/// case-insensitively; `.html`, `.js`, `.xml` and `.md` are E-MEDIA-TYPE,
/// before the file is looked up.
#[test]
fn r6_resolve_refuses_html_media() {
    let mut rc = site("publish", files());
    call(&mut rc, "t.kid", Some("a"));
    for reference in [
        "x.html", "x.js", "x.xml", "x.md", "gone.txt", "x%2Ehtml", "png",
    ] {
        let r = rc.resolve_asset(reference);
        assert_eq!(code(&r), E_MEDIA_TYPE, "{reference}: {r:?}");
    }
    assert_eq!(code(&rc.resolve_asset("UP.PNG")), "ok");
    assert_eq!(code(&rc.resolve_asset("module:page.html")), E_MEDIA_TYPE);
    assert!(is_media("a/b.JpEg") && is_media("x.heic") && !is_media(".png"));
}

/// R6, R7: a file the snapshot doesn't list, or lists without its
/// metadata, is E-ASSET-MISSING; the message names the entry's ID.
#[test]
fn r6_resolve_needs_the_file_and_its_metadata() {
    let mut rc = site("publish", files());
    call(&mut rc, "t.kid", Some("a"));
    for reference in ["gone.png", "bare.png"] {
        let d = rc.resolve_asset(reference).expect_err(reference);
        assert_eq!(d.code, E_ASSET_MISSING, "{reference}");
        assert_eq!(d.entry.as_ref().map(|e| e.as_str()), Some("a"));
    }
}

/// Requirement M5, 01 §2.4: `module:` looks in the calling module, then
/// its ancestors; ancestors never see a child's assets. The URL points at
/// `shared/m/<id>/<version>/` from the page.
#[test]
fn m5_module_asset_from_ancestor() {
    let mut rc = site("publish", files());
    call(&mut rc, "t.kid", Some("a"));
    let a = rc.resolve_asset("module:icons/rss.svg").expect("inherited");
    assert_eq!(a.url, "../../shared/m/t.root/1.2.0/icons/rss.svg");
    assert_eq!((a.mime.as_str(), a.width), ("image/svg+xml", Some(16)));
    // The child's own asset wins over its parent's.
    let b = rc.resolve_asset("module:icons/both.png").expect("own");
    assert_eq!(b.url, "../../shared/m/t.kid/0.3.1/icons/both.png");
    assert_eq!(b.width, Some(2));
    let k = rc.resolve_asset("module:kid only.png").expect("own");
    assert_eq!(k.url, "../../shared/m/t.kid/0.3.1/kid%20only.png");
    rc.exit_call();
    // The parent, rendering for the same instance, doesn't see it.
    call(&mut rc, "t.root", Some("a"));
    assert_eq!(
        code(&rc.resolve_asset("module:kid only.png")),
        E_ASSET_MISSING
    );
    let b = rc.resolve_asset("module:icons/both.png").expect("its own");
    assert_eq!(b.width, Some(1));
    rc.exit_call();
    // From the root page, the URL has no `../`.
    call(&mut rc, "t.root", Some("home"));
    let r = rc.resolve_asset("module:icons/rss.svg").expect("root page");
    assert_eq!(r.url, "shared/m/t.root/1.2.0/icons/rss.svg");
    for bad in [
        "module:../x.png",
        "module:/icons/rss.svg",
        "module:",
        "module:gone.png",
    ] {
        assert_eq!(code(&rc.resolve_asset(bad)), E_ASSET_MISSING, "{bad}");
    }
}

/// Requirement M5: a module the lock doesn't hold resolves nothing; the
/// lock's error is returned.
#[test]
fn m5_module_asset_needs_the_lock() {
    let mut rc = site("publish", files());
    call(&mut rc, "t.gone", Some("a"));
    let r = rc.resolve_asset("module:icons/rss.svg");
    assert_eq!(code(&r), crate::index::E_ASSEMBLY_MODULE, "{r:?}");
}

/// 01 §3.5: there is nothing to resolve against outside a call, in a call
/// without an instance, or for an instance that isn't a loaded entry (a
/// draft in a publish snapshot included).
#[test]
fn m5_resolve_needs_the_callers_instance() {
    let mut rc = site("publish", files());
    assert_eq!(code(&rc.resolve_asset("fig.png")), E_ASSET_CALLER);
    for instance in [None, Some("gone"), Some("d")] {
        call(&mut rc, "t.kid", instance);
        assert_eq!(
            code(&rc.resolve_asset("fig.png")),
            E_ASSET_CALLER,
            "{instance:?}"
        );
        rc.exit_call();
    }
    // In the editor's snapshot a draft is an instance like any other.
    let mut ed = site("editor", files());
    call(&mut ed, "t.kid", Some("d"));
    assert_eq!(code(&ed.resolve_asset("fig.png")), "ok");
    assert_eq!(
        code(&RenderCore::new().resolve_asset("fig.png")),
        E_SNAPSHOT
    );
}

/// R6, requirement M5: each success is recorded for its instance, once,
/// until the snapshot changes.
#[test]
fn r6_resolve_records_for_the_instance() {
    let mut rc = site("publish", files());
    call(&mut rc, "t.kid", Some("a"));
    for reference in ["fig.png", "./fig.png", "module:icons/rss.svg", "gone.png"] {
        let _ = rc.resolve_asset(reference);
    }
    rc.exit_call();
    let got: Vec<_> = rc
        .resolved
        .get("a")
        .into_iter()
        .flatten()
        .cloned()
        .collect();
    assert_eq!(
        got,
        [
            MediaCopy {
                source: "_source/blog/fig.png".into(),
                dest: "blog/a/fig.png".into(),
            },
            MediaCopy {
                source: "module:t.root@1.2.0/icons/rss.svg".into(),
                dest: "shared/m/t.root/1.2.0/icons/rss.svg".into(),
            },
        ]
    );
    let _ = rc.apply_delta(br#"{"version":1,"ops":[]}"#);
    assert!(rc.resolved.is_empty());
}

// --- build.copy-plan ---------------------------------------------------------

fn plan(rc: &RenderCore, id: &str) -> Vec<(String, String)> {
    rc.copy_plan(id)
        .expect("a plan")
        .into_iter()
        .map(|c| (c.source, c.dest))
        .collect()
}

fn plan_codes(rc: &RenderCore, id: &str) -> Vec<String> {
    rc.copy_plan(id)
        .expect_err("refused")
        .into_iter()
        .map(|d| d.code)
        .collect()
}

fn pair(source: &str, dest: &str) -> (String, String) {
    (source.to_owned(), dest.to_owned())
}

/// Entry `blog/<id>` of module `t.kid` with this title, front matter and
/// body.
pub(super) fn kid_entry(id: &str, title: &str, front: &str, body: &str) -> (String, String) {
    (
        format!("_source/blog/{id}.md"),
        format!(
            "+++\nid = \"{id}\"\nmodule = \"t.kid@0\"\n{front}+++\n::: title\n{title}\n:::\n\
             ::: body\n{body}\n:::\n"
        ),
    )
}

fn top_entry(id: &str, body: &str) -> (String, String) {
    (
        format!("_source/{id}.md"),
        entry(&format!("id = \"{id}\"\nmodule = \"t.root@1\"\n"), body),
    )
}

/// R6, 04 M12(a): the plan copies the media of the title and body and the
/// header `image` next to the page, each once, sorted by `dest`; URLs and
/// absolute paths are left alone; the site's default image isn't in it.
#[test]
fn r6_copy_plan_lists_the_entrys_media() {
    let rc = site_with(
        "publish",
        files(),
        &[kid_entry(
            "p",
            "A ![t](img/fig.png) title",
            "image = \"UP.PNG\"\n",
            "![b](fig.png) ![again](./fig.png) ![far](https://example.org/x.png) \
             ![abs](/media/x.png) ![d](data:image/png;base64,AA) ![v](clip.mp4)",
        )],
    );
    assert_eq!(
        plan(&rc, "p"),
        [
            pair("_source/blog/UP.PNG", "blog/p/UP.PNG"),
            pair("_source/blog/clip.mp4", "blog/p/clip.mp4"),
            pair("_source/blog/fig.png", "blog/p/fig.png"),
            pair("_source/blog/img/fig.png", "blog/p/img/fig.png"),
        ]
    );
    // A top-level entry's media sit in its page folder; the root's at the
    // site root.
    let rc = site_with("publish", files(), &[top_entry("top", "![c](cover.png)")]);
    assert_eq!(
        plan(&rc, "top"),
        [pair("_source/cover.png", "top/cover.png")]
    );
    assert!(plan(&rc, "a").is_empty());
}

/// 04 M8, phase 13 decision C: `.html`, `.js`, `.xml` and `.md` media are
/// never copied (E-MEDIA-TYPE), whether a Markdown image or the header
/// `image` names them; the header's error names its field.
#[test]
fn r6_copy_plan_refuses_html_media() {
    let rc = site_with(
        "publish",
        files(),
        &[kid_entry(
            "p",
            "T",
            "image = \"x.js\"\n",
            "![a](x.html) ![b](x.xml) ![c](x.md) ![ok](fig.png)",
        )],
    );
    let e = rc.copy_plan("p").expect_err("refused");
    assert_eq!(
        e.iter().map(|d| d.code.as_str()).collect::<Vec<_>>(),
        [E_MEDIA_TYPE; 4]
    );
    assert_eq!(e[3].field.as_deref(), Some("image"));
    assert!(
        e.iter()
            .all(|d| d.entry.as_ref().map(|i| i.as_str()) == Some("p"))
    );
}

/// R6, 04 M8: a missing file, a parent folder and, for a top-level entry,
/// another folder or a `_`-prefixed file (L5) fail the plan, as they fail
/// `assets.resolve`.
#[test]
fn m8_copy_plan_refuses_what_doesnt_resolve() {
    let rc = site_with(
        "publish",
        files(),
        &[
            kid_entry("p", "T", "", "![a](gone.png) ![b](../cover.png)"),
            top_entry("top", "![c](blog/fig.png) ![d](_hidden.png)"),
        ],
    );
    assert_eq!(plan_codes(&rc, "p"), [E_ASSET_MISSING, E_ASSET_MISSING]);
    assert_eq!(plan_codes(&rc, "top"), [E_ASSET_MISSING, E_ASSET_MISSING]);
}

/// Phase 13 security review: destinations fold as the host's output tree
/// folds them (`SafePath::folded`), so `ß` and `SS` collide here, with this
/// code, rather than later in the host.
#[test]
fn m8_copy_plan_folds_like_the_output_tree() {
    let mut f = files();
    if let Some(list) = f.as_array_mut() {
        list.push(png("_source/blog/straße.png"));
        list.push(png("_source/blog/STRASSE.png"));
    }
    let rc = site_with(
        "publish",
        f,
        &[kid_entry(
            "p",
            "T",
            "",
            "![a](straße.png) ![b](STRASSE.png)",
        )],
    );
    let e = rc.copy_plan("p").expect_err("collides");
    assert_eq!(
        e.iter().map(|d| d.code.as_str()).collect::<Vec<_>>(),
        [E_MEDIA_COLLISION],
        "{e:?}"
    );
}

/// 04 M8, phase 13 decision C: two sources on one `dest`, compared
/// case-insensitively, are E-MEDIA-COLLISION.
#[test]
fn m8_copy_plan_collisions_are_case_folded() {
    let mut f = files();
    if let Some(list) = f.as_array_mut() {
        list.push(png("_source/blog/Fig.png"));
    }
    let rc = site_with(
        "publish",
        f,
        &[kid_entry(
            "p",
            "T",
            "",
            "![a](fig.png) ![b](Fig.png) ![c](fig.png)",
        )],
    );
    let e = rc.copy_plan("p").expect_err("collides");
    assert_eq!(
        e.iter().map(|d| d.code.as_str()).collect::<Vec<_>>(),
        [E_MEDIA_COLLISION]
    );
    let m = &e[0].message;
    assert!(
        m.contains("_source/blog/fig.png") && m.contains("_source/blog/Fig.png"),
        "{m}"
    );
}

/// Requirement M5, R6: what the module resolved for the instance joins the
/// plan, module assets under `shared/m/`; another instance's doesn't.
#[test]
fn m5_copy_plan_adds_what_the_module_resolved() {
    let mut rc = site_with(
        "publish",
        files(),
        &[kid_entry("p", "T", "", "![a](fig.png)")],
    );
    call(&mut rc, "t.kid", Some("p"));
    for r in [
        "module:icons/rss.svg",
        "module:icons/both.png",
        "fig.png",
        "doc.pdf",
    ] {
        assert_eq!(code(&rc.resolve_asset(r)), "ok", "{r}");
    }
    rc.exit_call();
    call(&mut rc, "t.kid", Some("a"));
    assert_eq!(code(&rc.resolve_asset("UP.PNG")), "ok");
    rc.exit_call();
    assert_eq!(
        plan(&rc, "p"),
        [
            pair("_source/blog/doc.pdf", "blog/p/doc.pdf"),
            pair("_source/blog/fig.png", "blog/p/fig.png"),
            pair(
                "module:t.kid@0.3.1/icons/both.png",
                "shared/m/t.kid/0.3.1/icons/both.png"
            ),
            pair(
                "module:t.root@1.2.0/icons/rss.svg",
                "shared/m/t.root/1.2.0/icons/rss.svg"
            ),
        ]
    );
    assert_eq!(
        plan(&rc, "a"),
        [pair("_source/blog/UP.PNG", "blog/a/UP.PNG")]
    );
}

/// Spec §7.5, 04 M12(a): a placed excerpt's `copy` file is copied like an
/// image; a file no element of the capture uses is not.
#[test]
fn r6_copy_plan_copies_placed_excerpt_files() {
    let capture = "[q1]\nref = \"essay2025\"\nsource = \"https://example.org/essay\"\n\
         captured = 2026-12-10T14:03:00Z\n\
         html = '''<p>The margin is where readers think.</p>\
         <img src=\"https://example.org/fig.png\" alt=\"A margin\">'''\n\n\
         [q1.selector.quote]\nexact = \"is where readers think\"\n\n\
         [[q1.media]]\nsrc = \"https://example.org/fig.png\"\nchoice = \"copy\"\n\
         file = \"img/fig.png\"\n\n\
         [[q1.media]]\nsrc = \"https://example.org/old.png\"\nchoice = \"copy\"\n\
         file = \"UP.PNG\"\n\n";
    let src = format!(
        "+++\nid = \"ex\"\nmodule = \"t.kid@0\"\n+++\n::: title\nT\n:::\n::: body\n\
         As one essay puts it:\n\n![](ex:q1)\n:::\n::: references\n[essay2025]\n\
         type = \"webpage\"\ntitle = \"Thinking in the Margin\"\n\
         URL = \"https://example.org/essay\"\n:::\n::: excerpts\n{capture}:::\n"
    );
    let rc = site_with(
        "publish",
        files(),
        &[("_source/blog/ex.md".to_owned(), src)],
    );
    assert_eq!(
        plan(&rc, "ex"),
        [pair("_source/blog/img/fig.png", "blog/ex/img/fig.png")]
    );
}

/// D9, T4.7: publish snapshots only; a draft and an unknown ID alike are
/// E-SNAPSHOT.
#[test]
fn d9_copy_plan_is_for_published_entries() {
    let rc = site("publish", files());
    for id in ["d", "gone"] {
        assert_eq!(plan_codes(&rc, id), [E_SNAPSHOT], "{id}");
    }
    let ed = site("editor", files());
    assert_eq!(plan_codes(&ed, "a"), [crate::assemble::E_ASSEMBLY_PROFILE]);
}
