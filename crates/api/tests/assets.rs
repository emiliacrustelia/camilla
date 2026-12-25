//! Media uploads and "strip location and camera data" through the router
//! (phase 14 task 8; R6, R7, D10, DEC-15, DEC-19; 04 M6, M8, M9, M12(b);
//! plan decision E; L5).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::time::Duration;

use api::changes::Page;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use common::{Session, Svc, json};
use serde_json::{Value, json};

/// A photo with GPS, owner and camera EXIF (the build fixtures').
const PHOTO: &[u8] = include_bytes!("../../../tests/sites/basic/_source/blog/photo.jpg");
const ENTRY: &str =
    "+++\nid = \"a1\"\nmodule = \"t.page@1\"\n+++\n::: title\nA\n:::\n::: body\nText.\n:::\n";
const TOP: &str =
    "+++\nid = \"top\"\nmodule = \"t.page@1\"\n+++\n::: title\nT\n:::\n::: body\nText.\n:::\n";

async fn svc(extra: &[(&str, &[u8])]) -> Svc {
    let mut files: Vec<(&str, &[u8])> = vec![
        ("_source/blog/a.md", ENTRY.as_bytes()),
        ("_source/top.md", TOP.as_bytes()),
    ];
    files.extend_from_slice(extra);
    Svc::with_files(&files).await
}

/// `POST /entries/{id}/assets?…` with raw bytes (plan E).
fn upload(s: &Session, id: &str, query: &str, bytes: Vec<u8>) -> Request<Body> {
    s.api(
        Method::POST,
        &format!("/api/v1/entries/{id}/assets?{query}"),
    )
    .header("content-type", "application/octet-stream")
    .body(Body::from(bytes))
    .unwrap()
}

fn on_disk(svc: &Svc, path: &str) -> Option<Vec<u8>> {
    std::fs::read(svc.data().join("workspace").join(path)).ok()
}

/// The `origin` of every `snapshot.delta` since `rev` (01 §7.2).
async fn origins(svc: &Svc, rev: &str) -> Vec<Value> {
    match svc.state.changes.wait(Some(rev), Duration::ZERO).await {
        Page::Events { events, .. } => events
            .iter()
            .filter(|e| e["type"] == "snapshot.delta")
            .map(|e| e["origin"].clone())
            .collect(),
        Page::Reset { .. } => panic!("unexpected reset"),
    }
}

fn kinds(findings: &Value) -> Vec<&str> {
    findings
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["kind"].as_str().unwrap())
        .collect()
}

/// DEC-35, R6: a file added to a draft without a path lands in the draft's
/// own folder, and the draft's preview can load it (01 §6.2).
#[tokio::test]
async fn dec35_upload_lands_beside_the_draft() {
    let svc = svc(&[]).await;
    let s = svc.session().await;
    let res = svc
        .send(s.json(
            Method::POST,
            "/api/v1/entries",
            &serde_json::json!({ "module": "t.page@1" }),
        ))
        .await;
    let draft = json(res).await;
    let id = draft["id"].as_str().unwrap();
    let png = b"\x89PNG\r\n\x1a\nfake".to_vec();
    let res = svc.send(upload(&s, id, "name=fig.png", png.clone())).await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let b = json(res).await;
    let path = format!("_source/_drafts/{id}/fig.png");
    assert_eq!(b["path"], path);
    assert_eq!(on_disk(&svc, &path), Some(png.clone()));
    let twin = svc.send(upload(&s, id, "name=Fig.png", png.clone())).await;
    assert_eq!(twin.status(), StatusCode::CONFLICT, "04 M8");
    // Another draft's file with the name is no clash.
    let res = svc.send(upload(&s, "top", "name=fig.png", png)).await;
    assert_eq!(res.status(), StatusCode::CREATED);

    let bundle = json(svc.send(s.get("/api/v1/preview/bundle")).await).await;
    let url = format!(
        "{}media/{}",
        bundle["prefix"].as_str().unwrap(),
        b["etag"].as_str().unwrap()
    );
    let res = svc
        .send(
            common::req(Method::GET, &url)
                .header("sec-fetch-site", "cross-site")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK, "{url}");
    assert_eq!(res.headers()["content-type"], "image/png");
}

