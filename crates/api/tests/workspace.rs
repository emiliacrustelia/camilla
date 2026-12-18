//! The workspace service: the Editor view and id index, outside edits
//! through the watcher, and the API's own writes (phase 14 task 6; 01
//! §5.3, §6.2, §7.2; 02 J8; plan decisions G and I).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use api::changes::Page;
use common::Svc;
use serde_json::Value;

const A: &str = "01jd0000000000000000000000";
const ENTRY_A: &[u8] = b"+++\nid = \"01jd0000000000000000000000\"\nmodule = \"t.page\"\n+++\n::: title\nA\n:::\n::: body\nText.\n:::\n";
const DRAFT_B: &[u8] = b"+++\nid = \"01jd0000000000000000000001\"\nmodule = \"t.page\"\ndraft = true\n+++\n::: title\nB\n:::\n::: body\nDraft.\n:::\n";

fn events(p: &Page) -> Vec<Value> {
    match p {
        Page::Events { events, .. } => events.clone(),
        Page::Reset { .. } => panic!("unexpected reset"),
    }
}

/// Plan G, I; DEC-14 D9: the view finds entries by id, and its snapshot is
/// the Editor profile with drafts.
#[tokio::test]
async fn g_id_index_and_editor_snapshot() {
    let svc = Svc::with_files(&[("_source/a.md", ENTRY_A), ("_source/b.md", DRAFT_B)]).await;
    let ws = &svc.state.workspace;
    {
        let view = ws.view().await;
        assert!(view.load_errors.is_empty(), "{:?}", view.load_errors);
        let a = &view.entries["_source/a.md"];
        assert_eq!(a.id.as_deref(), Some(A), "{}", a.diagnostics);
        assert_eq!(view.path_of(A), Some("_source/a.md"));
        assert_eq!(
            view.entries["_source/a.md"].module.as_deref(),
            Some("t.page")
        );
        assert_eq!(view.path_of("01jd0000000000000000000009"), None);
    }
    let (rev, snapshot) = ws.snapshot().await;
    assert_eq!(rev, svc.state.changes.rev());
    assert_eq!(snapshot["profile"], "editor");
    assert_eq!(
        snapshot["entries"].as_array().unwrap().len(),
        2,
        "drafts included"
    );
}

/// 01 §7.2, 02 J8: an outside edit reaches the feed as a `snapshot.delta`
/// with no origin, then the entry's `diagnostics`.
#[tokio::test]
async fn j8_outside_edit_reaches_the_feed() {
    let svc = Svc::new().await;
    let ws = Arc::clone(&svc.state.workspace);
    let watcher = tokio::spawn(Arc::clone(&ws).watch());
    // Let the watcher start before the edit.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let rev = svc.state.changes.rev();
    let dir = svc.data().join("workspace/_source");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("c.md"), ENTRY_A).unwrap();
    let mut seen = Vec::new();
    let mut since = rev;
    for _ in 0..20 {
        match svc
            .state
            .changes
            .wait(Some(&since), Duration::from_secs(1))
            .await
        {
            Page::Events { rev, events } => {
                seen.extend(events);
                since = rev;
            }
            // Creating `_source/` can make the watcher rescan: a reload.
            Page::Reset { rev } => since = rev,
        }
        if seen.iter().any(|e| e["type"] == "diagnostics") {
            break;
        }
        if ws.view().await.path_of(A).is_some() && seen.is_empty() {
            // Applied by a reload; nothing more will come.
            break;
        }
    }
    watcher.abort();
    assert_eq!(ws.view().await.path_of(A), Some("_source/c.md"));
    if let Some(delta) = seen.iter().find(|e| e["type"] == "snapshot.delta") {
        assert_eq!(delta["origin"], Value::Null);
        assert_eq!(delta["ops"][0]["op"], "put-entry");
        assert_eq!(delta["ops"][0]["path"], "_source/c.md");
        let diag = seen.iter().find(|e| e["type"] == "diagnostics").unwrap();
        assert_eq!(diag["entry"], A);
    }
}

