//! The preview capability route `/p/{cap}/…` and preview delivery,
//! `/preview/bundle` and `/preview/snapshot` (04 M4, M8, T3.1, T3.2; 01
//! §6.2, §6.4, §7.1, §7.4; DEC-14 D6, D9; phase 14 task 10 and plan
//! decision I), and the preview code of phase 15 (decision D): jco glue
//! under `/p/{cap}/g/…` and package files under `/p/{cap}/m/…`.
//!
//! The module tests need the test packages from `cargo xtask test-modules
//! --build-only`; a missing one fails with that command (phase 07
//! decision G: never skip).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::io::{Read, Write};

use api::routes::cap::IMMUTABLE;
use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode};
use common::{Session, Svc, body, header, json, req, test_module_file, test_package};
use module_host::cache::sha256_hex;
use secrecy::ExposeSecret;
use serde_json::{Value, json};

const ENTRY_A: &[u8] = b"+++\nid = \"01jd0000000000000000000000\"\nmodule = \"t.page\"\n+++\n::: title\nA\n:::\n::: body\nText.\n:::\n";
const DRAFT_B: &[u8] = b"+++\nid = \"01jd0000000000000000000001\"\nmodule = \"t.page\"\ndraft = true\n+++\n::: title\nB\n:::\n::: body\nDraft.\n:::\n";
/// Inside the test PNG; must never reach a snapshot (D6).
const CANARY: &str = "MEDIA-BYTES-CANARY-5d1f";
const PNG_PATH: &str = "_source/img/pic.png";

/// A valid 2×3 grayscale PNG with [`CANARY`] in a `tEXt` chunk.
fn png() -> Vec<u8> {
    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend(u32::try_from(data.len()).unwrap().to_be_bytes());
        out.extend(kind);
        out.extend(data);
        let mut crc = flate2::Crc::new();
        crc.update(kind);
        crc.update(data);
        out.extend(crc.sum().to_be_bytes());
    }
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend(2u32.to_be_bytes());
    ihdr.extend(3u32.to_be_bytes());
    ihdr.extend([8, 0, 0, 0, 0]);
    chunk(&mut png, b"IHDR", &ihdr);
    chunk(&mut png, b"tEXt", format!("Comment\0{CANARY}").as_bytes());
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    z.write_all(&[0, 1, 2, 0, 3, 4, 0, 5, 6]).unwrap();
    chunk(&mut png, b"IDAT", &z.finish().unwrap());
    chunk(&mut png, b"IEND", &[]);
    png
}

async fn site() -> Svc {
    let png = png();
    Svc::with_files(&[
        ("_source/a.md", ENTRY_A),
        ("_source/b.md", DRAFT_B),
        (PNG_PATH, &png),
        ("_source/_site/logo.png", &png[..png.len() - 1]),
        ("_source/_site/config.toml", b"title = \"Example\"\n"),
        ("_source/data.json", b"{\"secret\": 1}"),
    ])
    .await
}

/// What the sandboxed, opaque-origin frame sends: cross-site, `Origin:
/// null`, no cookie, no session header (01 §6.4).
fn frame(method: Method, path: &str) -> Request<Body> {
    req(method, path)
        .header("sec-fetch-site", "cross-site")
        .header("origin", "null")
        .body(Body::empty())
        .unwrap()
}

/// The session's capability prefix, `/p/<cap>/`.
fn prefix(svc: &Svc, s: &Session) -> String {
    let sid = s.cookie.strip_prefix("sid=").unwrap();
    let cap = svc.state.sessions.check(&[sid], &s.token).unwrap();
    format!("/p/{}/", cap.expose_secret())
}

/// 04 M4: the headers every `/p/` response carries, errors included.
fn assert_contained(h: &HeaderMap, what: &str) {
    assert!(
        header(h, "content-security-policy").starts_with("sandbox"),
        "{what}"
    );
    assert_eq!(header(h, "x-content-type-options"), "nosniff", "{what}");
    assert_eq!(header(h, "referrer-policy"), "no-referrer", "{what}");
    assert_eq!(header(h, "access-control-allow-origin"), "*", "{what}");
    assert!(
        h.get("access-control-allow-credentials").is_none(),
        "{what}"
    );
}