/// 04 M6, T8.3: an SVG is stored as the `svg` profile writes it, with no
/// script, event handler or `javascript:` link; one it can't read is 400
/// with `E-SVG`.
#[tokio::test]
async fn m6_hostile_svg_comes_back_sanitized() {
    let svc = svc(&[]).await;
    let s = svc.session().await;
    let hostile = br#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="10" height="5" onload="alert(1)"><script>alert(2)</script><a href="javascript:alert(3)"><rect width="1" height="1" onclick="alert(4)"/></a><a xlink:href="javascript:alert(5)"><circle r="1"/></a></svg>"#;
    let rev = svc.state.changes.rev();
    let res = svc
        .send(upload(
            &s,
            "a1",
            "name=icon.svg&change=c-up",
            hostile.to_vec(),
        ))
        .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let b = json(res).await;
    assert_eq!(b["path"], "_source/blog/icon.svg");
    assert_eq!(b["metadata"]["mime"], "image/svg+xml");
    let stored = String::from_utf8(on_disk(&svc, "_source/blog/icon.svg").unwrap()).unwrap();
    assert_eq!(b["metadata"]["bytes"], stored.len());
    for bad in ["script", "onload", "onclick", "javascript:", "alert"] {
        assert!(!stored.contains(bad), "{bad} in {stored}");
    }
    assert!(stored.contains("<rect"), "{stored}");
    assert_eq!(origins(&svc, &rev).await, [json!("c-up")]);
    let view = svc.state.workspace.view().await;
    assert!(view.files.contains_key("_source/blog/icon.svg"));
    drop(view);

    let res = svc
        .send(upload(
            &s,
            "a1",
            "name=bad.svg",
            b"<html>not svg</html>".to_vec(),
        ))
        .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    let e = json(res).await;
    assert_eq!(e["error"]["code"], "svg");
    assert_eq!(e["error"]["diagnostics"][0]["code"], "E-SVG");
    assert!(on_disk(&svc, "_source/blog/bad.svg").is_none());
}

/// R7, 02 §2.6, 04 M9: 100 MiB or more is 413, decided from
/// `Content-Length` before the body is read (the body sent here is a few
/// bytes, so the test allocates nothing near the cap).
#[tokio::test]
async fn r7_upload_of_100_mib_is_413_from_content_length() {
    let svc = svc(&[]).await;
    let s = svc.session().await;
    for declared in [100u64 << 20, u64::MAX] {
        let req = s
            .api(Method::POST, "/api/v1/entries/a1/assets?name=big.mp4")
            .header("content-type", "application/octet-stream")
            .header("content-length", declared.to_string())
            .body(Body::from(vec![0u8; 16]))
            .unwrap();
        let res = svc.send(req).await;
        assert_eq!(res.status(), StatusCode::PAYLOAD_TOO_LARGE, "{declared}");
        assert_eq!(json(res).await["error"]["code"], "too-large");
    }
    assert!(on_disk(&svc, "_source/blog/big.mp4").is_none());
}

/// R7, DEC-15: an image over 1 MiB is stored with the large-file warning.
#[tokio::test]
async fn r7_large_image_gets_the_warning() {
    let svc = svc(&[]).await;
    let s = svc.session().await;
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.resize((1 << 20) + 1, 0);
    let res = svc.send(upload(&s, "a1", "name=big.png", png)).await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let b = json(res).await;
    assert_eq!(b["diagnostics"][0]["code"], "W-MEDIA-LARGE");
    assert_eq!(b["diagnostics"][0]["severity"], "warning");
}

/// D10, DEC-19, 04 M12(b): a photo's location, owner and camera metadata
/// come back as findings (author credit as its own kind); nothing is
/// stripped at upload.
#[tokio::test]
async fn d10_photo_with_gps_gives_a_location_finding() {
    let svc = svc(&[]).await;
    let s = svc.session().await;
    let res = svc
        .send(upload(&s, "a1", "name=photo.jpg", PHOTO.to_vec()))
        .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let b = json(res).await;
    let k = kinds(&b["findings"]);
    assert!(k.contains(&"location"), "{k:?}");
    assert!(
        b["findings"][0]["field"].is_string() && b["findings"][0]["container"].is_string(),
        "{b}"
    );
    assert_eq!(b["metadata"]["mime"], "image/jpeg");
    assert!(b["etag"].is_string());
    assert_eq!(
        on_disk(&svc, "_source/blog/photo.jpg").unwrap(),
        PHOTO,
        "kept as uploaded"
    );
    // A PNG without such metadata has none.
    let clean = include_bytes!("../../../tests/sites/basic/_source/blog/fig.png");
    let b = json(
        svc.send(upload(&s, "a1", "name=fig.png", clean.to_vec()))
            .await,
    )
    .await;
    assert_eq!(b["findings"], json!([]));
    assert!(b["metadata"]["width"].is_u64(), "{b}");
}

/// L5, R6: a top-level entry's media folder is `_source/` itself.
#[tokio::test]
async fn l5_top_level_entry_uploads_into_source() {
    let svc = svc(&[]).await;
    let s = svc.session().await;
    let res = svc
        .send(upload(
            &s,
            "top",
            "name=cover.webp",
            b"RIFF\0\0\0\0WEBP".to_vec(),
        ))
        .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    assert_eq!(json(res).await["path"], "_source/cover.webp");
    assert!(on_disk(&svc, "_source/cover.webp").is_some());
}

