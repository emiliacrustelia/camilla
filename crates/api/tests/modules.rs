//! The module registry endpoints: list, install, delete, link (requirement
//! M2; 01 §2.2, §2.5, §6.1; 04 T1.5; phase 14 task 9, plan decisions E and
//! H).
//!
//! Needs the test packages from `cargo xtask test-modules --build-only`
//! (`target/test-modules/packages/<id>/0.1.0/package.sitemod`); a missing
//! one fails with that command (phase 07 decision G: never skip).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::collections::BTreeMap;

use api::routes::modules::INSTALL_BODY_LIMIT;
use axum::body::Body;
use axum::http::{Method, Response, StatusCode};
use common::{Session, Svc, json};
use model::SafePath;
use module_host::cache::sha256_hex;
use module_host::package::{pack, read_package};
use serde_json::{Value, json};

/// A test module's package, or a failure that says how to build it.
fn package(id: &str) -> Vec<u8> {
    let path = common::target()
        .join("test-modules/packages")
        .join(id)
        .join("0.1.0/package.sitemod");
    std::fs::read(&path).unwrap_or_else(|e| {
        panic!(
            "{} is missing ({e}): run `cargo xtask test-modules --build-only` first \
             (phase 07 decision G: these tests never skip)",
            path.display()
        )
    })
}

async fn install(svc: &Svc, s: &Session, bytes: Vec<u8>) -> Response<Body> {
    svc.send(
        s.api(Method::POST, "/api/v1/modules/install")
            .header("content-type", "application/octet-stream")
            .body(Body::from(bytes))
            .unwrap(),
    )
    .await
}

async fn delete(svc: &Svc, s: &Session, id: &str, ver: &str) -> Response<Body> {
    svc.send(s.json(
        Method::DELETE,
        &format!("/api/v1/modules/{id}/{ver}"),
        &json!({}),
    ))
    .await
}

async fn list(svc: &Svc, s: &Session) -> Value {
    let res = svc.send(s.get("/api/v1/modules")).await;
    assert_eq!(res.status(), StatusCode::OK);
    json(res).await["modules"].clone()
}

/// The feed's newest event. A rescan reloads the workspace, which resets
/// the feed (01 §7.2), so it is read from the rev just before the current
/// one (`<epoch>-<n>`, changes.rs).
async fn last_event(svc: &Svc, s: &Session) -> Value {
    let j = json(svc.send(s.get("/api/v1/changes")).await).await;
    let rev = j["rev"].as_str().unwrap();
    let (epoch, n) = rev.rsplit_once('-').unwrap();
    let n: u64 = n.parse().unwrap();
    let path = format!("/api/v1/changes?since={epoch}-{}", n - 1);
    let page = json(svc.send(s.get(&path)).await).await;
    assert_eq!(page["events"].as_array().map(Vec::len), Some(1), "{page}");
    page["events"][0].clone()
}

/// The audit records, oldest first by name (ULIDs).
fn audit(svc: &Svc) -> Vec<Value> {
    let Ok(dir) = std::fs::read_dir(svc.data().join("state/audit")) else {
        return Vec::new();
    };
    let mut files: Vec<_> = dir.map(|e| e.unwrap().path()).collect();
    files.sort();
    files
        .iter()
        .map(|p| serde_json::from_slice(&std::fs::read(p).unwrap()).unwrap())
        .collect()
}

fn stored(svc: &Svc, id: &str) -> std::path::PathBuf {
    svc.data()
        .join("modules")
        .join(id)
        .join("0.1.0/package.sitemod")
}

fn lock_for(id: &str, sha256: &str) -> String {
    format!(
        "version = 1\n\n[[module]]\nid = \"{id}\"\nversion = \"0.1.0\"\nsha256 = \"{sha256}\"\nsource = \"package\"\n"
    )
}