/// 04 M4, T3.2: every `/p/` response, success, 404 and wrong method, is
/// contained; successes are immutable, errors never cached.
#[tokio::test]
async fn m4_every_p_response_is_contained() {
    let svc = site().await;
    let s = svc.session().await;
    let p = prefix(&svc, &s);
    let rc = format!("{p}rc/{}.wasm", sha256_hex(&svc.state.render_core));
    let pic = format!("{p}media/{}", sha256_hex(&png()));
    let stranger = format!("/p/{}/rc/{}.wasm", "a".repeat(64), "b".repeat(64));
    for (method, path, status) in [
        (Method::GET, rc.clone(), StatusCode::OK),
        (Method::HEAD, rc.clone(), StatusCode::OK),
        (Method::GET, pic.clone(), StatusCode::OK),
        (
            Method::GET,
            format!("{p}rc/{}.wasm", "0".repeat(64)),
            StatusCode::NOT_FOUND,
        ),
        (Method::GET, format!("{p}frame.html"), StatusCode::OK),
        (Method::GET, format!("{p}frame.js"), StatusCode::OK),
        (Method::GET, format!("{p}frame.htm"), StatusCode::NOT_FOUND),
        (
            Method::POST,
            format!("{p}frame.html"),
            StatusCode::METHOD_NOT_ALLOWED,
        ),
        (Method::GET, format!("{p}media/nope"), StatusCode::NOT_FOUND),
        (Method::GET, stranger, StatusCode::NOT_FOUND),
        (Method::GET, "/p/x".to_owned(), StatusCode::NOT_FOUND),
        (Method::POST, rc.clone(), StatusCode::METHOD_NOT_ALLOWED),
        (Method::PUT, pic.clone(), StatusCode::METHOD_NOT_ALLOWED),
        (Method::DELETE, pic.clone(), StatusCode::METHOD_NOT_ALLOWED),
    ] {
        let what = format!("{method} {path}");
        let res = svc.send(frame(method, &path)).await;
        assert_eq!(res.status(), status, "{what}");
        let h = res.headers();
        assert_contained(h, &what);
        if status.is_success() {
            assert_eq!(header(h, "cache-control"), IMMUTABLE, "{what}");
        } else {
            assert_eq!(header(h, "cache-control"), "no-store", "{what}");
        }
    }
}

/// 01 §6.2: render-core's wasm, with its exact type, is served under the
/// hash of the embedded bytes and no other.
#[tokio::test]
async fn m4_render_core_only_under_its_own_hash() {
    let svc = Svc::new().await;
    let s = svc.session().await;
    let p = prefix(&svc, &s);
    let sha = sha256_hex(&svc.state.render_core);
    let res = svc
        .send(frame(Method::GET, &format!("{p}rc/{sha}.wasm")))
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(header(res.headers(), "content-type"), "application/wasm");
    assert_eq!(body(res).await, &*svc.state.render_core);
    for file in [
        format!("{}.wasm", "0".repeat(64)),
        format!("{}.wasm", sha.to_uppercase()),
        sha.clone(),
        format!("{sha}.js"),
        format!("{sha}.wasm.map"),
        format!("{}.wasm", &sha[..63]),
    ] {
        let res = svc.send(frame(Method::GET, &format!("{p}rc/{file}"))).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND, "{file}");
    }
}

/// 04 M4, T3.2; 01 §7.4: the frame's bootstrap carries the frame CSP
/// (sandboxed, scripts from the prefix only, framed only by the editor)
/// and loads only its own script; both end with the session.
#[tokio::test]
async fn m4_frame_bootstrap_is_sandboxed_with_its_own_csp() {
    let svc = Svc::new().await;
    let s = svc.session().await;
    let p = prefix(&svc, &s);
    let res = svc
        .send(frame(Method::GET, &format!("{p}frame.html")))
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let h = res.headers();
    assert_contained(h, "frame.html");
    let cap = p.trim_start_matches("/p/").trim_end_matches('/');
    assert_eq!(
        header(h, "content-security-policy"),
        api::routes::cap::frame_csp(common::ORIGIN, cap)
    );
    assert_eq!(header(h, "content-type"), "text/html; charset=utf-8");
    let html = String::from_utf8(body(res).await).unwrap();
    assert_eq!(html.matches("<script").count(), 1);
    assert!(html.contains("<script src=\"frame.js\" defer></script>"));

    // A query string is ignored: the e2e test that navigates the frame
    // relies on `frame.html?navigated` being the same page (04 M4).
    let q = svc
        .send(frame(Method::GET, &format!("{p}frame.html?navigated")))
        .await;
    assert_eq!(q.status(), StatusCode::OK);
    assert_eq!(
        header(q.headers(), "content-security-policy"),
        api::routes::cap::frame_csp(common::ORIGIN, cap)
    );
    assert_eq!(String::from_utf8(body(q).await).unwrap(), html);

    let js = svc.send(frame(Method::GET, &format!("{p}frame.js"))).await;
    assert_eq!(js.status(), StatusCode::OK);
    assert_eq!(
        header(js.headers(), "content-type"),
        "text/javascript; charset=utf-8"
    );
    assert_eq!(body(js).await, common::FRAME_JS.as_bytes());

    svc.state.sessions.end_all();
    for file in ["frame.html", "frame.js"] {
        let res = svc.send(frame(Method::GET, &format!("{p}{file}"))).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND, "{file}");
    }
}

