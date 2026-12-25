//! The site fixtures in `tests/sites/` built end to end (phase 13 tasks 7
//! and 9; 02 §2.2, §3.4; 01 §3.6 items 3–4; 04 M8, M12(a); D9, D10).
//!
//! Needs `target/render-core.wasm` (`cargo xtask build-wasm`) and the test
//! module packages in `target/test-modules/packages/` (`cargo xtask
//! test-modules --build-only`); a missing one fails with that instruction,
//! never skips (phase 07 decision G). `UPDATE_GOLDEN=1` rewrites
//! `tests/sites/expected.json`, whose site tree ids CI checks on three OSes.
//!
//! The renderers' bytes differ between OSes, as render-core.wasm's do in
//! the determinism job, so each build runs on a copy of the fixture whose
//! lock pins the packages built on this machine (04 M11 still checks
//! them). The site tree doesn't depend on those bytes. The checked-in locks
//! pin the macOS aarch64 build, so `camilla build` runs on the fixtures
//! as they are there; [`h_fixture_locks_pin_the_packages_built_here`]
//! keeps them current.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bytes::Bytes;
use engine::{Built, Workspace, tree::hex};
use model::Diagnostic;
use module_host::HostEngine;
use module_host::cache::load_component;
use module_host::linker::{BuildBudget, ModuleHost};
use module_host::pool::CallPool;
use module_host::rc::RenderCoreHost;
use module_host::registry::Registry;
use store::{Key, LocalFs, Precondition, Store, WorkspaceFolder};

const FIXTURES: [&str; 3] = ["basic", "contrib", "shared-libs"];

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// xtask's rule for the target folder, shared by every reader (DEC-14 D1).
mod target_dir {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../xtask/src/target_dir.rs"
    ));
}

/// Where xtask writes its artifacts: `CARGO_TARGET_DIR`, read from the
/// root when relative, else `<repo>/target` (phase 14 decision N).
fn target() -> PathBuf {
    target_dir::target_dir(&repo(), std::env::var_os("CARGO_TARGET_DIR"))
}

fn read_artifact(path: &Path, how: &str) -> Vec<u8> {
    fs::read(path).unwrap_or_else(|e| panic!("{}: {e}; run `{how}` first", path.display()))
}

/// Every file under `dir`, as (`/`-separated path relative to `dir`, bytes).
fn files_under(dir: &Path, rel: &str, out: &mut Vec<(String, Vec<u8>)>) {
    let mut names: Vec<_> = fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|e| e.unwrap().file_name())
        .collect();
    names.sort();
    for name in names {
        let name = name.to_str().unwrap().to_owned();
        let path = dir.join(&name);
        let r = if rel.is_empty() {
            name
        } else {
            format!("{rel}/{name}")
        };
        if path.is_dir() {
            files_under(&path, &r, out);
        } else {
            out.push((r, fs::read(&path).unwrap()));
        }
    }
}

/// A fresh data folder holding every test module package.
async fn data_folder() -> (tempfile::TempDir, LocalFs) {
    let dir = tempfile::tempdir().unwrap();
    let store = LocalFs::open(dir.path().join("data")).unwrap();
    let packages = target().join("test-modules/packages");
    if !packages.is_dir() {
        panic!(
            "{} is missing; run `cargo xtask test-modules --build-only` first",
            packages.display()
        );
    }
    let mut files = Vec::new();
    files_under(&packages, "", &mut files);
    for (rel, bytes) in files {
        let key = Key::parse(&format!("modules/{rel}")).unwrap();
        store
            .put(&key, Bytes::from(bytes), Precondition::None)
            .await
            .unwrap();
    }
    (dir, store)
}

fn packages() -> PathBuf {
    target().join("test-modules/packages")
}

fn sha256_hex(bytes: &[u8]) -> String {
    <sha2::Sha256 as sha2::Digest>::digest(bytes)
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect()
}