fn write_lock(svc: &Svc, text: &str) {
    let path = svc.data().join("workspace/_source/_site/modules.lock");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// M2, 01 §6.1: the list starts empty; an install stores the unchanged
/// package, is audited (T1.5), rescans (the feed's `module.changed`) and
/// shows in the list. The same bytes again change nothing.
#[tokio::test]
async fn m2_install_lists_audits_and_tells_clients() {
    let svc = Svc::new().await;
    let s = svc.session().await;
    assert_eq!(list(&svc, &s).await, json!([]));
    let bytes = package("t.page");
    let sha = sha256_hex(&bytes);

    let res = install(&svc, &s, bytes.clone()).await;
    assert_eq!(res.status(), StatusCode::OK);
    let j = json(res).await;
    assert_eq!(j["id"], "t.page");
    assert_eq!(j["version"], "0.1.0");
    assert_eq!(j["sha256"], sha);
    assert_eq!(j["outcome"], "installed");
    assert!(j["warnings"].is_array());

    assert_eq!(std::fs::read(stored(&svc, "t.page")).unwrap(), bytes);
    assert_eq!(
        list(&svc, &s).await,
        json!([{ "id": "t.page", "version": "0.1.0", "source": "package", "locked": false }])
    );
    assert_eq!(last_event(&svc, &s).await["type"], "module.changed");
    let records = audit(&svc);
    assert_eq!(records.len(), 1, "{records:?}");
    assert_eq!(records[0]["event"], "module.install");
    assert_eq!(records[0]["id"], "t.page");
    assert_eq!(records[0]["version"], "0.1.0");
    assert_eq!(records[0]["sha256"], sha);

    let again = json(install(&svc, &s, bytes).await).await;
    assert_eq!(again["outcome"], "already-installed", "{again}");
    assert_eq!(audit(&svc).len(), 1, "nothing changed, nothing audited");
}

/// M2 (01 §2.1 install-time validation): a corrupt package is 400 with
/// the diagnostics, and nothing is stored or audited.
#[tokio::test]
async fn m2_corrupt_package_is_refused_with_400() {
    let svc = Svc::new().await;
    let s = svc.session().await;
    let whole = package("t.echo");
    for bad in [
        b"not a zip".to_vec(),
        Vec::new(),
        whole[..whole.len() / 2].to_vec(),
    ] {
        let res = install(&svc, &s, bad).await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        let j = json(res).await;
        assert_eq!(j["error"]["code"], "module-refused", "{j}");
        let ds = j["error"]["diagnostics"].as_array().unwrap();
        assert!(!ds.is_empty(), "{j}");
        for d in ds {
            assert!(d["code"].as_str().unwrap().starts_with("E-"), "{d}");
            assert!(d["message"].as_str().is_some_and(|m| !m.is_empty()));
        }
    }
    assert_eq!(list(&svc, &s).await, json!([]));
    assert!(!svc.data().join("modules/t.echo").exists());
    assert!(audit(&svc).is_empty());
}

/// Task 9: the body cap admits packages past axum's 2 MB default and
/// refuses larger bodies than any package the host accepts, with 413.
#[tokio::test]
async fn m2_install_body_cap() {
    let svc = Svc::new().await;
    let s = svc.session().await;
    // t.echo plus 3 MiB that doesn't compress.
    let mut files: BTreeMap<SafePath, Vec<u8>> =
        read_package(&package("t.echo")).unwrap().files().clone();
    let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
    let pad: Vec<u8> = (0..3 << 20)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x.to_le_bytes()[0]
        })
        .collect();
    files.insert(SafePath::parse("assets/pad.bin").unwrap(), pad);
    let big = pack(&files).unwrap();
    assert!(big.len() > 3 << 20);
    let res = install(&svc, &s, big).await;
    assert_eq!(res.status(), StatusCode::OK, "{}", json(res).await);

    let res = install(&svc, &s, vec![0; INSTALL_BODY_LIMIT + 1]).await;
    assert_eq!(res.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(json(res).await["error"]["code"], "too-large");
}