/// 04 M4: an unknown capability and a missing resource look the same, so a
/// response confirms nothing.
#[tokio::test]
async fn m4_unknown_capability_is_an_ordinary_404() {
    let svc = site().await;
    let s = svc.session().await;
    let p = prefix(&svc, &s);
    let sha = sha256_hex(&svc.state.render_core);
    let missing = svc
        .send(frame(
            Method::GET,
            &format!("{p}rc/{}.wasm", "0".repeat(64)),
        ))
        .await;
    let stranger = svc
        .send(frame(
            Method::GET,
            &format!("/p/{}/rc/{sha}.wasm", "0".repeat(64)),
        ))
        .await;
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);
    assert_eq!(stranger.status(), StatusCode::NOT_FOUND);
    assert_eq!(body(missing).await, body(stranger).await);
    for bad_cap in ["short", &"G".repeat(64), &"A".repeat(64)] {
        let res = svc
            .send(frame(Method::GET, &format!("/p/{bad_cap}/rc/{sha}.wasm")))
            .await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND, "{bad_cap}");
    }
}

/// 04 M4, T3.2: a capability ends with its session (logout).
#[tokio::test]
async fn m4_ended_capability_is_404() {
    let svc = site().await;
    let s = svc.session().await;
    let p = prefix(&svc, &s);
    let rc = format!("{p}rc/{}.wasm", sha256_hex(&svc.state.render_core));
    let pic = format!("{p}media/{}", sha256_hex(&png()));
    for url in [&rc, &pic] {
        assert_eq!(
            svc.send(frame(Method::GET, url)).await.status(),
            StatusCode::OK
        );
    }
    let res = svc
        .send(s.json(Method::POST, "/api/v1/auth/logout", &json!({})))
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    for url in [&rc, &pic] {
        let res = svc.send(frame(Method::GET, url)).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND, "{url}");
        assert_contained(res.headers(), url);
    }
}

/// 04 M4, D6: media by hash with their allowlisted type; never an entry
/// (`.md`), a system file under `_source/_site/`, or a file off the media
/// allowlist.
#[tokio::test]
async fn m4_media_by_hash_never_sources() {
    let svc = site().await;
    let s = svc.session().await;
    let p = prefix(&svc, &s);
    let png = png();
    let res = svc
        .send(frame(
            Method::GET,
            &format!("{p}media/{}", sha256_hex(&png)),
        ))
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(header(res.headers(), "content-type"), "image/png");
    assert_eq!(body(res).await, png);

    let logo = &png[..png.len() - 1];
    for (what, bytes) in [
        ("an entry", ENTRY_A),
        ("a draft", DRAFT_B),
        ("_source/_site/logo.png", logo),
        (
            "_source/_site/config.toml",
            b"title = \"Example\"\n".as_slice(),
        ),
        ("_source/data.json", b"{\"secret\": 1}".as_slice()),
    ] {
        let res = svc
            .send(frame(
                Method::GET,
                &format!("{p}media/{}", sha256_hex(bytes)),
            ))
            .await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND, "{what}");
        assert_contained(res.headers(), what);
    }
    // Upper-case hex is not the store's ETag.
    let upper = sha256_hex(&png).to_uppercase();
    let res = svc
        .send(frame(Method::GET, &format!("{p}media/{upper}")))
        .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
}

/// D6: a changed file is found under its new hash, and its old hash is
/// gone; a new file is found without a restart, once the change feed
/// moves (the watcher's refresh), not on every miss.
#[tokio::test]
async fn d6_media_index_follows_the_workspace() {
    let svc = site().await;
    let s = svc.session().await;
    let p = prefix(&svc, &s);
    let old = png();
    let get = |hash: String| frame(Method::GET, &format!("{p}media/{hash}"));
    assert_eq!(
        svc.send(get(sha256_hex(&old))).await.status(),
        StatusCode::OK
    );

    let mut new = old.clone();
    new.extend_from_slice(b"trailing");
    std::fs::write(svc.data().join("workspace").join(PNG_PATH), &new).unwrap();
    std::fs::write(svc.data().join("workspace/_source/b.svg"), b"<svg/>").unwrap();
    // Until the feed moves, a miss doesn't rescan (RESCAN_FLOOR).
    assert_eq!(
        svc.send(get(sha256_hex(b"<svg/>"))).await.status(),
        StatusCode::NOT_FOUND
    );
    // What the watcher does on these edits: the feed moves.
    svc.state
        .workspace
        .refresh(&[PNG_PATH.to_owned(), "_source/b.svg".to_owned()], None)
        .await
        .unwrap();
    assert_eq!(
        svc.send(get(sha256_hex(&old))).await.status(),
        StatusCode::NOT_FOUND
    );
    let res = svc.send(get(sha256_hex(&new))).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(body(res).await, new);
    let res = svc.send(get(sha256_hex(b"<svg/>"))).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(header(res.headers(), "content-type"), "image/svg+xml");
    assert_contained(res.headers(), "svg");
}

