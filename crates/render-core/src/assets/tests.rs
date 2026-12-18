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

fn png(path: &str) -> Value {
    file(path, "image/png", Some((640, 480)))
}

/// A publish site: `blog/a` (module `t.kid`), the root (`t.root`), the
/// top-level `about` and a draft `blog/d`; module assets in both modules.
pub(super) fn site(profile: &str, files: Value) -> RenderCore {
    let snap = json!({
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
        "entries": [
            {"path": "_source/blog/a.md", "source": entry("id = \"a\"\nmodule = \"t.kid@0\"\n", "B")},
            {"path": "_source/blog/d.md",
             "source": entry("id = \"d\"\nmodule = \"t.kid@0\"\ndraft = true\n", "B")},
            {"path": "_source/index.md", "source": entry("id = \"home\"\nmodule = \"t.root@1\"\n", "B")},
            {"path": "_source/about.md", "source": entry("id = \"about\"\nmodule = \"t.root@1\"\n", "B")},
        ],
    });
    let mut rc = RenderCore::new();
    let loaded = rc.load(&serde_json::to_vec(&snap).unwrap_or_default());
    assert!(loaded.is_ok(), "{loaded:?}");
    rc
}

fn files() -> Value {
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

fn call(rc: &mut RenderCore, module: &str, instance: Option<&str>) {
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
        crate::diag::E_SNAPSHOT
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
