//! Entries and the site config through the router (phase 14 task 7; 01
//! §6.1, §7.2; 02 J3; plan decisions B and G; L6, L11; DEC-24).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::time::Duration;

use api::changes::Page;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use common::{Session, Svc, header, json};
use serde_json::{Value, json};

const MODULE: &str = "t.page@1";

/// An entry's source with this id, title and body.
fn entry(id: &str, title: &str, body: &str) -> String {
    format!(
        "+++\nid = \"{id}\"\nmodule = \"{MODULE}\"\n+++\n::: title\n{title}\n:::\n::: body\n{body}\n:::\n"
    )
}

/// A service whose workspace holds these `(path, source)` files.
async fn svc(files: &[(&str, String)]) -> Svc {
    let files: Vec<(&str, &[u8])> = files.iter().map(|(p, s)| (*p, s.as_bytes())).collect();
    Svc::with_files(&files).await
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

/// A same-origin JSON write with `If-Match`.
fn put(s: &Session, path: &str, if_match: Option<&str>, body: &Value) -> Request<Body> {
    let mut b = s
        .api(Method::PUT, path)
        .header("content-type", "application/json");
    if let Some(tag) = if_match {
        b = b.header("if-match", tag);
    }
    b.body(Body::from(body.to_string())).unwrap()
}

fn on_disk(svc: &Svc, path: &str) -> Option<String> {
    std::fs::read_to_string(svc.data().join("workspace").join(path)).ok()
}

// --- Create and read -------------------------------------------------------------

/// DEC-35, 01 §6.1, §5.1: create takes a module only. It mints a ULID and
/// writes a draft without a path to its own folder, by its folder and by
/// `draft = true`.
#[tokio::test]
async fn dec35_create_makes_a_draft_without_a_path() {
    let svc = svc(&[]).await;
    let s = svc.session().await;
    let rev = svc.state.changes.rev();
    let res = svc
        .send(s.json(
            Method::POST,
            "/api/v1/entries",
            &json!({ "module": MODULE, "change": "c-create" }),
        ))
        .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let etag = header(res.headers(), "etag").to_owned();
    let b = json(res).await;
    let id = b["id"].as_str().unwrap().to_owned();
    assert_eq!(id.len(), 26, "a ULID");
    assert_eq!(b["path"], Value::Null);
    let file = format!("_source/_drafts/{id}/entry.md");
    assert_eq!(b["file"], file);
    assert_eq!(etag, format!("\"{}\"", b["etag"].as_str().unwrap()));
    let source = b["source"].as_str().unwrap();
    assert!(
        source.starts_with(&format!(
            "+++\nid = \"{id}\"\nmodule = \"{MODULE}\"\ndraft = true\n+++\n"
        )),
        "{source}"
    );
    assert_eq!(on_disk(&svc, &file).as_deref(), Some(source));
    assert_eq!(origins(&svc, &rev).await, [json!("c-create")]);

    let res = svc.send(s.get(&format!("/api/v1/entries/{id}"))).await;
    assert_eq!(res.status(), StatusCode::OK);
    let got = json(res).await;
    assert_eq!(got["source"], source);
    assert_eq!(got["path"], Value::Null);
    assert_eq!(got["file"], file);
    assert_eq!(got["etag"], b["etag"]);

    let res = svc
        .send(s.json(
            Method::POST,
            "/api/v1/entries",
            &json!({ "module": "not a module" }),
        ))
        .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
}

/// DEC-35: a draft gets its address when it is published, never here.
#[tokio::test]
async fn dec35_create_with_a_path_is_400() {
    let svc = svc(&[]).await;
    let s = svc.session().await;
    let res = svc
        .send(s.json(
            Method::POST,
            "/api/v1/entries",
            &json!({ "module": MODULE, "path": "blog/new" }),
        ))
        .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    let list = json(svc.send(s.get("/api/v1/entries")).await).await;
    assert_eq!(list, json!([]), "nothing is written");
    assert!(!svc.data().join("workspace/_source").exists());
}

/// 04 M8, D3: a folder that differs from the drafts' folder only by case
/// makes the new draft a case twin: the store refuses it with 409.
#[tokio::test]
async fn m8_create_refuses_a_case_folded_twin_on_disk() {
    let svc = Svc::with_files(&[("_source/_Drafts/x.png", b"x")]).await;
    let s = svc.session().await;
    let res = svc
        .send(s.json(
            Method::POST,
            "/api/v1/entries",
            &json!({ "module": MODULE }),
        ))
        .await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    assert_eq!(json(res).await["error"]["code"], "exists");
}

/// 01 §6.1: a body that isn't the endpoint's JSON is the API's own 400,
/// which doesn't quote the body.
#[tokio::test]
async fn g_bad_json_is_400() {
    let svc = svc(&[]).await;
    let s = svc.session().await;
    for body in [
        "{",
        r#"{"change": "c-1"}"#,
        r#"{"module": "t.page@1", "secret": "x"}"#,
    ] {
        let req = s
            .api(Method::POST, "/api/v1/entries")
            .header("content-type", "application/json")
            .body(Body::from(body))
            .unwrap();
        let res = svc.send(req).await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST, "{body}");
        let e = json(res).await;
        assert_eq!(e["error"]["code"], "json", "{body}");
        assert!(!e.to_string().contains("secret"), "{e}");
    }
}