/// 04 M8, M4: a link in the workspace is never followed, to a file
/// outside it or to one the index already knew.
#[cfg(unix)]
#[tokio::test]
async fn m8_linked_media_is_never_served() {
    let svc = site().await;
    let s = svc.session().await;
    let p = prefix(&svc, &s);
    let get = |hash: String| frame(Method::GET, &format!("{p}media/{hash}"));
    let png = png();
    assert_eq!(
        svc.send(get(sha256_hex(&png))).await.status(),
        StatusCode::OK
    );

    let outside = svc.dir.path().join("outside.png");
    let secret = b"\x89PNG outside the workspace".to_vec();
    std::fs::write(&outside, &secret).unwrap();
    let img = svc.data().join("workspace/_source/img");
    std::os::unix::fs::symlink(&outside, img.join("link.png")).unwrap();
    let copy = svc.dir.path().join("copy.png");
    std::fs::write(&copy, &png).unwrap();
    std::fs::remove_file(img.join("pic.png")).unwrap();
    std::os::unix::fs::symlink(&copy, img.join("pic.png")).unwrap();

    for hash in [sha256_hex(&secret), sha256_hex(&png)] {
        let res = svc.send(get(hash)).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
        assert_contained(res.headers(), "link");
    }
    // And after the watcher's refresh, which rescans.
    let paths = ["_source/img/link.png".to_owned(), PNG_PATH.to_owned()];
    svc.state.workspace.refresh(&paths, None).await.unwrap();
    for hash in [sha256_hex(&secret), sha256_hex(&png)] {
        assert_eq!(svc.send(get(hash)).await.status(), StatusCode::NOT_FOUND);
    }
}

