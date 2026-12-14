//! render-core.wasm in its own Store (01 §3.5, §4.3; 04 M9; DEC-16, S04).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use module_host::HostEngine;
use module_host::codes::{E_BUDGET_DEADLINE, E_BUDGET_MEMORY};
use module_host::limiter::Limiter;
use module_host::rc::{RenderCoreHost, TrapKind};

fn title_of(rc: &mut RenderCoreHost, id: &str) -> Option<String> {
    let id = id.to_owned();
    rc.call(move |b, s| b.site_module_site().call_get(s, &id))
        .unwrap()
        .map(|e| e.title)
}

/// 01 §3.5: the host loads a snapshot and serves `site.*` from it.
#[test]
fn rc_loads_snapshot_and_answers_queries() {
    let h = HostEngine::new().unwrap();
    let mut rc = common::render_core(&h);
    rc.load_snapshot(&common::small_site()).unwrap().unwrap();
    assert_eq!(title_of(&mut rc, "e1").as_deref(), Some("Hello"));
    assert_eq!(title_of(&mut rc, "missing"), None);
}

/// render-core refusing a snapshot is a diagnostic, not a trap, and keeps
/// the previous state (DEC-21).
#[test]
fn rc_refused_snapshot_keeps_previous_state() {
    let h = HostEngine::new().unwrap();
    let mut rc = common::render_core(&h);
    rc.load_snapshot(&common::small_site()).unwrap().unwrap();
    let refused = rc.load_snapshot(b"{\"version\": 99}").unwrap().unwrap_err();
    assert!(
        refused.iter().any(|d| d.code == "E-SNAPSHOT"),
        "{refused:?}"
    );
    assert_eq!(title_of(&mut rc, "e1").as_deref(), Some("Hello"));
    assert_eq!(rc.rebuilds(), 0);
}

/// 01 §4.3 (DEC-16, S04): the deadline interrupts render-core itself; the
/// poisoned Store is rebuilt and the snapshot replayed, so the next call
/// works.
#[test]
fn m9_rc_deadline_trap_rebuilds_store() {
    let h = HostEngine::new().unwrap();
    let mut rc = common::render_core(&h);
    rc.load_snapshot(&common::small_site()).unwrap().unwrap();
    rc.start_top_level(0);
    let trapped = rc
        .invoke(|b, s| b.site_module_build().call_publish_view(s))
        .unwrap_err();
    assert_eq!(trapped.kind, TrapKind::Deadline);
    assert_eq!(trapped.diagnostic.code, E_BUDGET_DEADLINE);
    assert_eq!(rc.rebuilds(), 1);
    assert_eq!(title_of(&mut rc, "e1").as_deref(), Some("Hello"));
}

/// 01 §4.3 "Memory" (DEC-16, S04): growth past the cap is reported as
/// E-BUDGET-MEMORY, not a generic trap, and render-core recovers.
#[test]
fn m9_rc_memory_cap_reports_budget_memory() {
    let h = HostEngine::new().unwrap();
    let component = common::render_core_component(&h);
    let mut rc =
        RenderCoreHost::with_limiter(&h, &component, Limiter::with_memory_limit(8 << 20)).unwrap();
    rc.load_snapshot(&common::small_site()).unwrap().unwrap();
    let big = common::snapshot(&[(
        "_source/big.md",
        common::entry("big", "t.echo@0", "Big", &"x".repeat(16 << 20)),
    )]);
    let trapped = rc.load_snapshot(&big).unwrap_err();
    assert_eq!(trapped.kind, TrapKind::Memory);
    assert_eq!(trapped.diagnostic.code, E_BUDGET_MEMORY);
    assert_eq!(rc.rebuilds(), 1);
    assert_eq!(title_of(&mut rc, "e1").as_deref(), Some("Hello"));
}

/// 01 §4.3 "Crash" (phase 07 security review 2, low 1): after a failed
/// replay, a reload that traps leaves render-core refusing calls; only a
/// successful load clears it.
#[test]
fn m9_trapping_reload_stays_lost() {
    let h = HostEngine::new().unwrap();
    let component = common::render_core_component(&h);
    let mut rc =
        RenderCoreHost::with_limiter(&h, &component, Limiter::with_memory_limit(8 << 20)).unwrap();
    rc.load_snapshot(&common::small_site()).unwrap().unwrap();
    rc.spoil_snapshot_for_test();
    rc.start_top_level(0);
    rc.invoke(|b, s| b.site_module_build().call_publish_view(s))
        .unwrap_err();
    assert!(rc.lost());
    let big = common::snapshot(&[(
        "_source/big.md",
        common::entry("big", "t.echo@0", "Big", &"x".repeat(16 << 20)),
    )]);
    let trapped = rc.load_snapshot(&big).unwrap_err();
    assert_eq!(trapped.kind, TrapKind::Memory);
    assert!(rc.lost());
    let e1 = "e1".to_owned();
    let refused = rc
        .call(|b, s| b.site_module_site().call_get(s, &e1))
        .unwrap_err();
    assert!(
        refused
            .diagnostic
            .message
            .contains("load the snapshot again")
    );
    rc.load_snapshot(&common::small_site()).unwrap().unwrap();
    assert!(!rc.lost());
    assert_eq!(title_of(&mut rc, "e1").as_deref(), Some("Hello"));
}

/// Deltas are replayed too after a rebuild.
#[test]
fn rc_rebuild_replays_deltas() {
    let h = HostEngine::new().unwrap();
    let mut rc = common::render_core(&h);
    rc.load_snapshot(&common::small_site()).unwrap().unwrap();
    let delta = serde_json::to_vec(&serde_json::json!({
        "version": 1,
        "ops": [{"op": "put-entry", "path": "_source/blog/two.md",
                 "source": common::entry("e2", "t.echo@0", "Second", "More.")}]
    }))
    .unwrap();
    rc.apply_delta(&delta).unwrap().unwrap();
    rc.start_top_level(0);
    rc.invoke(|b, s| b.site_module_build().call_publish_view(s))
        .unwrap_err();
    assert_eq!(title_of(&mut rc, "e2").as_deref(), Some("Second"));
}

/// 01 §2.2, S15 (phase 07 task 1): render-core is compiled into the
/// editor's cache once, then loaded from it.
#[tokio::test(flavor = "current_thread")]
async fn t4_9_render_core_from_cache() {
    use module_host::cache::CacheOutcome;
    let dir = tempfile::tempdir().unwrap();
    let store = store::LocalFs::open(dir.path()).unwrap();
    let h = HostEngine::new().unwrap();
    let wasm = common::render_core_wasm();
    let (_, first) = RenderCoreHost::from_cache(&h, &store, &wasm).await.unwrap();
    let (mut rc, second) = RenderCoreHost::from_cache(&h, &store, &wasm).await.unwrap();
    assert_eq!(
        (first, second),
        (CacheOutcome::Compiled, CacheOutcome::Loaded)
    );
    rc.load_snapshot(&common::small_site()).unwrap().unwrap();
    assert_eq!(title_of(&mut rc, "e1").as_deref(), Some("Hello"));
}