/// 01 §6.1: an unknown or malformed id is 404.
#[tokio::test]
async fn g_unknown_entry_is_404() {
    let svc = svc(&[]).await;
    let s = svc.session().await;
    for id in ["01jd0000000000000000000000", "NOT-AN-ID", "a%2Fb"] {
        let res = svc.send(s.get(&format!("/api/v1/entries/{id}"))).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND, "{id}");
    }
}

// --- List ------------------------------------------------------------------------

/// 01 §6.1, L11: summaries in path order, `q` on path and title ignoring
/// case; an older file without an `id` is listed with `id: null`.
#[tokio::test]
async fn l11_list_with_q_shows_old_files_without_id() {
    let draft = "+++\nid = \"c1\"\nmodule = \"t.page@1\"\ndraft = true\n+++\n::: title\nGamma\n:::\n::: body\nX.\n:::\n";
    let old = "+++\ntitle_hint = 1\n+++\n::: title\nOld one\n:::\n::: body\nX.\n:::\n";
    let svc = svc(&[
        ("_source/a.md", entry("a1", "Alpha", "Text.")),
        ("_source/blog/b.md", entry("b1", "Beta *notes*", "Text.")),
        ("_source/c.md", draft.to_owned()),
        ("_source/old.md", old.to_owned()),
    ])
    .await;
    let s = svc.session().await;
    let all = json(svc.send(s.get("/api/v1/entries")).await).await;
    let all = all.as_array().unwrap();
    let paths: Vec<&str> = all.iter().map(|e| e["path"].as_str().unwrap()).collect();
    assert_eq!(paths, ["a", "blog/b", "c", "old"]);
    assert_eq!(all[0]["id"], "a1");
    assert_eq!(all[0]["title"], "Alpha");
    assert_eq!(all[0]["module"], MODULE);
    assert_eq!(all[0]["errors"], 0);
    assert!(all[0].get("draft").is_none());
    assert_eq!(all[1]["title"], "Beta notes");
    assert_eq!(all[2]["draft"], true);
    assert_eq!(all[3]["id"], Value::Null, "L11: no id yet");
    assert_eq!(all[3]["module"], Value::Null);

    let found = |q: &'static str| {
        let s = s.clone();
        let svc = &svc;
        async move {
            let v = json(svc.send(s.get(&format!("/api/v1/entries?q={q}"))).await).await;
            v.as_array()
                .unwrap()
                .iter()
                .map(|e| e["path"].as_str().unwrap().to_owned())
                .collect::<Vec<_>>()
        }
    };
    assert_eq!(found("NOTES").await, ["blog/b"], "title, any case");
    assert_eq!(found("Blog").await, ["blog/b"], "path, any case");
    assert_eq!(found("old").await, ["old"]);
    assert!(found("zzz").await.is_empty());
}

/// An entry's source with more header lines.
fn with_header(id: &str, title: &str, header: &str) -> String {
    entry(id, title, "Text.").replacen("\n+++\n", &format!("\n{header}\n+++\n"), 1)
}

