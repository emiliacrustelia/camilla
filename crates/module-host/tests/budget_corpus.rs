//! The quadratic-input corpus (04 M9, T4.6; phase 08 decision D).
//!
//! Each input is fed to render-core.wasm through the exports that parse an
//! entry (`editor.parse-entry`, `content.annotated`, `content.markdown`)
//! with the default per-call deadline. Every call must end in a result,
//! `E-BUDGET` or `E-BUDGET-DEADLINE`: never another trap, and never a
//! memory exhaustion. Entries at the 4 MiB source cap are checked apart:
//! prose fits every budget, and dense markup ends in a budget code. The
//! timings are printed (`--nocapture`) so a slow input shows before it
//! reaches the deadline.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::time::Instant;

use module_host::HostEngine;
use module_host::limits::{DEFAULT_DEADLINE_MS, MAX_DEADLINE_MS};
use module_host::rc::bindings::exports::site::module::content::Profile;
use module_host::rc::{RenderCoreHost, TrapKind};

const E_BUDGET: &str = "E-BUDGET";

/// One export called on an input: how it ended, or the trap that stopped it.
type Call<'a> = Box<dyn Fn(&mut RenderCoreHost) -> Result<String, String> + 'a>;

/// An entry with this body (and these note lines).
fn entry(body: &str, notes: &str) -> String {
    let notes = if notes.is_empty() {
        String::new()
    } else {
        format!("::: notes\n{notes}:::\n")
    };
    format!(
        "+++\nformat = \"blog-entry/1\"\n+++\n::: title\nT\n:::\n::: body\n{body}\n:::\n{notes}"
    )
}

/// `n` annotations, each over the whole body (start markers first).
fn stacked_annotations(n: usize, text: &str) -> (String, String) {
    let starts: String = (0..n).map(|i| format!("[]{{ann-start=a{i}}}")).collect();
    let ends: String = (0..n)
        .rev()
        .map(|i| format!("[]{{ann-end=a{i}}}"))
        .collect();
    let notes: String = (0..n).map(|i| format!("[^a{i}]: N.\n")).collect();
    (format!("{starts}{text}{ends}"), notes)
}

/// `n` annotations side by side, one word each.
fn many_annotations(n: usize) -> (String, String) {
    let body: String = (0..n)
        .map(|i| format!("[]{{ann-start=a{i}}}w[]{{ann-end=a{i}}} "))
        .collect();
    let notes: String = (0..n).map(|i| format!("[^a{i}]: N.\n")).collect();
    (body, notes)
}

/// Code spans of growing backtick runs, the classic CommonMark quadratic.
fn backtick_ladder(max: usize) -> String {
    (1..=max).map(|n| format!("{} x ", "`".repeat(n))).collect()
}

fn corpus() -> Vec<(&'static str, String, String)> {
    let mib = 1 << 20;
    let (stack, stack_notes) = stacked_annotations(1000, &"word ".repeat(200_000));
    let (many, many_notes) = many_annotations(1001);
    let (allowed, allowed_notes) = many_annotations(1000);
    let anchors: String = (0..1001)
        .map(|i| format!("[]{{anchor-start=r{i}}}w[]{{anchor-end=r{i}}} "))
        .collect();
    vec![
        ("source over 4 MiB", "x".repeat(4 * mib + 1), String::new()),
        (
            "block quotes 100k deep",
            format!("{}x", ">".repeat(100_000)),
            String::new(),
        ),
        (
            "lists 10k deep",
            format!("{}x", "- ".repeat(10_000)),
            String::new(),
        ),
        (
            "emphasis 10k deep",
            format!("{}x{}", "*a ".repeat(10_000), "*".repeat(10_000)),
            String::new(),
        ),
        ("1M asterisks", "*".repeat(mib), String::new()),
        ("unclosed emphasis", "*a _b ".repeat(300_000), String::new()),
        ("1M open brackets", "[".repeat(mib), String::new()),
        ("unclosed links", "[a](".repeat(200_000), String::new()),
        ("unclosed images", "![a](b ".repeat(150_000), String::new()),
        ("backtick ladder", backtick_ladder(1400), String::new()),
        ("1M dollars", "$".repeat(mib), String::new()),
        ("unclosed formulas", "$a ".repeat(300_000), String::new()),
        (
            "display formula openers",
            "$$a\n".repeat(200_000),
            String::new(),
        ),
        (
            "malformed tokens",
            "[]{ann-start=a".repeat(70_000),
            String::new(),
        ),
        ("sigils", "[]{".repeat(300_000), String::new()),
        ("raw HTML openers", "<a ".repeat(300_000), String::new()),
        ("entities", "&#1".repeat(300_000), String::new()),
        ("hard breaks", "a\\\n".repeat(300_000), String::new()),
        (
            "wide table",
            format!(
                "{}|\n{}|\n{}|",
                "| a ".repeat(5_000),
                "| - ".repeat(5_000),
                "| b ".repeat(5_000)
            ),
            String::new(),
        ),
        ("1001 annotations", many, many_notes),
        ("1000 annotations", allowed, allowed_notes),
        ("1001 anchors", anchors, String::new()),
        ("1000 annotations over 1 MB", stack, stack_notes),
        (
            "text needing escapes",
            "a*b_c[d]e`f<g>h#i ".repeat(100_000),
            String::new(),
        ),
    ]
}

