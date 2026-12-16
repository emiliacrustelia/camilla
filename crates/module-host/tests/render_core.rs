//! render-core.wasm in its own Store (01 §3.5, §4.3; 04 M9; DEC-16, S04).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use model::{Diagnostic, Origin};
use module_host::HostEngine;
use module_host::codes::{E_BUDGET_DEADLINE, E_BUDGET_MEMORY, E_SNAPSHOT};
use module_host::limiter::Limiter;
use module_host::limits::{MAX_KEPT_DELTA_BYTES, MAX_KEPT_DELTAS};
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

/// 04 M9 (DEC-24): a body of dense blocks at the 1 MiB source cap loads
/// within a fixed share of render-core's memory. The peaks were 133.8 MiB
/// (paragraphs) and 111.5 MiB (quotes) while the analysis held copies of
/// the envelope's parts and nodes held their link data inline; they are
/// 109.8 and 79.4 MiB now. Each budget sits between the two. The title
/// and a passing publish view show that the body was parsed, not refused
/// or skipped with `E-BUDGET` (security review of this test).
#[test]
fn m9_dense_entries_load_within_their_memory_budget() {
    let h = HostEngine::new().unwrap();
    let component = common::render_core_component(&h);
    let room = render_core::annotate::MAX_SOURCE_BYTES - 1424;
    for (block, budget_mib) in [("a\n\n", 122), ("> a\n\n", 96)] {
        let body = format!("\n{}", block.repeat(room / block.len()));
        let site = common::snapshot(&[(
            "_source/blog/e0.md",
            common::entry("e0", "t.echo@0", "T", &body),
        )]);
        let limiter = Limiter::with_memory_limit(budget_mib << 20);
        let mut rc = RenderCoreHost::with_limiter(&h, &component, limiter).unwrap();
        let loaded = rc.load_snapshot(&site);
        assert!(
            matches!(loaded, Ok(Ok(()))),
            "{block:?} in {budget_mib} MiB: {:?}",
            loaded.map_err(|t| t.diagnostic.code)
        );
        assert_eq!(title_of(&mut rc, "e0").as_deref(), Some("T"), "{block:?}");
        let view = rc.publish_view().unwrap();
        assert!(view.is_ok(), "{block:?}: {:?}", view.err());
    }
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

/// A delta that puts the entry `id` with `title`, padded with JSON
/// whitespace to `len` bytes when it is shorter.
fn put_delta(id: &str, title: &str, len: usize) -> Vec<u8> {
    let mut d = serde_json::to_vec(&serde_json::json!({
        "version": 1,
        "ops": [{"op": "put-entry", "path": format!("_source/blog/{id}.md"),
                 "source": common::entry(id, "t.echo@0", title, "More.")}]
    }))
    .unwrap();
    if d.len() < len {
        d.resize(len, b' ');
    }
    d
}

/// Applies `n` deltas that each set `e2`'s title to `T<i>`.
fn apply_titles(rc: &mut RenderCoreHost, n: usize) {
    for i in 0..n {
        rc.apply_delta(&put_delta("e2", &format!("T{i}"), 0))
            .unwrap()
            .unwrap_or_else(|d| panic!("delta {i}: {d:?}"));
    }
}

/// The host's refusal of a delta past the kept-delta cap (decision H).
fn assert_cap_refusal(ds: &[Diagnostic]) {
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(
        (ds[0].code.as_str(), &ds[0].origin),
        (E_SNAPSHOT, &Origin::Host)
    );
    assert!(ds[0].is_error());
    assert!(
        ds[0].message.contains("too many changes")
            && ds[0].message.contains("load the snapshot again"),
        "{:?}",
        ds[0]
    );
}

/// 04 M9, DEC-22 (phase 08 decision H): at most 256 deltas are kept
/// since the last full load; the 257th is refused with E-SNAPSHOT.
#[test]
fn m9_delta_cap_count_refuses_the_257th_delta() {
    let h = HostEngine::new().unwrap();
    let mut rc = common::render_core(&h);
    rc.load_snapshot(&common::small_site()).unwrap().unwrap();
    apply_titles(&mut rc, MAX_KEPT_DELTAS);
    assert_eq!(rc.kept_deltas().0, MAX_KEPT_DELTAS);
    let refused = rc
        .apply_delta(&put_delta("e2", "Refused", 0))
        .unwrap()
        .unwrap_err();
    assert_cap_refusal(&refused);
    assert_eq!(rc.kept_deltas().0, MAX_KEPT_DELTAS);
}

/// 04 M9, DEC-22 (phase 08 decision H): at most 32 MiB of deltas are
/// kept; a delta that would pass it is refused, even the first after a
/// load.
#[test]
fn m9_delta_cap_bytes() {
    let h = HostEngine::new().unwrap();
    let mut rc = common::render_core(&h);
    rc.load_snapshot(&common::small_site()).unwrap().unwrap();
    let too_big = put_delta("e2", "Big", MAX_KEPT_DELTA_BYTES + 1);
    assert_cap_refusal(&rc.apply_delta(&too_big).unwrap().unwrap_err());
    assert_eq!(rc.kept_deltas(), (0, 0));
    assert_eq!(title_of(&mut rc, "e2"), None);
    // Exactly the cap is kept; one byte more is not.
    let first = put_delta("e2", "First", 1 << 20);
    let rest = put_delta("e3", "Rest", MAX_KEPT_DELTA_BYTES - first.len());
    rc.apply_delta(&first).unwrap().unwrap();
    rc.apply_delta(&rest).unwrap().unwrap();
    assert_eq!(rc.kept_deltas(), (2, MAX_KEPT_DELTA_BYTES));
    assert_eq!(title_of(&mut rc, "e3").as_deref(), Some("Rest"));
    let one_more = put_delta("e4", "One more", 0);
    assert_cap_refusal(&rc.apply_delta(&one_more).unwrap().unwrap_err());
    assert_eq!(rc.kept_deltas(), (2, MAX_KEPT_DELTA_BYTES));
    assert_eq!(title_of(&mut rc, "e4"), None);
}

/// Phase 08 decision H: a refused delta never reaches render-core, so
/// its state and the kept deltas are unchanged, also after a replay.
#[test]
fn m9_delta_cap_leaves_state_unchanged() {
    let h = HostEngine::new().unwrap();
    let mut rc = common::render_core(&h);
    rc.load_snapshot(&common::small_site()).unwrap().unwrap();
    apply_titles(&mut rc, MAX_KEPT_DELTAS);
    let kept = rc.kept_deltas();
    let last = format!("T{}", MAX_KEPT_DELTAS - 1);
    let refused = rc
        .apply_delta(&put_delta("e2", "Refused", 0))
        .unwrap()
        .unwrap_err();
    assert_cap_refusal(&refused);
    assert_eq!(rc.kept_deltas(), kept);
    assert_eq!(title_of(&mut rc, "e2").as_deref(), Some(last.as_str()));
    assert_eq!(rc.rebuilds(), 0);
    // A replay after a trap restores the kept deltas, not the refused one.
    rc.start_top_level(0);
    rc.invoke(|b, s| b.site_module_build().call_publish_view(s))
        .unwrap_err();
    assert_eq!(rc.rebuilds(), 1);
    assert_eq!(title_of(&mut rc, "e2").as_deref(), Some(last.as_str()));
    assert_eq!(rc.kept_deltas(), kept);
}

/// About `len` bytes of dense, annotated Markdown: emphasis, links, code,
/// formulas and strikethrough every few bytes, with `anns` annotations.
fn dense_entry(id: &str, len: usize, anns: usize) -> String {
    let unit = "**b** *i* [l](https://example.org/x) `c` $x^2$ ~~s~~ w ";
    let (mut body, mut notes) = (String::new(), String::new());
    let mut i = 0;
    while body.len() < len {
        if i < anns {
            body.push_str(&format!("[]{{ann-start=a{i}}}{unit}[]{{ann-end=a{i}}}"));
            notes.push_str(&format!("[^a{i}]: N *e*.\n"));
        } else {
            body.push_str(unit);
        }
        i += 1;
        if i % 20 == 0 {
            body.push_str("\n\n");
        }
    }
    format!(
        "+++\nid = \"{id}\"\nmodule = \"t.echo@0\"\n+++\n::: title\nT {id}\n:::\n\
         ::: body\n{body}\n:::\n::: notes\n{notes}:::\n"
    )
}

/// 04 M9, DEC-22 (phase 08 decision H; security review, finding 4): a
/// replay of the kept deltas at their cap, each a save of about 128 KiB of
/// dense, annotated Markdown, finishes within the one replay deadline
/// (`MAX_DEADLINE_MS`), so the site survives a trap. It took 3.7 s on an
/// Apple-silicon Mac. A timing test, so not in every run:
/// `cargo test -p module-host --release --test render_core -- --ignored`.
#[test]
#[ignore = "timing; run in release with --ignored"]
fn m9_replay_at_the_delta_cap_fits_the_deadline() {
    let h = HostEngine::new().unwrap();
    let mut rc = common::render_core(&h);
    rc.load_snapshot(&common::small_site()).unwrap().unwrap();
    let mut applied = 0;
    for i in 0..MAX_KEPT_DELTAS {
        let id = format!("d{}", i % 8);
        let delta = serde_json::to_vec(&serde_json::json!({
            "version": 1,
            "ops": [{"op": "put-entry", "path": format!("_source/blog/{id}.md"),
                     "source": dense_entry(&id, 120 << 10, 500)}]
        }))
        .unwrap();
        match rc.apply_delta(&delta).unwrap() {
            Ok(()) => applied += 1,
            Err(ds) => {
                assert_cap_refusal(&ds);
                break;
            }
        }
    }
    assert!(applied > 250, "{applied}");
    let kept = rc.kept_deltas();
    assert!(kept.1 > MAX_KEPT_DELTA_BYTES - (256 << 10), "{kept:?}");
    // A trap: the next call rebuilds render-core and replays.
    rc.start_top_level(0);
    let t = std::time::Instant::now();
    rc.invoke(|b, s| b.site_module_build().call_publish_view(s))
        .unwrap_err();
    println!("trap, rebuild and replay of {kept:?}: {:?}", t.elapsed());
    assert!(!rc.lost(), "the replay missed its deadline");
    assert_eq!(rc.kept_deltas(), kept);
    assert_eq!(title_of(&mut rc, "d0").as_deref(), Some("T d0"));
}

/// Phase 08 decision H: only a successful load resets the cap; a refused
/// load keeps what was kept, and a failed delta keeps nothing.
#[test]
fn m9_load_resets_the_delta_cap() {
    let h = HostEngine::new().unwrap();
    let mut rc = common::render_core(&h);
    rc.load_snapshot(&common::small_site()).unwrap().unwrap();
    rc.apply_delta(b"not json").unwrap().unwrap_err();
    assert_eq!(rc.kept_deltas(), (0, 0));
    apply_titles(&mut rc, MAX_KEPT_DELTAS);
    rc.load_snapshot(b"{\"version\": 99}").unwrap().unwrap_err();
    assert_eq!(rc.kept_deltas().0, MAX_KEPT_DELTAS);
    let again = put_delta("e2", "Again", 0);
    assert_cap_refusal(&rc.apply_delta(&again).unwrap().unwrap_err());
    rc.load_snapshot(&common::small_site()).unwrap().unwrap();
    assert_eq!(rc.kept_deltas(), (0, 0));
    assert_eq!(title_of(&mut rc, "e2"), None);
    rc.apply_delta(&again).unwrap().unwrap();
    assert_eq!(rc.kept_deltas(), (1, again.len()));
    assert_eq!(title_of(&mut rc, "e2").as_deref(), Some("Again"));
}

/// 01 §4.3 "Crash", 04 M9 (phase 08 decision H): with both caps reached,
/// 256 deltas of 128 KiB each, 32 MiB in all, a trap's replay completes
/// under its one deadline and nothing is lost.
#[test]
fn m9_trap_after_a_full_delta_cap_replays_within_the_cap() {
    let h = HostEngine::new().unwrap();
    let mut rc = common::render_core(&h);
    rc.load_snapshot(&common::small_site()).unwrap().unwrap();
    let each = MAX_KEPT_DELTA_BYTES / MAX_KEPT_DELTAS;
    for i in 0..MAX_KEPT_DELTAS {
        rc.apply_delta(&put_delta(&format!("d{i}"), &format!("Delta {i}"), each))
            .unwrap()
            .unwrap_or_else(|d| panic!("delta {i}: {d:?}"));
    }
    assert_eq!(rc.kept_deltas(), (MAX_KEPT_DELTAS, MAX_KEPT_DELTA_BYTES));
    let t = std::time::Instant::now();
    rc.start_top_level(0);
    let trapped = rc
        .invoke(|b, s| b.site_module_build().call_publish_view(s))
        .unwrap_err();
    eprintln!(
        "trap and replay of {MAX_KEPT_DELTAS} deltas: {:?}",
        t.elapsed()
    );
    assert_eq!(trapped.kind, TrapKind::Deadline);
    assert_eq!(rc.rebuilds(), 1);
    assert!(!rc.lost());
    assert_eq!(rc.kept_deltas(), (MAX_KEPT_DELTAS, MAX_KEPT_DELTA_BYTES));
    assert_eq!(title_of(&mut rc, "d0").as_deref(), Some("Delta 0"));
    let last = MAX_KEPT_DELTAS - 1;
    let title = format!("Delta {last}");
    assert_eq!(
        title_of(&mut rc, &format!("d{last}")).as_deref(),
        Some(title.as_str())
    );
    assert_eq!(title_of(&mut rc, "e1").as_deref(), Some("Hello"));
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