/// 01 §6.4: `/p/` needs no cookie and takes cross-site requests (the
/// opaque-origin frame), while the API refuses both.
#[tokio::test]
async fn m4_p_works_cross_site_without_a_cookie() {
    let svc = site().await;
    let s = svc.session().await;
    let url = format!(
        "{}rc/{}.wasm",
        prefix(&svc, &s),
        sha256_hex(&svc.state.render_core)
    );
    assert_eq!(
        svc.send(frame(Method::GET, &url)).await.status(),
        StatusCode::OK
    );
    let api = svc.send(frame(Method::GET, "/api/v1/status")).await;
    assert_eq!(api.status(), StatusCode::FORBIDDEN);
    let no_session = svc
        .send(
            req(Method::GET, "/api/v1/status")
                .header("sec-fetch-site", "same-origin")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(no_session.status(), StatusCode::UNAUTHORIZED);
}

// Preview delivery (01 §6.2, §7.1; plan decision I).

async fn bundle(svc: &Svc, s: &Session) -> Value {
    let res = svc.send(s.get("/api/v1/preview/bundle")).await;
    assert_eq!(res.status(), StatusCode::OK);
    json(res).await
}

async fn current_rev(svc: &Svc, s: &Session) -> String {
    let j = json(svc.send(s.get("/api/v1/changes")).await).await;
    j["rev"].as_str().unwrap().to_owned()
}

/// Plan decision I, D6, D9: the snapshot is gzip JSON `{rev, snapshot}`
/// in the Editor profile, drafts included, its rev the feed's, and media
/// only as metadata.
#[tokio::test]
async fn i_snapshot_is_gzip_editor_profile_without_media_bytes() {
    let svc = site().await;
    let s = svc.session().await;
    let res = svc.send(s.get("/api/v1/preview/snapshot")).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(header(res.headers(), "content-encoding"), "gzip");
    assert_eq!(header(res.headers(), "content-type"), "application/json");
    let gz = body(res).await;
    let mut text = String::new();
    flate2::read::GzDecoder::new(gz.as_slice())
        .read_to_string(&mut text)
        .unwrap();
    let v: Value = serde_json::from_str(&text).unwrap();

    assert_eq!(v["rev"], current_rev(&svc, &s).await);
    let snap = &v["snapshot"];
    assert_eq!(snap["profile"], "editor");
    let entries = snap["entries"].as_array().unwrap();
    let draft = entries
        .iter()
        .find(|e| e["path"] == "_source/b.md")
        .expect("the draft is in the Editor snapshot");
    assert!(draft["source"].as_str().unwrap().contains("draft = true"));
    assert!(entries.iter().any(|e| e["path"] == "_source/a.md"));

    let pic = snap["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["path"] == PNG_PATH)
        .expect("the PNG's metadata");
    assert_eq!(pic["mime"], "image/png");
    assert_eq!(pic["bytes"], png().len());
    assert_eq!(
        (pic["width"].clone(), pic["height"].clone()),
        (json!(2), json!(3))
    );
    // The bytes' sha256 names the medium in the preview's capability URL
    // (DEC-14 D6; phase 15).
    assert_eq!(pic["sha256"], sha256_hex(&png()));
    for k in pic.as_object().unwrap().keys() {
        assert!(
            ["path", "bytes", "mime", "width", "height", "sha256"].contains(&k.as_str()),
            "unexpected {k}"
        );
    }
    assert!(
        !text.contains(CANARY),
        "media bytes leaked into the snapshot"
    );
}

/// 01 §6.2, §7.1: the bundle names the session's own capability prefix,
/// the rev, and a render-core URL that serves the embedded bytes. Without
/// a site lock there are no modules; the page runtime and KaTeX are phase
/// 18's.
#[tokio::test]
async fn i_bundle_names_the_session_cap_and_a_working_wasm_url() {
    let svc = site().await;
    let s = svc.session().await;
    let b = bundle(&svc, &s).await;
    let p = prefix(&svc, &s);
    assert_eq!(b["prefix"], p);
    assert_eq!(b["rev"], current_rev(&svc, &s).await);
    assert!(
        b["render-core"]["glue"]["js"]
            .as_str()
            .unwrap()
            .starts_with(&format!("{p}g/"))
    );
    assert_eq!(b["modules"], json!([]));
    assert_eq!(b["runtime"], json!([]));
    assert_eq!(b["katex"], Value::Null);
    let sha = sha256_hex(&svc.state.render_core);
    let url = b["render-core"]["wasm"].as_str().unwrap();
    assert_eq!(url, format!("{p}rc/{sha}.wasm"));

    let res = svc.send(frame(Method::GET, url)).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(header(res.headers(), "content-type"), "application/wasm");
    assert_eq!(header(res.headers(), "cache-control"), IMMUTABLE);
    assert_contained(res.headers(), url);
    assert_eq!(body(res).await, &*svc.state.render_core);

    let other = svc.session().await;
    let theirs = bundle(&svc, &other).await;
    assert_eq!(theirs["prefix"], prefix(&svc, &other));
    assert_ne!(theirs["prefix"], b["prefix"]);
}

// Preview code (phase 15 decision D; 01 §1.3, §3.5, §6.2; 04 M4, M11).

/// The test modules the site locks: a root, its child (no libraries) and
/// a module with a library and an asset.
const LOCKED: [&str; 3] = ["t.echo", "t.child", "t.page"];

/// Installs a package through the API, as the editor does.
async fn install(svc: &Svc, s: &Session, id: &str) {
    let res = svc
        .send(
            s.api(Method::POST, "/api/v1/modules/install")
                .header("content-type", "application/octet-stream")
                .body(Body::from(test_package(id)))
                .unwrap(),
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK, "{id}");
}

/// A site that locks [`LOCKED`], installed through the API, and a session.
async fn locked_site() -> (Svc, Session) {
    let svc = site().await;
    let s = svc.session().await;
    let mut lock = "version = 1\n".to_owned();
    for id in LOCKED {
        install(&svc, &s, id).await;
        let sha256 = sha256_hex(&test_package(id));
        lock.push_str(&format!(
            "\n[[module]]\nid = \"{id}\"\nversion = \"0.1.0\"\n\
             sha256 = \"{sha256}\"\nsource = \"package\"\n"
        ));
    }
    let path = svc.data().join("workspace/_source/_site/modules.lock");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, lock).unwrap();
    // What the watcher does on a lock change.
    svc.state.workspace.reload().await;
    assert!(svc.state.workspace.view().await.load_errors.is_empty());
    (svc, s)
}

/// Every URL in a bundle, with the type it must be served with.
fn bundle_urls(b: &Value) -> Vec<(String, &'static str)> {
    let mut out = vec![(
        b["render-core"]["wasm"].as_str().unwrap().to_owned(),
        "application/wasm",
    )];
    let mut glue = |g: &Value| {
        out.push((
            g["js"].as_str().unwrap().to_owned(),
            "text/javascript; charset=utf-8",
        ));
        for url in g["core"].as_object().unwrap().values() {
            out.push((url.as_str().unwrap().to_owned(), "application/wasm"));
        }
    };
    glue(&b["render-core"]["glue"]);
    for m in b["modules"].as_array().unwrap() {
        if !m["glue"].is_null() {
            glue(&m["glue"]);
        }
    }
    for m in b["modules"].as_array().unwrap() {
        for lib in m["libraries"].as_array().unwrap() {
            let url = lib["url"].as_str().unwrap().to_owned();
            let mime = if url.ends_with(".css") {
                "text/css; charset=utf-8"
            } else {
                "text/javascript; charset=utf-8"
            };
            out.push((url, mime));
        }
    }
    out
}

/// 01 §6.2, §7.1, phase 15 decision D: the bundle lists render-core's
/// glue and every locked module with its package hash, parent, imports,
/// effective deadline, glue and libraries; editors, the runtime and KaTeX
/// stay empty until phases 17 and 18.
#[tokio::test]
async fn d_bundle_lists_glue_and_the_locked_modules() {
    let (svc, s) = locked_site().await;
    let b = bundle(&svc, &s).await;
    let p = prefix(&svc, &s);
    assert_eq!(b["rev"], current_rev(&svc, &s).await);

    let rc = module_host::transpile::transpile(&svc.state.render_core).unwrap();
    let rc_sha = sha256_hex(&svc.state.render_core);
    assert_eq!(
        b["render-core"]["glue"],
        json!({
            "js": format!("{p}g/{rc_sha}/component.js"),
            "core": { "component.core.wasm": format!("{p}g/{rc_sha}/component.core.wasm") },
        })
    );
    assert_eq!(rc.core.len(), 1);

    let modules = b["modules"].as_array().unwrap();
    let ids: Vec<&str> = modules.iter().map(|m| m["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["t.child", "t.echo", "t.page"], "in id order");
    for m in modules {
        let id = m["id"].as_str().unwrap();
        assert_eq!(m["version"], "0.1.0");
        assert_eq!(m["sha256"], sha256_hex(&test_package(id)), "{id}");
        assert_eq!(m["deadline-ms"], 2000, "{id}: the default (01 §4.3)");
        assert_eq!(m["editor"], Value::Null, "{id}: phase 17");
        // The glue of the module's own renderer, under its component hash.
        let wasm = test_module_file(id, "renderer.wasm");
        let glue = module_host::transpile::transpile(&wasm).unwrap();
        let g = format!("{p}g/{}/", sha256_hex(&wasm));
        assert_eq!(m["glue"]["js"], format!("{g}component.js"), "{id}");
        let core: Vec<&String> = m["glue"]["core"].as_object().unwrap().keys().collect();
        let names: Vec<&String> = glue.core.keys().collect();
        assert_eq!(core, names, "{id}");
        for (name, url) in m["glue"]["core"].as_object().unwrap() {
            assert_eq!(url, &format!("{g}{name}"), "{id}");
        }
    }
    let by_id = |id: &str| modules.iter().find(|m| m["id"] == id).unwrap();
    assert_eq!(
        by_id("t.child")["parent"],
        json!({ "id": "t.echo", "version": "0.1.0" })
    );
    assert_eq!(by_id("t.echo")["parent"], Value::Null);
    assert_eq!(by_id("t.child")["imports"], json!(["site:module/parent"]));
    assert_eq!(
        by_id("t.echo")["imports"],
        json!(["site:module/site", "site:module/diagnostics"])
    );
    assert_eq!(by_id("t.child")["libraries"], json!([]));
    let page = sha256_hex(&test_package("t.page"));
    assert_eq!(
        by_id("t.page")["libraries"],
        json!([
            { "key": "lib:t.page/lib/badge.css", "url": format!("{p}m/{page}/lib/badge.css") },
            { "key": "lib:t.page/lib/badge.js", "url": format!("{p}m/{page}/lib/badge.js") },
        ])
    );
    assert_eq!(b["runtime"], json!([]));
    assert_eq!(b["katex"], Value::Null);
}

/// 04 M4, 01 §6.2: every URL in the bundle resolves under the session's own
/// capability, with its exact type, immutable and contained; glue and core
/// wasm are the library function's bytes (decision D), and library files
/// the package's.
#[tokio::test]
async fn m4_bundle_urls_resolve_with_their_types() {
    let (svc, s) = locked_site().await;
    let b = bundle(&svc, &s).await;
    let urls = bundle_urls(&b);
    assert!(urls.len() >= 1 + 2 + 3 * 2 + 2, "{urls:?}");
    for (url, mime) in &urls {
        let res = svc.send(frame(Method::GET, url)).await;
        assert_eq!(res.status(), StatusCode::OK, "{url}");
        let h = res.headers();
        assert_eq!(header(h, "content-type"), *mime, "{url}");
        assert_eq!(header(h, "cache-control"), IMMUTABLE, "{url}");
        assert_contained(h, url);
        let bytes = body(res).await;
        if mime.starts_with("application/wasm") {
            assert!(bytes.starts_with(b"\0asm"), "{url}");
        }
    }

    let rc = module_host::transpile::transpile(&svc.state.render_core).unwrap();
    let js = b["render-core"]["glue"]["js"].as_str().unwrap();
    assert_eq!(
        body(svc.send(frame(Method::GET, js)).await).await,
        &rc.js.bytes[..]
    );
    let core = b["render-core"]["glue"]["core"]["component.core.wasm"]
        .as_str()
        .unwrap();
    assert_eq!(
        body(svc.send(frame(Method::GET, core)).await).await,
        &rc.core["component.core.wasm"].bytes[..]
    );
    let page = sha256_hex(&test_package("t.page"));
    let p = prefix(&svc, &s);
    for (path, mime) in [
        ("lib/badge.js", "text/javascript; charset=utf-8"),
        ("lib/badge.css", "text/css; charset=utf-8"),
        // A media asset the bundle doesn't list (module: lookups).
        ("assets/icon.svg", "image/svg+xml"),
    ] {
        let res = svc
            .send(frame(Method::GET, &format!("{p}m/{page}/{path}")))
            .await;
        assert_eq!(res.status(), StatusCode::OK, "{path}");
        assert_eq!(header(res.headers(), "content-type"), mime, "{path}");
        assert_contained(res.headers(), path);
        assert_eq!(body(res).await, test_module_file("t.page", path), "{path}");
    }

    // Another live session reaches the same code with its own capability.
    let other = svc.session().await;
    let q = prefix(&svc, &other);
    let theirs = bundle(&svc, &other).await;
    for (url, _) in bundle_urls(&theirs) {
        assert!(url.starts_with(&q), "{url}");
        assert_eq!(
            svc.send(frame(Method::GET, &url)).await.status(),
            StatusCode::OK,
            "{url}"
        );
    }
}

/// 04 M4, decision D: another or an ended capability, an unknown hash, a
/// file the transpiler didn't produce, and a package file outside the
/// servable set are all the same 404, contained; glue exists only once a
/// bundle has made it.
#[tokio::test]
async fn m4_code_routes_refuse_with_one_404() {
    let (svc, s) = locked_site().await;
    let p = prefix(&svc, &s);
    let rc = sha256_hex(&svc.state.render_core);
    let page = sha256_hex(&test_package("t.page"));
    let echo = sha256_hex(&test_package("t.echo"));
    let echo_renderer = sha256_hex(&test_module_file("t.echo", "renderer.wasm"));

    // Before any bundle, no glue is cached: nothing to serve.
    let before = svc
        .send(frame(Method::GET, &format!("{p}g/{rc}/component.js")))
        .await;
    assert_eq!(before.status(), StatusCode::NOT_FOUND);
    let reference = body(before).await;
    let before = svc
        .send(frame(Method::GET, &format!("{p}m/{page}/lib/badge.js")))
        .await;
    assert_eq!(before.status(), StatusCode::NOT_FOUND);

    let b = bundle(&svc, &s).await;
    let stranger = format!("/p/{}/", "a".repeat(64));
    let misses = vec![
        // Another capability, for URLs that resolve under the session's.
        format!("{stranger}g/{rc}/component.js"),
        format!("{stranger}m/{page}/lib/badge.js"),
        // Unknown hashes, and hashes in the wrong form.
        format!("{p}g/{}/component.js", "0".repeat(64)),
        format!("{p}g/{}/component.js", rc.to_uppercase()),
        format!("{p}g/{}/component.js", &rc[..63]),
        format!("{p}m/{}/lib/badge.js", "0".repeat(64)),
        // A package hash under g/, a component hash under m/.
        format!("{p}g/{page}/component.js"),
        format!("{p}m/{echo_renderer}/renderer.wasm"),
        // Files the transpiler didn't produce.
        format!("{p}g/{rc}/component.d.ts"),
        format!("{p}g/{rc}/component.core2.wasm"),
        format!("{p}g/{rc}/component.js.map"),
        format!("{p}g/{rc}/render-core.wasm"),
        format!("{p}g/{rc}/"),
        format!("{p}g/{rc}/sub/component.js"),
        // Package files outside the servable set.
        format!("{p}m/{page}/module.toml"),
        format!("{p}m/{page}/renderer.wasm"),
        format!("{p}m/{page}/schema.json"),
        format!("{p}m/{page}/lib/nope.js"),
        format!("{p}m/{page}/assets/../module.toml"),
        format!("{p}m/{page}/assets/%2e%2e/module.toml"),
        format!("{p}m/{echo}/renderer.wasm"),
        format!("{p}m/{echo}/module.toml"),
        format!("{p}m/{page}/"),
    ];
    let check = |misses: Vec<String>| {
        let svc = &svc;
        let reference = &reference;
        async move {
            for url in &misses {
                let res = svc.send(frame(Method::GET, url)).await;
                assert_eq!(res.status(), StatusCode::NOT_FOUND, "{url}");
                assert_contained(res.headers(), url);
                assert_eq!(header(res.headers(), "cache-control"), "no-store", "{url}");
                assert_eq!(&body(res).await, reference, "{url}: the same 404");
            }
        }
    };
    check(misses).await;
    // The session's own URLs resolve, until its capability ends (logout
    // ends every session).
    let own: Vec<String> = bundle_urls(&b).into_iter().map(|(u, _)| u).collect();
    for url in &own {
        assert_eq!(
            svc.send(frame(Method::GET, url)).await.status(),
            StatusCode::OK,
            "{url}"
        );
    }
    let res = svc
        .send(s.json(Method::POST, "/api/v1/auth/logout", &json!({})))
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    check(own).await;
}

/// 04 M4: the new routes are GET only and contained on every answer.
#[tokio::test]
async fn m4_code_routes_are_get_only() {
    let (svc, s) = locked_site().await;
    let b = bundle(&svc, &s).await;
    for (url, _) in bundle_urls(&b) {
        for method in [Method::POST, Method::PUT, Method::DELETE] {
            let res = svc.send(frame(method.clone(), &url)).await;
            assert_eq!(
                res.status(),
                StatusCode::METHOD_NOT_ALLOWED,
                "{method} {url}"
            );
            assert_contained(res.headers(), &url);
        }
        let res = svc.send(frame(Method::HEAD, &url)).await;
        assert_eq!(res.status(), StatusCode::OK, "HEAD {url}");
        assert_contained(res.headers(), &url);
    }
}

/// 04 M1, M3: the bundle needs both credentials like every `/api` route.
#[tokio::test]
async fn m1_bundle_needs_both_credentials() {
    let svc = site().await;
    let s = svc.session().await;
    let path = "/api/v1/preview/bundle";
    let cookie_only = req(Method::GET, path)
        .header("cookie", &s.cookie)
        .header("sec-fetch-site", "same-origin")
        .body(Body::empty())
        .unwrap();
    let token_only = req(Method::GET, path)
        .header("x-camilla-token", &s.token)
        .header("sec-fetch-site", "same-origin")
        .body(Body::empty())
        .unwrap();
    for (what, r) in [("cookie only", cookie_only), ("token only", token_only)] {
        assert_eq!(
            svc.send(r).await.status(),
            StatusCode::UNAUTHORIZED,
            "{what}"
        );
    }
    assert_eq!(
        svc.send(frame(Method::GET, path)).await.status(),
        StatusCode::FORBIDDEN,
        "the frame"
    );
    assert_eq!(svc.send(s.get(path)).await.status(), StatusCode::OK);
}

/// 04 M11, decision D: the glue comes from the package bytes the load
/// hash-checked; a package changed on disk after the load is not read
/// again, and the next load refuses it (E-MODULE-HASH).
#[tokio::test]
async fn m11_glue_comes_from_the_checked_load_not_disk() {
    let (svc, s) = locked_site().await;
    let stored = svc.data().join("modules/t.echo/0.1.0/package.sitemod");
    let mut tampered = std::fs::read(&stored).unwrap();
    let n = tampered.len();
    tampered[n / 2] ^= 0xff;
    std::fs::write(&stored, &tampered).unwrap();
    let b = bundle(&svc, &s).await;
    let echo = b["modules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == "t.echo")
        .unwrap()
        .clone();
    assert_eq!(echo["sha256"], sha256_hex(&test_package("t.echo")));
    let js = echo["glue"]["js"].as_str().unwrap();
    let wasm = test_module_file("t.echo", "renderer.wasm");
    let glue = module_host::transpile::transpile(&wasm).unwrap();
    assert_eq!(
        body(svc.send(frame(Method::GET, js)).await).await,
        &glue.js.bytes[..]
    );
    // The next load re-hashes and refuses the changed package.
    svc.state.workspace.reload().await;
    let view = svc.state.workspace.view().await;
    assert!(!view.load_errors.is_empty());
    assert!(view.modules.is_empty());
}

/// 04 M11 (security review finding 7): the glue cache is keyed by the
/// sha256 of the bytes transpiled. Bytes that don't match their key give
/// no glue, and nothing is served under the wrong key.
#[tokio::test]
async fn m11_glue_key_must_be_the_hash_of_the_bytes() {
    use std::sync::Arc;

    use api::code::PreviewCode;
    use module_host::transpile::TranspileError;

    let code = PreviewCode::default();
    let rc: Arc<[u8]> = common::render_core().into();
    let wrong = "0".repeat(64);
    let got = code.glue(&wrong, Arc::clone(&rc)).await.unwrap();
    assert!(matches!(got, Err(TranspileError::Output(_))), "{got:?}");
    assert!(code.glue_file(&wrong, "component.js").is_none());
    assert!(code.glue_file(&wrong, "component.core.wasm").is_none());
    // The right key still works.
    let right = sha256_hex(&rc);
    assert!(code.glue(&right, Arc::clone(&rc)).await.unwrap().is_ok());
    assert!(code.glue_file(&right, "component.js").is_some());

    // A mismatch isn't cached (security re-review nit): wrong bytes under
    // a key, here bytes jco would refuse, leave it for the right bytes.
    let fresh = PreviewCode::default();
    let other: Arc<[u8]> = b"not a component".to_vec().into();
    let got = fresh.glue(&right, other).await.unwrap();
    assert!(matches!(got, Err(TranspileError::Output(_))), "{got:?}");
    assert!(fresh.glue_file(&right, "component.js").is_none());
    assert!(fresh.glue(&right, rc).await.unwrap().is_ok());
    assert!(fresh.glue_file(&right, "component.js").is_some());
}