/// DEC-35, 01 §5.1, §6.1: the list groups entries as drafts, posts and the
/// home page, by the folder or `draft = true`; a draft shows the address it
/// remembers. Nothing is marked before phase 24.
#[tokio::test]
async fn dec35_list_groups_and_remembered_address() {
    let aliases = "aliases = [\"blog/older\", \"blog/last\"]";
    let svc = svc(&[
        ("_source/_drafts/d1/entry.md", entry("d1", "One", "Text.")),
        (
            "_source/_drafts/d2/entry.md",
            with_header("d2", "Two", aliases),
        ),
        (
            "_source/_drafts/d3/notes.md",
            entry("d3", "No entry", "Text."),
        ),
        (
            "_source/hand.md",
            with_header("h1", "Hand", &format!("draft = true\n{aliases}")),
        ),
        ("_source/index.md", entry("home", "Home", "Text.")),
        ("_source/post.md", with_header("p1", "Post", aliases)),
    ])
    .await;
    let s = svc.session().await;
    let list = json(svc.send(s.get("/api/v1/entries")).await).await;
    let got: Vec<Value> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            assert_eq!(e["mark"], Value::Null);
            json!([e["id"], e["group"], e["path"], e["file"], e["remembered"]])
        })
        .collect();
    assert_eq!(
        got,
        [
            json!(["d1", "draft", null, "_source/_drafts/d1/entry.md", null]),
            json!([
                "d2",
                "draft",
                null,
                "_source/_drafts/d2/entry.md",
                "blog/last"
            ]),
            json!(["h1", "draft", "hand", "_source/hand.md", "hand"]),
            json!(["home", "page", "", "_source/index.md", null]),
            json!(["p1", "post", "post", "_source/post.md", null]),
        ]
    );
    // A draft without a path is found by its title.
    let two = json(svc.send(s.get("/api/v1/entries?q=two")).await).await;
    assert_eq!(two[0]["id"], "d2");
    let none = json(svc.send(s.get("/api/v1/entries?q=_drafts")).await).await;
    assert_eq!(none, json!([]), "its folder isn't its address");
}

// --- PUT -------------------------------------------------------------------------

/// Plan G: a write names the version it replaces.
#[tokio::test]
async fn g_put_without_if_match_is_428() {
    let svc = svc(&[("_source/a.md", entry("a1", "A", "Text."))]).await;
    let s = svc.session().await;
    let body = json!({ "source": entry("a1", "A", "New.") });
    for tag in [None, Some("*")] {
        let res = svc.send(put(&s, "/api/v1/entries/a1", tag, &body)).await;
        assert_eq!(res.status(), StatusCode::PRECONDITION_REQUIRED, "{tag:?}");
        assert_eq!(json(res).await["error"]["code"], "if-match");
    }
    assert_eq!(
        on_disk(&svc, "_source/a.md"),
        Some(entry("a1", "A", "Text."))
    );
}

/// Plan G, 01 §6.1: a stale version is 412 with the current ETag; the
/// current one saves atomically, and the feed carries the change id.
#[tokio::test]
async fn g_put_with_a_stale_etag_is_412_with_the_current_one() {
    let svc = svc(&[("_source/a.md", entry("a1", "A", "Text."))]).await;
    let s = svc.session().await;
    let got = json(svc.send(s.get("/api/v1/entries/a1")).await).await;
    let etag = got["etag"].as_str().unwrap().to_owned();

    let body = json!({ "source": entry("a1", "A", "New."), "change": "c-put" });
    let res = svc
        .send(put(&s, "/api/v1/entries/a1", Some("\"stale\""), &body))
        .await;
    assert_eq!(res.status(), StatusCode::PRECONDITION_FAILED);
    let e = json(res).await;
    assert_eq!(e["error"]["code"], "conflict");
    assert_eq!(e["error"]["etag"], etag.as_str());

    let rev = svc.state.changes.rev();
    let res = svc
        .send(put(
            &s,
            "/api/v1/entries/a1",
            Some(&format!("\"{etag}\"")),
            &body,
        ))
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let b = json(res).await;
    assert_ne!(b["etag"], etag.as_str());
    assert_eq!(b["id"], "a1");
    assert!(b["diagnostics"].is_array());
    assert_eq!(
        on_disk(&svc, "_source/a.md"),
        Some(entry("a1", "A", "New."))
    );
    assert_eq!(origins(&svc, &rev).await, [json!("c-put")]);

    // The old version is stale now.
    let res = svc
        .send(put(&s, "/api/v1/entries/a1", Some(&etag), &body))
        .await;
    assert_eq!(res.status(), StatusCode::PRECONDITION_FAILED);
    assert_eq!(json(res).await["error"]["etag"], b["etag"]);
}