/// 01 §7.2: an API write's refresh carries the client's change id; the
/// watcher's echo of the same bytes adds nothing.
#[tokio::test]
async fn refresh_carries_the_origin_and_skips_echoes() {
    let svc = Svc::with_files(&[("_source/a.md", ENTRY_A)]).await;
    let ws = &svc.state.workspace;
    let path = svc.data().join("workspace/_source/a.md");
    std::fs::write(&path, DRAFT_B).unwrap();
    let rev = svc.state.changes.rev();
    ws.refresh(&["_source/a.md".to_owned()], Some("c-1"))
        .await
        .unwrap();
    let p = svc.state.changes.wait(Some(&rev), Duration::ZERO).await;
    let ev = events(&p);
    assert_eq!(ev[0]["type"], "snapshot.delta");
    assert_eq!(ev[0]["origin"], "c-1");
    let Page::Events { rev, .. } = p else {
        unreachable!()
    };
    ws.refresh(&["_source/a.md".to_owned()], None)
        .await
        .unwrap();
    let p = svc.state.changes.wait(Some(&rev), Duration::ZERO).await;
    assert!(events(&p).is_empty(), "the echo was applied again");
}

/// 01 §7.2: a removed entry is a `remove-entry` op; a new media file a
/// `put-files` op with its metadata.
#[tokio::test]
async fn refresh_removes_entries_and_lists_files() {
    let svc = Svc::with_files(&[("_source/a.md", ENTRY_A)]).await;
    let ws = &svc.state.workspace;
    let src = svc.data().join("workspace/_source");
    std::fs::remove_file(src.join("a.md")).unwrap();
    std::fs::write(src.join("notes.txt"), b"n").unwrap();
    let rev = svc.state.changes.rev();
    ws.refresh(
        &["_source/a.md".to_owned(), "_source/notes.txt".to_owned()],
        None,
    )
    .await
    .unwrap();
    let ev = events(&svc.state.changes.wait(Some(&rev), Duration::ZERO).await);
    let ops = ev[0]["ops"].as_array().unwrap();
    assert_eq!(ops[0]["op"], "remove-entry");
    assert_eq!(ops[1]["op"], "put-files");
    assert_eq!(ops[1]["files"][0], "_source/notes.txt");
    assert_eq!(ws.view().await.path_of(A), None);
}

/// 01 §7.2: a lock change reloads everything and resets the feed.
#[tokio::test]
async fn lock_change_resets_the_feed() {
    let svc = Svc::with_files(&[("_source/a.md", ENTRY_A)]).await;
    let rev = svc.state.changes.rev();
    let site = svc.data().join("workspace/_source/_site");
    std::fs::create_dir_all(&site).unwrap();
    std::fs::write(site.join("modules.lock"), b"version = 1\n").unwrap();
    svc.state
        .workspace
        .refresh(&["_source/_site/modules.lock".to_owned()], None)
        .await
        .unwrap();
    assert!(matches!(
        svc.state.changes.wait(Some(&rev), Duration::ZERO).await,
        Page::Reset { .. }
    ));
}

/// D4, D5: a changed path the store refuses (here a link) doesn't fail the
/// refresh: the workspace reloads, leaving it out as a fresh start would.
#[cfg(unix)]
#[tokio::test]
async fn d4_refresh_of_a_link_reloads_without_it() {
    let svc = Svc::with_files(&[("_source/a.md", ENTRY_A)]).await;
    let outside = svc.dir.path().join("outside.md");
    std::fs::write(&outside, DRAFT_B).unwrap();
    let src = svc.data().join("workspace/_source");
    std::os::unix::fs::symlink(&outside, src.join("b.md")).unwrap();
    let rev = svc.state.changes.rev();
    svc.state
        .workspace
        .refresh(&["_source/b.md".to_owned()], None)
        .await
        .unwrap();
    assert!(matches!(
        svc.state.changes.wait(Some(&rev), Duration::ZERO).await,
        Page::Reset { .. }
    ));
    let view = svc.state.workspace.view().await;
    assert!(!view.entries.contains_key("_source/b.md"));
    assert_eq!(view.path_of(A), Some("_source/a.md"));
}