/// `site`'s lock with each row's sha256 set to the package built here.
fn pinned_lock(site: &Path) -> String {
    let lock = fs::read_to_string(site.join("_source/_site/modules.lock")).unwrap();
    let (mut id, mut version) = (String::new(), String::new());
    let mut out = String::new();
    for line in lock.lines() {
        let value = |key: &str| {
            line.strip_prefix(key)
                .and_then(|r| r.strip_prefix(" = \""))
                .and_then(|r| r.strip_suffix('"'))
                .map(str::to_owned)
        };
        if let Some(v) = value("id") {
            id = v;
        } else if let Some(v) = value("version") {
            version = v;
        }
        if value("sha256").is_some() {
            let pkg = packages().join(&id).join(&version).join("package.sitemod");
            let bytes = read_artifact(&pkg, "cargo xtask test-modules --build-only");
            out.push_str(&format!("sha256 = \"{}\"\n", sha256_hex(&bytes)));
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

/// A copy of the folder `site` whose lock pins the packages built here.
fn pinned_copy(site: &Path) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let mut files = Vec::new();
    files_under(site, "", &mut files);
    for (rel, bytes) in files {
        let to = dir.path().join(rel);
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::write(to, bytes).unwrap();
    }
    fs::write(
        dir.path().join("_source/_site/modules.lock"),
        pinned_lock(site),
    )
    .unwrap();
    dir
}

/// Builds a pinned copy of the fixture folder `site` on a fresh host.
async fn build(site: &Path) -> Result<Built, Vec<Diagnostic>> {
    build_in_place(pinned_copy(site).path()).await
}

/// Builds the folder `site`, already pinned ([`copy_of`]), on a fresh host.
async fn build_in_place(site: &Path) -> Result<Built, Vec<Diagnostic>> {
    let (_dir, store) = data_folder().await;
    let (registry, scan) = Registry::scan(&store).await.unwrap();
    assert!(scan.is_empty(), "{scan:#?}");
    let engine = HostEngine::new().unwrap();
    let ws = WorkspaceFolder::open(site).unwrap();
    let inputs = engine::gather(Workspace::Folder(&ws), &store, &registry, &engine).await?;
    let wasm = read_artifact(&target().join("render-core.wasm"), "cargo xtask build-wasm");
    let (rc, _) = load_component(&engine, &store, &wasm).await.unwrap();
    let rc = RenderCoreHost::new(&engine, &rc).unwrap();
    let host = ModuleHost::new(&engine, rc, Arc::new(CallPool::new().unwrap()));
    engine::build(&inputs, &registry, &host, &BuildBudget::start())
}

async fn build_ok(site: &Path) -> Built {
    match build(site).await {
        Ok(b) => b,
        Err(ds) => panic!("{} failed: {ds:#?}", site.display()),
    }
}

fn fixture(name: &str) -> PathBuf {
    repo().join("tests/sites").join(name)
}

/// A pinned copy of a fixture to change; build it with [`build_in_place`].
fn copy_of(name: &str) -> tempfile::TempDir {
    pinned_copy(&fixture(name))
}

fn codes(ds: &[Diagnostic]) -> Vec<&str> {
    ds.iter().map(|d| d.code.as_str()).collect()
}

fn paths(b: &Built) -> Vec<&str> {
    b.tree.files().map(|(p, _)| p).collect()
}

/// 01 §3.6 items 3–4, 02 §3.4: two fresh builds of each fixture give the
/// same bytes, and its site tree id is the one `expected.json` records.
#[tokio::test]
async fn x1_fixtures_build_twice_identically_with_the_expected_tree_ids() {
    let mut ids = BTreeMap::new();
    for name in FIXTURES {
        let a = build_ok(&fixture(name)).await;
        let b = build_ok(&fixture(name)).await;
        assert!(a.tree == b.tree, "{name}: two builds differ");
        ids.insert(
            name.to_owned(),
            hex(&a.tree.tree_id_under(engine::SITE_DIR)),
        );
    }
    let path = fixture("expected.json");
    let got = format!("{}\n", serde_json::to_string_pretty(&ids).unwrap());
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        fs::write(&path, &got).unwrap();
        return;
    }
    let want = fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{}: {e}; run with UPDATE_GOLDEN=1", path.display()));
    assert_eq!(
        got, want,
        "site tree ids changed; review, then UPDATE_GOLDEN=1"
    );
}

/// 04 M12(a), D9: the draft and the image only it uses never reach
/// `site/` or the commit; unreferenced files stay local too.
#[tokio::test]
async fn m12a_drafts_and_draft_only_media_stay_local() {
    let b = build_ok(&fixture("basic")).await;
    let all = paths(&b);
    assert!(
        all.iter()
            .all(|p| !p.contains("a-draft") && !p.contains("secret")),
        "{all:#?}"
    );
    for (p, d) in b.tree.files() {
        let text = String::from_utf8_lossy(d);
        assert!(
            !text.contains("a-draft") && !text.contains("secret.webp"),
            "{p}"
        );
    }
    assert_eq!(
        b.carry,
        [
            "_source/_site/config.toml",
            "_source/_site/modules.lock",
            "_source/blog/fig.png",
            "_source/blog/on-margins.md",
            "_source/blog/photo.jpg",
            "_source/img/default.jpg",
            "_source/index.md",
        ]
    );
    assert_eq!(
        b.local_only,
        [
            "_source/_drafts/01jfz3k2q8m4v7x9b2c5d8e1f9/entry.md",
            "_source/_drafts/01jfz3k2q8m4v7x9b2c5d8e1f9/hidden.webp",
            "_source/blog/a-draft.md",
            "_source/blog/secret.webp",
            "_source/notes.txt"
        ]
    );
}

/// DEC-35, D9, 04 M12(a), T6.9: a draft in `_source/_drafts/`, which has no
/// `draft = true`, stays local with its picture, and nothing published
/// holds its title, its ID or the address it remembers. A header that
/// can't be read changes nothing, and the build goes on.
#[tokio::test]
async fn m12a_drafts_folder_stays_local() {
    let dir = copy_of("basic");
    let draft = "_source/_drafts/01jfz3k2q8m4v7x9b2c5d8e1f9";
    let want = build_ok(&fixture("basic")).await;
    for broken in [false, true] {
        let entry = dir.path().join(draft).join("entry.md");
        if broken {
            let text = fs::read_to_string(&entry).unwrap();
            fs::write(&entry, text.replacen("+++", "+++\ndraft = \"no\"", 1)).unwrap();
        }
        let b = build_ok(dir.path()).await;
        assert!(
            b.carry.iter().all(|p| !p.contains("_drafts")),
            "{:?}",
            b.carry
        );
        assert!(b.local_only.contains(&format!("{draft}/entry.md")));
        assert!(b.local_only.contains(&format!("{draft}/hidden.webp")));
        for (p, d) in b.tree.files() {
            let text = String::from_utf8_lossy(d);
            for gone in [
                "_drafts",
                "hidden.webp",
                "01jfz3k2q8m4v7x9b2c5d8e1f9",
                "remembered-address",
                "A draft without an address",
            ] {
                assert!(!p.contains(gone) && !text.contains(gone), "{p}: {gone}");
            }
        }
        assert!(b.tree == want.tree, "the draft changed the site");
    }
}

/// R6, R7, decision D, DEC-25: the basic fixture's outputs.
#[tokio::test]
async fn r6_basic_publishes_pages_media_aux_and_reports() {
    let b = build_ok(&fixture("basic")).await;
    let all = paths(&b);
    let default = all
        .iter()
        .find(|p| p.starts_with("site/shared/media/default."))
        .expect("the default image");
    assert!(default.ends_with(".jpg") && default.len() == "site/shared/media/default.".len() + 16);
    for p in [
        ".site/build.json",
        ".site/check-plan.json",
        "site/blog/on-margins/feed.xml",
        "site/blog/on-margins/fig.png",
        "site/blog/on-margins/index.html",
        "site/blog/on-margins/photo.jpg",
        "site/index.html",
        "site/shared/m/t.page/0.1.0/assets/icon.svg",
    ] {
        assert!(all.contains(&p), "{p} missing: {all:#?}");
    }
    assert_eq!(all.len(), 9, "{all:#?}");
    // Copies are the source bytes (02 §3.1: the same git blobs).
    let src = fs::read(fixture("basic").join("_source/blog/fig.png")).unwrap();
    assert_eq!(b.tree.get("site/blog/on-margins/fig.png"), Some(&src[..]));
}

/// D10, DEC-19: location, owner and camera metadata in carried photos is
/// reported per file; clean images aren't.
#[tokio::test]
async fn d10_photo_metadata_is_reported() {
    let b = build_ok(&fixture("basic")).await;
    let warned: Vec<&Diagnostic> = b
        .warnings
        .iter()
        .filter(|d| d.code == "W-MEDIA-METADATA")
        .collect();
    assert_eq!(warned.len(), 1, "{warned:#?}");
    assert!(warned[0].message.contains("_source/blog/photo.jpg"));
    let kinds: Vec<&str> = b.metadata["_source/blog/photo.jpg"]
        .iter()
        .map(|f| f.kind.as_str())
        .collect();
    assert!(kinds.contains(&"location"), "{kinds:?}");
    assert_eq!(b.metadata.len(), 1);
}

/// 02 §3.4: `build.json` is deterministic (no timestamps), records the
/// trees, hashes and pages, and the check plan matches its hash.
#[tokio::test]
async fn x1_build_json_has_the_trees_hashes_and_pages() {
    let b = build_ok(&fixture("basic")).await;
    let v: serde_json::Value =
        serde_json::from_slice(b.tree.get(".site/build.json").unwrap()).unwrap();
    let keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
    assert_eq!(
        keys,
        [
            "check_plan_sha256",
            "editor",
            "host_api",
            "katex",
            "modules_lock_sha256",
            "pages",
            "render_core",
            "schema",
            "site_tree",
            "source_tree",
        ]
    );
    assert_eq!(v["site_tree"], hex(&b.tree.tree_id_under(engine::SITE_DIR)));
    assert_eq!(v["host_api"], "site:module@0.1.0");
    assert_eq!(v["katex"], "0.18.10");
    assert_eq!(v["pages"]["blog/on-margins/"]["entry"], "on-margins");
    assert_eq!(v["pages"]["blog/on-margins/"]["module"], "t.page@0.1.0");
    let plan = b.tree.get(".site/check-plan.json").unwrap();
    assert_eq!(v["check_plan_sha256"], sha256_hex(plan));
    // The source tree is git's id of the carried files (02 §3.3 item 1).
    let lock = pinned_lock(&fixture("basic"));
    let carried = b.carry.iter().map(|p| {
        let bytes = if p.ends_with("modules.lock") {
            lock.clone().into_bytes()
        } else {
            fs::read(fixture("basic").join(p)).unwrap()
        };
        (
            p.strip_prefix("_source/").unwrap(),
            engine::tree::blob_id(&bytes),
        )
    });
    assert_eq!(v["source_tree"], hex(&engine::tree::tree_id(carried)));
}

/// Phase 12 B: a library used by several pages is published once, hashed,
/// and each page names it.
#[tokio::test]
async fn m1b_shared_library_is_published_once() {
    let b = build_ok(&fixture("shared-libs")).await;
    let libs: Vec<&str> = paths(&b)
        .into_iter()
        .filter(|p| p.starts_with("site/shared/lib/t.page/"))
        .collect();
    assert_eq!(libs.len(), 2, "{libs:#?}");
    let pick = |ext: &str| {
        let f = libs.iter().find(|p| p.ends_with(ext)).expect(ext);
        let name = f.rsplit('/').next().unwrap();
        // badge.<12 hex>.<ext>
        assert_eq!(name.len(), "badge.".len() + 12 + ext.len(), "{f}");
        name.to_owned()
    };
    let (css, js) = (pick(".css"), pick(".js"));
    for page in [
        "site/index.html",
        "site/blog/one/index.html",
        "site/blog/two/index.html",
    ] {
        let html = String::from_utf8_lossy(b.tree.get(page).unwrap()).into_owned();
        assert!(html.contains(&css) && html.contains(&js), "{page}");
    }
    let two = String::from_utf8_lossy(b.tree.get("site/blog/two/index.html").unwrap()).into_owned();
    assert!(
        two.contains("src=\"../../shared/m/t.page/0.1.0/assets/icon.svg\" alt=\"\" width=\"16\" height=\"16\""),
        "{two}"
    );
}

/// A5: a module with no page publishes only its aux file, and its
/// contributions reach the other pages.
#[tokio::test]
async fn a5_contributions_and_a_pageless_module() {
    let b = build_ok(&fixture("contrib")).await;
    assert_eq!(
        paths(&b),
        [
            ".site/build.json",
            ".site/check-plan.json",
            "site/index.html",
            "site/news/feed.xml"
        ]
    );
    let html = String::from_utf8_lossy(b.tree.get("site/index.html").unwrap()).into_owned();
    assert!(html.contains("href=\"news/feed.xml\""), "{html}");
    assert!(codes(&b.warnings).contains(&"W-SLOT-NEEDS-JS"));
}

/// 04 M8, D4: a linked media file is left out of the build, so the entry
/// that uses it fails the build.
#[cfg(unix)]
#[tokio::test]
async fn m8_linked_media_fails_the_build() {
    let site = copy_of("basic");
    let outside = tempfile::tempdir().unwrap();
    fs::write(outside.path().join("fig.png"), b"not yours").unwrap();
    let fig = site.path().join("_source/blog/fig.png");
    fs::remove_file(&fig).unwrap();
    std::os::unix::fs::symlink(outside.path().join("fig.png"), &fig).unwrap();
    let ds = build_in_place(site.path()).await.unwrap_err();
    let c = codes(&ds);
    assert!(c.contains(&"W-SOURCE-REFUSED"), "{ds:#?}");
    assert!(
        ds.iter()
            .any(|d| d.is_error() && d.message.contains("fig.png")),
        "{ds:#?}"
    );
}

/// 04 M8: media above the entry's folder and non-media files are never
/// copied; the build fails.
#[tokio::test]
async fn m8_parent_folder_and_html_media_fail_the_build() {
    for (body, file, code) in [
        ("![up](../img/default.jpg)", None, "E-ASSET-MISSING"),
        (
            "![page](page.html)",
            Some("_source/blog/page.html"),
            "E-MEDIA-TYPE",
        ),
        (
            "![script](x.svgz)",
            Some("_source/blog/x.svgz"),
            "E-MEDIA-TYPE",
        ),
    ] {
        let site = copy_of("basic");
        if let Some(f) = file {
            fs::write(site.path().join(f), b"<script>alert(1)</script>").unwrap();
        }
        let entry = site.path().join("_source/blog/on-margins.md");
        let src = fs::read_to_string(&entry).unwrap();
        fs::write(&entry, src.replace("![A figure](fig.png)", body)).unwrap();
        let ds = build_in_place(site.path()).await.unwrap_err();
        assert!(codes(&ds).contains(&code), "{body}: {ds:#?}");
    }
}

/// DEC-25, 02 §2.2: a page whose assembly fails publishes nothing, aux
/// files included, and fails the whole build.
#[tokio::test]
async fn dec25_assembly_failure_fails_the_build() {
    let site = copy_of("basic");
    let entry = site.path().join("_source/blog/on-margins.md");
    let src = fs::read_to_string(&entry).unwrap();
    // A search index needs the list-search runtime, which this host doesn't
    // publish yet (phase 18): assembly refuses the page.
    fs::write(
        &entry,
        src.replace("feed = true", "feed = true\nlist = true"),
    )
    .unwrap();
    let ds = build_in_place(site.path()).await.unwrap_err();
    assert!(codes(&ds).contains(&"E-ASSEMBLY-RESOURCE"), "{ds:#?}");
}

/// Phase 13 H: the checked-in locks pin the test packages as this
/// machine's OS builds them, so `camilla build` runs on the fixtures
/// unchanged. Renderer bytes differ by OS, so this holds on macOS aarch64
/// only, where the locks were made.
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn h_fixture_locks_pin_the_packages_built_here() {
    for name in FIXTURES {
        let site = fixture(name);
        let lock = fs::read_to_string(site.join("_source/_site/modules.lock")).unwrap();
        assert_eq!(
            lock,
            pinned_lock(&site),
            "{name}: a test module changed; pin its new sha256 in the fixture's lock"
        );
    }
}

/// 04 M9 (phase 13 security review): a file of 100 MiB or more is never
/// read. Unreferenced, it stays local and the build passes even though it
/// can't be opened; used by an entry, it fails the build with
/// `E-MEDIA-SIZE`, since GitHub refuses it.
#[cfg(unix)]
#[tokio::test]
async fn m9_oversized_files_are_never_read() {
    use std::os::unix::fs::PermissionsExt;
    let big = |path: &Path| {
        let f = fs::File::create(path).unwrap();
        f.set_len(100 << 20).unwrap(); // sparse: no bytes written
        fs::set_permissions(path, fs::Permissions::from_mode(0o000)).unwrap();
    };
    let site = copy_of("basic");
    big(&site.path().join("_source/disk.img"));
    // Listed by size, never read: this holds as root too, where mode 000
    // doesn't stop a read (second security review).
    let (_dir, store) = data_folder().await;
    let (registry, _) = Registry::scan(&store).await.unwrap();
    let engine = HostEngine::new().unwrap();
    let ws = WorkspaceFolder::open(site.path()).unwrap();
    let inputs = engine::gather(Workspace::Folder(&ws), &store, &registry, &engine)
        .await
        .unwrap();
    assert_eq!(inputs.oversized.get("_source/disk.img"), Some(&(100 << 20)));
    assert!(!inputs.files.contains_key("_source/disk.img"));
    let b = build_in_place(site.path())
        .await
        .expect("an unread file stays local");
    assert!(
        b.local_only.contains(&"_source/disk.img".to_owned()),
        "{:?}",
        b.local_only
    );

    big(&site.path().join("_source/blog/huge.png"));
    let entry = site.path().join("_source/blog/on-margins.md");
    let src = fs::read_to_string(&entry).unwrap();
    fs::write(
        &entry,
        src.replace("![A figure](fig.png)", "![Huge](huge.png)"),
    )
    .unwrap();
    let ds = build_in_place(site.path()).await.unwrap_err();
    assert!(
        ds.iter()
            .any(|d| d.code == "E-MEDIA-SIZE" && d.message.contains("huge.png")),
        "{ds:#?}"
    );
    assert!(!codes(&ds).contains(&"E-BUILD-IO"), "{ds:#?}");
}

/// 04 M6, T8.3: an SVG copied next to a page passes the `svg` profile, so
/// its script, event handlers and outside references never reach `site/`.
#[tokio::test]
async fn m6_published_svg_is_cleaned() {
    let site = copy_of("basic");
    fs::write(
        site.path().join("_source/blog/evil.svg"),
        "<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" \
         width=\"8\" height=\"8\" onload=\"alert(1)\"><script>alert(2)</script>\
         <a xlink:href=\"javascript:alert(3)\"><circle r=\"4\"/></a>\
         <use href=\"https://example.org/x.svg#y\"/></svg>",
    )
    .unwrap();
    let entry = site.path().join("_source/blog/on-margins.md");
    let src = fs::read_to_string(&entry).unwrap();
    fs::write(
        &entry,
        src.replace("![A figure](fig.png)", "![Evil](evil.svg)"),
    )
    .unwrap();
    let b = build_in_place(site.path()).await.expect("builds");
    let svg =
        String::from_utf8_lossy(b.tree.get("site/blog/on-margins/evil.svg").unwrap()).into_owned();
    for bad in ["onload", "script", "javascript", "example.org"] {
        assert!(!svg.contains(bad), "{bad} in {svg}");
    }
    assert!(svg.contains("<circle"), "{svg}");
}