/// 04 M8, L5: a name is one safe segment of a media type, not
/// `_`-prefixed and not `.md`; anything else is 400 and nothing is
/// written.
#[tokio::test]
async fn m8_bad_names_are_400() {
    let svc = svc(&[]).await;
    let s = svc.session().await;
    for name in [
        "..%2Fx.png",
        "a%2Fb.png",
        "_x.png",
        "draft.md",
        "page.html",
        "script.js",
        "x.svgz",
        "CON.png",
        ".png",
        "",
    ] {
        let res = svc
            .send(upload(&s, "a1", &format!("name={name}"), b"x".to_vec()))
            .await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST, "{name}");
        assert_eq!(json(res).await["error"]["code"], "name", "{name}");
    }
    let res = svc.send(upload(&s, "a1", "", b"x".to_vec())).await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST, "no name");
    let res = svc
        .send(upload(&s, "nope", "name=x.png", b"x".to_vec()))
        .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND, "no such entry");
}

/// 04 M8: a name that equals an existing file's apart from case is 409,
/// and an upload never replaces a file.
#[tokio::test]
async fn m8_case_collision_is_409() {
    let svc = svc(&[("_source/blog/Fig.png", b"\x89PNG\r\n\x1a\nold")]).await;
    let s = svc.session().await;
    for name in ["fig.png", "FIG.PNG", "Fig.png"] {
        let res = svc
            .send(upload(
                &s,
                "a1",
                &format!("name={name}"),
                b"\x89PNG\r\n\x1a\nnew".to_vec(),
            ))
            .await;
        assert_eq!(res.status(), StatusCode::CONFLICT, "{name}");
        let e = json(res).await;
        assert_eq!(e["error"]["code"], "exists");
        assert_eq!(e["error"]["path"], "_source/blog/Fig.png");
    }
    assert_eq!(
        on_disk(&svc, "_source/blog/Fig.png").unwrap(),
        b"\x89PNG\r\n\x1a\nold"
    );
}

/// D10, DEC-19: strip-metadata rewrites the file without location, owner
/// and camera data, keeps author credit unless asked, and the write
/// reaches the feed.
#[tokio::test]
async fn d10_strip_metadata() {
    let svc = svc(&[("_source/blog/photo.jpg", PHOTO)]).await;
    let s = svc.session().await;
    let strip = |body: Value| {
        s.json(
            Method::POST,
            "/api/v1/entries/a1/assets/photo.jpg/strip-metadata",
            &body,
        )
    };
    let rev = svc.state.changes.rev();
    let res = svc.send(strip(json!({ "change": "c-strip" }))).await;
    assert_eq!(res.status(), StatusCode::OK);
    let b = json(res).await;
    assert_eq!(b["path"], "_source/blog/photo.jpg");
    assert!(
        kinds(&b["findings"]).iter().all(|k| *k == "author-credit"),
        "{b}"
    );
    let now = on_disk(&svc, "_source/blog/photo.jpg").unwrap();
    assert_ne!(now, PHOTO);
    assert_eq!(now.len(), PHOTO.len(), "lossless, same length");
    assert_ne!(b["etag"], json!(null));
    // The Editor snapshot lists a medium's path, size, type, dimensions and
    // sha256, never its bytes (D6). A lossless strip keeps the first four
    // but not the hash, so the write reaches the feed (phase 14 decision 2).
    assert_eq!(origins(&svc, &rev).await, ["c-strip"]);

    let res = svc.send(strip(json!({ "author-credit": true }))).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(json(res).await["findings"], json!([]));

    let res = svc
        .send(s.json(
            Method::POST,
            "/api/v1/entries/a1/assets/gone.jpg/strip-metadata",
            &json!({}),
        ))
        .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    let res = svc
        .send(s.json(
            Method::POST,
            "/api/v1/entries/a1/assets/_x.jpg/strip-metadata",
            &json!({}),
        ))
        .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
}

/// Plan E: the upload route takes `application/octet-stream`; strip takes
/// JSON like every other mutation.
#[tokio::test]
async fn e_strip_needs_json() {
    let svc = svc(&[("_source/blog/photo.jpg", PHOTO)]).await;
    let s = svc.session().await;
    let req = s
        .api(
            Method::POST,
            "/api/v1/entries/a1/assets/photo.jpg/strip-metadata",
        )
        .header("content-type", "application/octet-stream")
        .body(Body::from("{}"))
        .unwrap();
    assert_eq!(
        svc.send(req).await.status(),
        StatusCode::UNSUPPORTED_MEDIA_TYPE
    );
}