/// How one call ended.
fn outcome<T>(
    r: Result<Result<T, Vec<String>>, module_host::rc::Trapped>,
) -> Result<String, String> {
    match r {
        Ok(Ok(_)) => Ok("ok".to_owned()),
        Ok(Err(codes)) if codes.iter().any(|c| c == E_BUDGET) => Ok(E_BUDGET.to_owned()),
        Ok(Err(codes)) => {
            let unique: std::collections::BTreeSet<String> = codes.into_iter().collect();
            Ok(format!("refused {unique:?}"))
        }
        Err(t) if t.kind == TrapKind::Deadline => Ok(t.diagnostic.code.clone()),
        Err(t) => Err(format!("{}: {}", t.diagnostic.code, t.diagnostic.message)),
    }
}

/// Runs `parse-entry`, `annotated` and `markdown` on an entry with this
/// body and these notes, each under `deadline_ms`: the export's name, how
/// it ended (`Err` for a trap other than the deadline) and the time.
fn run_exports(
    rc: &mut RenderCoreHost,
    body: &str,
    notes: &str,
    deadline_ms: u64,
) -> Vec<(&'static str, Result<String, String>, u128)> {
    let codes = |ds: Vec<module_host::rc::bindings::exports::site::module::types::Diagnostic>| {
        ds.into_iter().map(|d| d.code).collect::<Vec<_>>()
    };
    let src = entry(body, notes);
    let mut parts = vec![
        ("title".to_owned(), "T".to_owned()),
        ("body".to_owned(), body.to_owned()),
    ];
    if !notes.is_empty() {
        parts.push(("notes".to_owned(), notes.to_owned()));
    }
    let calls: [(&'static str, Call<'_>); 3] = [
        (
            "parse-entry",
            Box::new(|rc: &mut RenderCoreHost| {
                outcome(rc.invoke(|b, s| {
                    b.site_module_editor()
                        .call_parse_entry(s, &src)
                        .map(|r| r.map_err(codes))
                }))
            }),
        ),
        (
            "annotated",
            Box::new(|rc: &mut RenderCoreHost| {
                outcome(rc.invoke(|b, s| {
                    b.site_module_content()
                        .call_annotated(s, &parts, None)
                        .map(|r| r.map_err(codes))
                }))
            }),
        ),
        (
            "markdown",
            Box::new(|rc: &mut RenderCoreHost| {
                outcome(rc.invoke(|b, s| {
                    b.site_module_content()
                        .call_markdown(s, body, Profile::Block, None)
                        .map(|r| r.map_err(codes))
                }))
            }),
        ),
    ];
    calls
        .iter()
        .map(|(call, f)| {
            rc.start_top_level(deadline_ms);
            let t = Instant::now();
            let r = f(rc);
            (*call, r, t.elapsed().as_millis())
        })
        .collect()
}

/// 04 M9: no input aborts render-core; each ends in a result, `E-BUDGET`
/// or the deadline.
#[test]
fn m9_quadratic_inputs_end_in_a_result_or_a_budget() {
    let engine = HostEngine::new().unwrap();
    let component = common::render_core_component(&engine);
    let mut rc = RenderCoreHost::new(&engine, &component).unwrap();
    let mut failures = Vec::new();
    for (name, body, notes) in corpus() {
        for (call, r, ms) in run_exports(&mut rc, &body, &notes, DEFAULT_DEADLINE_MS) {
            match r {
                Ok(how) => println!("{name:32} {call:12} {how:24} {ms:>6} ms"),
                Err(e) => failures.push(format!("{name}: {call}: {e} after {ms} ms")),
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// `unit` repeated to just under the 4 MiB source cap (phase 08 decision D),
/// leaving room for the entry's envelope.
fn near_the_cap(unit: &str) -> String {
    unit.repeat((4 * 1024 * 1024 - 1024) / unit.len())
}

/// 04 M9, phase 08 decision D: prose at the 4 MiB source cap fits the
/// 256 MiB memory budget in every export. (Its time is printed, not
/// checked: it is about half the default deadline on a fast machine, so
/// the test runs at the largest deadline a manifest may set.) Dense inline
/// markup at that size (an emphasis every six bytes) takes more memory
/// than the budget, one atom per character being the spec's model: it ends
/// in `E-BUDGET-MEMORY`, the host's budget code (DEC-16), never in a trap
/// of another kind.
#[test]
fn m9_entries_at_the_source_cap() {
    let engine = HostEngine::new().unwrap();
    let component = common::render_core_component(&engine);
    let mut rc = RenderCoreHost::new(&engine, &component).unwrap();
    let prose = near_the_cap(
        "An ordinary paragraph of prose, with *some* emphasis, a `code span` \
         and [a link](https://example.org/page) in it.\n\n",
    );
    for (call, r, ms) in run_exports(&mut rc, &prose, "", MAX_DEADLINE_MS) {
        println!("prose at the cap   {call:12} {r:?} {ms:>6} ms");
        assert_eq!(r, Ok("ok".to_owned()), "prose at the cap: {call}");
    }
    let dense = near_the_cap("a *b* ");
    for (call, r, ms) in run_exports(&mut rc, &dense, "", MAX_DEADLINE_MS) {
        println!("dense at the cap   {call:12} {r:?} {ms:>6} ms");
        let budget = match &r {
            Ok(how) => how == "ok" || how.starts_with("E-BUDGET"),
            Err(e) => e.starts_with("E-BUDGET-MEMORY:"),
        };
        assert!(budget, "dense at the cap: {call}: {r:?}");
    }
}