/// DEC-24: an entry's text is at most 1 MiB.
#[tokio::test]
async fn dec24_put_over_1_mib_is_413() {
    let svc = svc(&[("_source/a.md", entry("a1", "A", "Text."))]).await;
    let s = svc.session().await;
    let got = json(svc.send(s.get("/api/v1/entries/a1")).await).await;
    let etag = got["etag"].as_str().unwrap();
    let head = "+++\nid = \"a1\"\nmodule = \"t.page@1\"\n+++\n::: title\nA\n:::\n::: body\n";
    let mut big = head.to_owned();
    big.push_str(&"x".repeat((1 << 20) + 1 - head.len()));
    assert_eq!(big.len(), (1 << 20) + 1);
    let res = svc
        .send(put(
            &s,
            "/api/v1/entries/a1",
            Some(etag),
            &json!({ "source": big }),
        ))
        .await;
    assert_eq!(res.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(json(res).await["error"]["code"], "too-large");
    // A body past the route's limit is refused the same way, unparsed.
    let huge = json!({ "source": "\n".repeat(3 << 20) });
    let res = svc
        .send(put(&s, "/api/v1/entries/a1", Some(etag), &huge))
        .await;
    assert_eq!(res.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(json(res).await["error"]["code"], "too-large");
}

/// Plan G: a text whose header reads keeps the entry's id; one whose
/// header doesn't read is saved as it is, to be fixed (RT4).
#[tokio::test]
async fn g_put_keeps_the_id() {
    let svc = svc(&[("_source/a.md", entry("a1", "A", "Text."))]).await;
    let s = svc.session().await;
    let got = json(svc.send(s.get("/api/v1/entries/a1")).await).await;
    let etag = got["etag"].as_str().unwrap().to_owned();
    let res = svc
        .send(put(
            &s,
            "/api/v1/entries/a1",
            Some(&etag),
            &json!({ "source": entry("other", "A", "Text.") }),
        ))
        .await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    assert_eq!(json(res).await["error"]["code"], "id-changed");
    let broken = "+++\nid = \"a1\"\nmodule = [\n+++\n::: title\nA\n:::\n";
    let res = svc
        .send(put(
            &s,
            "/api/v1/entries/a1",
            Some(&etag),
            &json!({ "source": broken }),
        ))
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let b = json(res).await;
    assert!(
        b["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["severity"] == "error"),
        "{b}"
    );
    assert_eq!(on_disk(&svc, "_source/a.md").as_deref(), Some(broken));
}

// --- Adopt -----------------------------------------------------------------------

/// L11, plan G: adopt gives an older file an id and the module the author
/// chose; render-core writes the text. Adopting again is 409.
#[tokio::test]
async fn l11_adopt_adds_id_and_module() {
    let old = "+++\ndate = 2026-12-01\n+++\n::: title\nOld\n:::\n::: body\nText.\n:::\n";
    let named = "+++\nmodule = \"t.page@1\"\n+++\n::: title\nN\n:::\n::: body\nText.\n:::\n";
    let svc = svc(&[
        ("_source/blog/old.md", old.to_owned()),
        ("_source/named.md", named.to_owned()),
    ])
    .await;
    let s = svc.session().await;
    let rev = svc.state.changes.rev();
    let res = svc
        .send(s.json(
            Method::POST,
            "/api/v1/entries/adopt",
            &json!({ "path": "blog/old", "module": MODULE, "change": "c-adopt" }),
        ))
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let b = json(res).await;
    let id = b["id"].as_str().unwrap();
    assert_eq!(id.len(), 26);
    assert_eq!(b["path"], "blog/old");
    let source = b["source"].as_str().unwrap();
    assert!(
        source.starts_with(&format!(
            "+++\nid = \"{id}\"\nmodule = \"{MODULE}\"\ndate = 2026-12-01\n+++\n"
        )),
        "{source}"
    );
    assert_eq!(
        on_disk(&svc, "_source/blog/old.md").as_deref(),
        Some(source)
    );
    assert_eq!(origins(&svc, &rev).await, [json!("c-adopt")]);
    let list = json(svc.send(s.get("/api/v1/entries?q=old")).await).await;
    assert_eq!(list[0]["id"], id);
    assert_eq!(list[0]["module"], MODULE);

    let again = svc
        .send(s.json(
            Method::POST,
            "/api/v1/entries/adopt",
            &json!({ "path": "blog/old", "module": MODULE }),
        ))
        .await;
    assert_eq!(again.status(), StatusCode::CONFLICT);
    assert_eq!(json(again).await["error"]["code"], "has-id");

    // A header that names a module keeps it: another one is 409, the same
    // one only adds the id.
    let other = svc
        .send(s.json(
            Method::POST,
            "/api/v1/entries/adopt",
            &json!({ "path": "named", "module": "t.other@1" }),
        ))
        .await;
    assert_eq!(other.status(), StatusCode::CONFLICT);
    assert_eq!(json(other).await["error"]["code"], "module");
    let same = svc
        .send(s.json(
            Method::POST,
            "/api/v1/entries/adopt",
            &json!({ "path": "named", "module": MODULE }),
        ))
        .await;
    assert_eq!(same.status(), StatusCode::OK);
    let src = json(same).await["source"].as_str().unwrap().to_owned();
    assert_eq!(src.matches("module = ").count(), 1, "{src}");

    let missing = svc
        .send(s.json(
            Method::POST,
            "/api/v1/entries/adopt",
            &json!({ "path": "nope", "module": MODULE }),
        ))
        .await;
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);
}

/// L11, DEC-35: a file without an id in a draft's folder is adopted by its
/// file, since it has no path; it stays where it is.
#[tokio::test]
async fn l11_adopt_a_file_in_a_draft_folder() {
    let old = "+++\ndate = 2026-12-01\n+++\n::: title\nOld\n:::\n::: body\nText.\n:::\n";
    let file = "_source/_drafts/mine/entry.md";
    let svc = svc(&[
        (file, old.to_owned()),
        ("_source/_drafts/mine/notes.md", old.to_owned()),
        ("_source/a.md", old.to_owned()),
    ])
    .await;
    let s = svc.session().await;
    let adopt = |body: Value| {
        let mut body = body;
        body["module"] = json!(MODULE);
        svc.send(s.json(Method::POST, "/api/v1/entries/adopt", &body))
    };
    for bad in [
        json!({}),
        json!({ "path": "a", "file": "_source/a.md" }),
        json!({ "path": "_drafts/mine" }),
        json!({ "file": "_source/_drafts/mine/notes.md" }),
        json!({ "file": "_source/_drafts/../a.md" }),
        json!({ "file": "_source/_site/config.toml" }),
        json!({ "file": "/etc/passwd" }),
    ] {
        let res = adopt(bad.clone()).await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST, "{bad}");
    }
    let res = adopt(json!({ "file": file })).await;
    assert_eq!(res.status(), StatusCode::OK);
    let b = json(res).await;
    let id = b["id"].as_str().unwrap();
    assert_eq!(
        (id.len(), &b["path"], &b["file"]),
        (26, &Value::Null, &json!(file))
    );
    assert_eq!(on_disk(&svc, file).as_deref(), b["source"].as_str());
    let list = json(svc.send(s.get("/api/v1/entries")).await).await;
    assert_eq!(list[0]["id"], id);
    assert_eq!(list[0]["group"], "draft");
    // A file at an address can be named by its file too.
    let res = adopt(json!({ "file": "_source/a.md" })).await;
    assert_eq!(json(res).await["path"], "a");
}

// --- Move ------------------------------------------------------------------------

async fn move_to(svc: &Svc, s: &Session, id: &str, body: &Value) -> (StatusCode, Value) {
    let res = svc
        .send(s.json(Method::POST, &format!("/api/v1/entries/{id}/move"), body))
        .await;
    (res.status(), json(res).await)
}

/// L6, plan B and G: a move is 409 with the entries that embed this one
/// (`editor.inbound`), then `force` moves the file and keeps the id.
#[tokio::test]
async fn l6_move_lists_inbound_embeds_then_force_moves() {
    let svc = svc(&[
        (
            "_source/blog/src.md",
            entry("src", "S", "[]{anchor-block=x}Kept."),
        ),
        ("_source/blog/page.md", entry("page", "P", "![](tx:src#x)")),
    ])
    .await;
    let s = svc.session().await;
    let (status, e) = move_to(&svc, &s, "src", &json!({ "path": "blog/moved" })).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(e["error"]["code"], "dependents");
    assert_eq!(
        e["error"]["dependents"],
        json!({
            "inbound": [{ "path": "blog/page", "id": "page", "kind": "embed", "anchor": "x" }],
            "media": [],
            "children": [],
        })
    );
    assert!(on_disk(&svc, "_source/blog/src.md").is_some());

    let rev = svc.state.changes.rev();
    let (status, b) = move_to(
        &svc,
        &s,
        "src",
        &json!({ "path": "notes/moved", "force": true, "change": "c-move" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{b}");
    assert_eq!(b["path"], "notes/moved");
    assert!(on_disk(&svc, "_source/blog/src.md").is_none());
    assert_eq!(
        on_disk(&svc, "_source/notes/moved.md"),
        Some(entry("src", "S", "[]{anchor-block=x}Kept.")),
        "byte for byte"
    );
    assert_eq!(origins(&svc, &rev).await, [json!("c-move")]);
    let got = json(svc.send(s.get("/api/v1/entries/src")).await).await;
    assert_eq!(got["path"], "notes/moved", "the id is kept");
}

/// L6: media the entry uses stay where they are, so a move to another
/// folder lists them (Markdown images and the header `image`); a move
/// within the folder needs no `force`.
#[tokio::test]
async fn l6_move_lists_media_that_would_not_resolve() {
    let with_image = "+++\nid = \"a1\"\nmodule = \"t.page@1\"\nimage = \"cover.png\"\n+++\n::: title\nA\n:::\n::: body\n![A figure](fig.png)\n\nSee ![x](https://example.org/x.png) and ![y](missing.png).\n:::\n";
    let svc = Svc::with_files(&[
        ("_source/blog/a.md", with_image.as_bytes()),
        ("_source/blog/fig.png", b"\x89PNG\r\n\x1a\nfake"),
        ("_source/blog/cover.png", b"\x89PNG\r\n\x1a\nfake"),
    ])
    .await;
    let s = svc.session().await;
    let (status, e) = move_to(&svc, &s, "a1", &json!({ "path": "notes/a" })).await;
    assert_eq!(status, StatusCode::CONFLICT, "{e}");
    assert_eq!(
        e["error"]["dependents"]["media"],
        json!([{ "src": "cover.png" }, { "src": "fig.png" }]),
        "URLs and files that don't resolve now aren't listed"
    );
    assert_eq!(e["error"]["dependents"]["inbound"], json!([]));
    let (status, b) = move_to(&svc, &s, "a1", &json!({ "path": "blog/b" })).await;
    assert_eq!(status, StatusCode::OK, "same folder: {b}");
    assert!(on_disk(&svc, "_source/blog/b.md").is_some());
}

/// L6: entries under the moved entry's folder are left behind, so they
/// are listed; `force` moves the entry alone.
#[tokio::test]
async fn l6_move_lists_children_then_force() {
    let svc = svc(&[
        ("_source/blog.md", entry("blog", "Blog", "Index.")),
        ("_source/blog/x.md", entry("x1", "X", "Text.")),
        ("_source/other.md", entry("o1", "O", "Text.")),
    ])
    .await;
    let s = svc.session().await;
    let (status, e) = move_to(&svc, &s, "blog", &json!({ "path": "archive" })).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(
        e["error"]["dependents"]["children"],
        json!([{ "id": "x1", "path": "blog/x" }])
    );
    let (status, e) = move_to(&svc, &s, "blog", &json!({ "path": "other" })).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(e["error"]["code"], "exists");
    let (status, _) = move_to(&svc, &s, "blog", &json!({ "path": "blog" })).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, b) = move_to(
        &svc,
        &s,
        "blog",
        &json!({ "path": "archive", "force": true }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{b}");
    assert!(on_disk(&svc, "_source/archive.md").is_some());
    assert!(
        on_disk(&svc, "_source/blog/x.md").is_some(),
        "children stay"
    );
}

// --- Delete ----------------------------------------------------------------------

/// 01 §6.1, plan B: delete is 409 with the entries that embed this one,
/// then `force` deletes it.
#[tokio::test]
async fn g_delete_lists_inbound_embeds_then_force_deletes() {
    let svc = svc(&[
        (
            "_source/src.md",
            entry("src", "S", "[]{anchor-block=x}Kept."),
        ),
        (
            "_source/page.md",
            entry("page", "P", "Before.\n\n![](tx:src#x)"),
        ),
        (
            "_source/self.md",
            entry("self", "Me", "[]{anchor-block=y}A.\n\n![](tx:self#y)"),
        ),
    ])
    .await;
    let s = svc.session().await;
    let del = |path: &str| {
        s.api(Method::DELETE, path)
            .header("content-type", "application/json")
            .body(Body::empty())
            .unwrap()
    };
    let res = svc.send(del("/api/v1/entries/src")).await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    let e = json(res).await;
    assert_eq!(e["error"]["code"], "dependents");
    assert_eq!(
        e["error"]["dependents"],
        json!({ "inbound": [{ "path": "page", "id": "page", "kind": "embed", "anchor": "x" }] })
    );
    assert!(on_disk(&svc, "_source/src.md").is_some());

    let rev = svc.state.changes.rev();
    let res = svc
        .send(del("/api/v1/entries/src?force=true&change=c-del"))
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(json(res).await["path"], "src");
    assert!(on_disk(&svc, "_source/src.md").is_none());
    assert_eq!(origins(&svc, &rev).await, [json!("c-del")]);
    let res = svc.send(s.get("/api/v1/entries/src")).await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);

    // An entry that only embeds itself has no dependents.
    let res = svc.send(del("/api/v1/entries/self")).await;
    assert_eq!(res.status(), StatusCode::OK);
}

// --- Site config -----------------------------------------------------------------

/// 01 §6.1: the config is read with its ETag and written with `If-Match`
/// (428, 412 with the current one), and the write reaches the feed.
#[tokio::test]
async fn g_site_config_put_and_412() {
    let config = "title = \"Site\"\nurl = \"https://example.org/\"\n";
    let svc = svc(&[("_source/_site/config.toml", config.to_owned())]).await;
    let s = svc.session().await;
    let res = svc.send(s.get("/api/v1/site/config")).await;
    assert_eq!(res.status(), StatusCode::OK);
    let b = json(res).await;
    assert_eq!(b["source"], config);
    let etag = b["etag"].as_str().unwrap().to_owned();

    let next = "title = \"Site 2\"\nurl = \"https://example.org/\"\n";
    let body = json!({ "source": next, "change": "c-config" });
    let res = svc.send(put(&s, "/api/v1/site/config", None, &body)).await;
    assert_eq!(res.status(), StatusCode::PRECONDITION_REQUIRED);
    let res = svc
        .send(put(&s, "/api/v1/site/config", Some("\"old\""), &body))
        .await;
    assert_eq!(res.status(), StatusCode::PRECONDITION_FAILED);
    assert_eq!(json(res).await["error"]["etag"], etag.as_str());

    let rev = svc.state.changes.rev();
    let res = svc
        .send(put(&s, "/api/v1/site/config", Some(&etag), &body))
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_ne!(json(res).await["etag"], etag.as_str());
    assert_eq!(
        on_disk(&svc, "_source/_site/config.toml").as_deref(),
        Some(next)
    );
    assert_eq!(origins(&svc, &rev).await, [json!("c-config")]);
    assert_eq!(
        svc.state.workspace.view().await.config.as_deref(),
        Some(next)
    );
}

/// 01 §6.1: a site without a config has none to read or replace.
#[tokio::test]
async fn g_missing_site_config_is_404() {
    let svc = svc(&[]).await;
    let s = svc.session().await;
    let res = svc.send(s.get("/api/v1/site/config")).await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    let res = svc
        .send(put(
            &s,
            "/api/v1/site/config",
            Some("\"x\""),
            &json!({ "source": "" }),
        ))
        .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
}

/// Security review nit: an `If-Match` on DELETE must name the current
/// version (412 with it otherwise); without one, delete goes ahead.
#[tokio::test]
async fn g_delete_with_if_match_checks_the_version() {
    let svc = svc(&[("_source/a.md", entry("a", "A", "Text."))]).await;
    let s = svc.session().await;
    let got = svc.send(s.get("/api/v1/entries/a")).await;
    assert_eq!(got.status(), StatusCode::OK);
    let etag = header(got.headers(), "etag").to_owned();
    let del = |tag: &str| {
        s.api(Method::DELETE, "/api/v1/entries/a")
            .header("content-type", "application/json")
            .header("if-match", tag)
            .body(Body::empty())
            .unwrap()
    };
    let res = svc.send(del("\"0000\"")).await;
    assert_eq!(res.status(), StatusCode::PRECONDITION_FAILED);
    assert_eq!(json(res).await["error"]["etag"], etag.trim_matches('"'));
    assert!(on_disk(&svc, "_source/a.md").is_some());
    assert_eq!(svc.send(del(&etag)).await.status(), StatusCode::OK);
    assert!(on_disk(&svc, "_source/a.md").is_none());
}
