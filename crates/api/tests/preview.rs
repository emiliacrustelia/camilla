//! The preview capability route `/p/{cap}/…` and preview delivery,
//! `/preview/bundle` and `/preview/snapshot` (04 M4, M8, T3.1, T3.2; 01
//! §6.2, §6.4, §7.1, §7.4; DEC-14 D6, D9; phase 14 task 10 and plan
//! decision I).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::io::{Read, Write};

use api::routes::cap::IMMUTABLE;
use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode};
use common::{Session, Svc, body, header, json, req};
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
        (Method::GET, format!("{p}frame.html"), StatusCode::NOT_FOUND),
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
/// the rev, and a render-core URL that serves the embedded bytes; the jco
/// glue and the modules are phase 15's.
#[tokio::test]
async fn i_bundle_names_the_session_cap_and_a_working_wasm_url() {
    let svc = site().await;
    let s = svc.session().await;
    let b = bundle(&svc, &s).await;
    let p = prefix(&svc, &s);
    assert_eq!(b["prefix"], p);
    assert_eq!(b["rev"], current_rev(&svc, &s).await);
    assert_eq!(b["render-core"]["glue"], json!([]));
    assert_eq!(b["modules"], json!([]));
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