/// 01 §2.5: delete removes the version, is audited and rescans; an
/// unknown id or version is 404.
#[tokio::test]
async fn m2_delete_uninstalls_audits_and_tells_clients() {
    let svc = Svc::new().await;
    let s = svc.session().await;
    let bytes = package("t.echo");
    assert_eq!(
        install(&svc, &s, bytes.clone()).await.status(),
        StatusCode::OK
    );

    let res = delete(&svc, &s, "t.echo", "0.1.0").await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        json(res).await,
        json!({ "id": "t.echo", "version": "0.1.0" })
    );
    assert!(!stored(&svc, "t.echo").exists());
    assert_eq!(list(&svc, &s).await, json!([]));
    assert_eq!(last_event(&svc, &s).await["type"], "module.changed");
    let records = audit(&svc);
    assert_eq!(records.len(), 2, "{records:?}");
    assert_eq!(records[1]["event"], "module.delete");
    assert_eq!(records[1]["id"], "t.echo");
    assert_eq!(records[1]["version"], "0.1.0");
    assert_eq!(records[1]["sha256"], sha256_hex(&bytes));

    for (id, ver) in [
        ("t.echo", "0.1.0"),
        ("t.echo", "9.9.9"),
        ("t.none", "0.1.0"),
        ("Not%20An%20Id", "0.1.0"),
    ] {
        let res = delete(&svc, &s, id, ver).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND, "{id} {ver}");
    }
    assert_eq!(audit(&svc).len(), 2);
}

/// 01 §2.2, §2.5: a version the site lock uses is not deleted (409), nor
/// any while the lock can't be read; the list says which are locked.
#[tokio::test]
async fn m2_delete_while_the_site_lock_uses_it_is_409() {
    let svc = Svc::new().await;
    let s = svc.session().await;
    let bytes = package("t.page");
    assert_eq!(
        install(&svc, &s, bytes.clone()).await.status(),
        StatusCode::OK
    );

    write_lock(&svc, &lock_for("t.page", &sha256_hex(&bytes)));
    assert_eq!(list(&svc, &s).await[0]["locked"], true);
    let res = delete(&svc, &s, "t.page", "0.1.0").await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    let j = json(res).await;
    assert_eq!(j["error"]["code"], "module-in-use", "{j}");
    assert!(
        j["error"]["message"]
            .as_str()
            .unwrap()
            .contains("modules.lock")
    );
    assert!(stored(&svc, "t.page").exists());

    write_lock(&svc, "this isn't a lock");
    assert_eq!(list(&svc, &s).await[0]["locked"], Value::Null);
    let res = delete(&svc, &s, "t.page", "0.1.0").await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    assert_eq!(json(res).await["error"]["code"], "module-lock");
    assert!(stored(&svc, "t.page").exists());

    // A lock that names another module doesn't hold this one.
    write_lock(&svc, &lock_for("t.other", &"0".repeat(64)));
    assert_eq!(list(&svc, &s).await[0]["locked"], false);
    let res = delete(&svc, &s, "t.page", "0.1.0").await;
    assert_eq!(res.status(), StatusCode::OK);
    assert!(!stored(&svc, "t.page").exists());
    let events: Vec<Value> = audit(&svc)
        .into_iter()
        .map(|r| r["event"].clone())
        .collect();
    assert_eq!(events, [json!("module.install"), json!("module.delete")]);
}

/// Plan decision H: linking a build folder arrives in phase 26.
#[tokio::test]
async fn h_link_is_501_naming_phase_26() {
    let svc = Svc::new().await;
    let s = svc.session().await;
    let res = svc
        .send(s.json(
            Method::POST,
            "/api/v1/modules/link",
            &json!({ "dir": "/tmp/x" }),
        ))
        .await;
    assert_eq!(res.status(), StatusCode::NOT_IMPLEMENTED);
    let j = json(res).await;
    assert_eq!(j["error"]["code"], "not-implemented");
    assert!(
        j["error"]["message"].as_str().unwrap().contains("phase 26"),
        "{j}"
    );
}
