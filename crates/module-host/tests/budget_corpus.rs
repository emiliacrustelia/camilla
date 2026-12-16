//! The quadratic-input corpus (04 M9, T4.6; phase 08 decision D).
//!
//! Each input is fed to render-core.wasm through the exports that parse an
//! entry (`editor.parse-entry`, `content.annotated`, `content.markdown`)
//! with the default per-call deadline. Every call must end in a result,
//! `E-BUDGET` or `E-BUDGET-DEADLINE`: never another trap, and never a
//! memory exhaustion. Entries at the 1 MiB source cap are checked apart
//! (DEC-24): prose and every dense pattern measured fit the memory budget, Save
//! included; dense markup over the cap is `E-BUDGET` before it is parsed;
//! and annotations overlapping dense markup end in `E-MODEL` or, past the
//! 16 MiB `main` cap on the article, `E-BUDGET`. The
//! timings are printed (`--nocapture`) so a slow input shows before it
//! reaches the deadline.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::time::Instant;

use module_host::HostEngine;
use module_host::codes::E_BUDGET_MEMORY;
use module_host::limits::{DEFAULT_DEADLINE_MS, MAX_DEADLINE_MS};
use module_host::rc::bindings::exports::site::module::content::Profile;
use module_host::rc::{RenderCoreHost, TrapKind};
use render_core::annotate::{MAX_MODEL_BYTES, MAX_SOURCE_BYTES};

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
    // Room for the envelope, so the input reaches the parser (DEC-24).
    let cap = MAX_SOURCE_BYTES - 1024;
    let (stack, stack_notes) = stacked_annotations(1000, &"word ".repeat(180_000));
    let (many, many_notes) = many_annotations(1001);
    let (allowed, allowed_notes) = many_annotations(1000);
    let anchors = |n: usize| -> String {
        (0..n)
            .map(|i| format!("[]{{anchor-start=r{i}}}w[]{{anchor-end=r{i}}} "))
            .collect()
    };
    vec![
        (
            "source over 1 MiB",
            "x".repeat(MAX_SOURCE_BYTES + 1),
            String::new(),
        ),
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
        ("asterisks to the cap", "*".repeat(cap), String::new()),
        ("unclosed emphasis", "*a _b ".repeat(170_000), String::new()),
        ("open brackets to the cap", "[".repeat(cap), String::new()),
        ("unclosed links", "[a](".repeat(200_000), String::new()),
        ("unclosed images", "![a](b ".repeat(140_000), String::new()),
        ("backtick ladder", backtick_ladder(1400), String::new()),
        ("dollars to the cap", "$".repeat(cap), String::new()),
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
        ("1001 anchors", anchors(1001), String::new()),
        ("1000 anchors", anchors(1000), String::new()),
        ("1000 annotations over 0.9 MB", stack, stack_notes),
        (
            "text needing escapes",
            "a*b_c[d]e`f<g>h#i ".repeat(55_000),
            String::new(),
        ),
        // Quadratic before the phase 08 security review: the model listed a
        // container's children by scanning the whole part, and each block
        // anchor scanned every node and atom.
        ("20k-item list", "- a\n".repeat(20_000), String::new()),
        (
            "1000 block anchors over 1 MB",
            (0..1000)
                .map(|i| format!("[]{{anchor-block=b{i}}}{}\n\n", "word ".repeat(200)))
                .collect(),
            String::new(),
        ),
    ]
}

/// Any outcome but a trap other than the deadline.
const ANY: &str = "*";

/// What `parse-entry`, `annotated` and `markdown` must give for an input,
/// beyond not trapping: an input over a cap must end in `E-BUDGET`, the
/// same input at the cap must not, and inputs that were quadratic must
/// finish (04 M9; phase 08 security review). `content.markdown` reads no
/// annotations, so their counts don't apply to it. Other inputs may also
/// reach the deadline on a slow machine, which the contract allows.
fn expected(name: &str) -> [&'static str; 3] {
    match name {
        "source over 1 MiB" | "block quotes 100k deep" | "lists 10k deep" | "emphasis 10k deep" => {
            [E_BUDGET; 3]
        }
        "1001 annotations" | "1001 anchors" => [E_BUDGET, E_BUDGET, "ok"],
        "1000 annotations" | "1000 anchors" | "20k-item list" | "1000 block anchors over 1 MB" => {
            ["ok"; 3]
        }
        _ => [ANY; 3],
    }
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
    let corpus = corpus();
    let pinned = corpus.iter().filter(|c| expected(c.0) != [ANY; 3]).count();
    assert_eq!(pinned, 10, "an expectation names an input the corpus lacks");
    for (name, body, notes) in corpus {
        // Every input but the oversized one reaches the parser (DEC-24).
        if name != "source over 1 MiB" {
            let len = entry(&body, &notes).len();
            assert!(
                len <= MAX_SOURCE_BYTES,
                "{name} is {len} bytes, over the cap"
            );
        }
        let runs = run_exports(&mut rc, &body, &notes, DEFAULT_DEADLINE_MS);
        for ((call, r, ms), want) in runs.into_iter().zip(expected(name)) {
            match r {
                Ok(how) if want == ANY || how == want => {
                    println!("{name:32} {call:12} {how:24} {ms:>6} ms");
                }
                Ok(how) => failures.push(format!("{name}: {call}: {how}, expected {want}")),
                Err(e) => failures.push(format!("{name}: {call}: {e} after {ms} ms")),
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// `unit` repeated to just under the 1 MiB source cap (DEC-24), leaving
/// room for the entry's envelope.
fn near_the_cap(unit: &str) -> String {
    unit.repeat((MAX_SOURCE_BYTES - 1024) / unit.len())
}

/// The dense patterns measured for DEC-24: a markup character every other
/// byte, one-word lines, and blocks and inline elements of every kind. The
/// last two came later: caret definitions take the most parses of a part
/// (eight rounds, spec §1.6 decision 5), and CRLF lines keep a point of a
/// part's offset map per line (04 M9, DEC-24 follow-up).
const DENSE: [(&str, &str); 18] = [
    ("a*", "a*"),
    ("[a", "[a"),
    ("emphasis", "a *b* "),
    ("links", "[l](u) "),
    ("code spans", "`a"),
    ("formulas", "$x$ "),
    ("html", "<b>x</b> "),
    ("hard breaks", "a\\\n"),
    ("soft breaks", "a\n"),
    ("paragraphs", "a\n\n"),
    ("list items", "- a\n"),
    ("quotes", "> a\n\n"),
    ("headings", "# a\n"),
    ("rules", "***\n"),
    ("table rows", "|a|b|\n"),
    ("title lines", "a\n"),
    ("caret definitions", "[^a]: b\n\n"),
    ("CRLF lines", "a\r\n"),
];

/// (name, title, body) of prose and of each [`DENSE`] pattern at the cap.
/// "title lines" fills the title instead of the body.
fn at_the_cap() -> Vec<(&'static str, String, String)> {
    let prose = near_the_cap(
        "An ordinary paragraph of prose, with *some* emphasis, a `code span` \
         and [a link](https://example.org/page) in it.\n\n",
    );
    let mut v = vec![("prose", "T".to_owned(), prose)];
    for (name, unit) in DENSE {
        let mut text = near_the_cap(unit);
        if name == "table rows" {
            text.insert_str(0, "|h|h|\n|-|-|\n");
            text.truncate(text.len() - 12);
        }
        v.push(if name == "title lines" {
            (name, text.trim_end().to_owned(), "x".to_owned())
        } else {
            (name, "T".to_owned(), text)
        });
    }
    v
}

/// One call: its name, how it ended and its time.
type Step = (&'static str, Result<String, String>, u128);

/// The editor's calls on one entry, in order, on one render-core instance:
/// `snapshot.load` of a site holding just the entry, then `render-preview`,
/// `parse-entry`, `annotated` and `markdown`, and `serialize-entry` of the
/// model `parse-entry` gave, if it gave one; each at `MAX_DEADLINE_MS`. The
/// model's length comes back with the steps.
fn editor_sequence(rc: &mut RenderCoreHost, title: &str, body: &str) -> (Vec<Step>, Option<usize>) {
    let codes = |ds: Vec<module_host::rc::bindings::exports::site::module::types::Diagnostic>| {
        ds.into_iter().map(|d| d.code).collect::<Vec<_>>()
    };
    let src = common::entry("d0", "t.echo@0", title, body);
    let snapshot = common::snapshot(&[("_source/blog/d0.md", src.clone())]);
    let id = "d0".to_owned();
    let parts = vec![
        ("title".to_owned(), title.to_owned()),
        ("body".to_owned(), body.to_owned()),
    ];
    let mut out = Vec::new();
    let t = Instant::now();
    let load = match rc.load_snapshot(&snapshot) {
        Ok(r) => outcome::<()>(Ok(r.map_err(|ds| ds.into_iter().map(|d| d.code).collect()))),
        Err(t) => outcome::<()>(Err(t)),
    };
    out.push(("snapshot.load", load, t.elapsed().as_millis()));

    rc.start_top_level(MAX_DEADLINE_MS);
    let t = Instant::now();
    let r = rc.invoke(|b, s| {
        b.site_module_editor()
            .call_render_preview(s, &id)
            .map(|r| r.map_err(codes))
    });
    out.push(("render-preview", outcome(r), t.elapsed().as_millis()));

    rc.start_top_level(MAX_DEADLINE_MS);
    let t = Instant::now();
    let r = rc.invoke(|b, s| {
        b.site_module_editor()
            .call_parse_entry(s, &src)
            .map(|r| r.map_err(codes))
    });
    let model = match &r {
        Ok(Ok(json)) => {
            let v: serde_json::Value = serde_json::from_str(json).unwrap();
            Some(v["model"].to_string())
        }
        _ => None,
    };
    out.push(("parse-entry", outcome(r), t.elapsed().as_millis()));

    rc.start_top_level(MAX_DEADLINE_MS);
    let t = Instant::now();
    let r = rc.invoke(|b, s| {
        b.site_module_content()
            .call_annotated(s, &parts, None)
            .map(|r| r.map_err(codes))
    });
    out.push(("annotated", outcome(r), t.elapsed().as_millis()));

    rc.start_top_level(MAX_DEADLINE_MS);
    let t = Instant::now();
    let r = rc.invoke(|b, s| {
        b.site_module_content()
            .call_markdown(s, body, Profile::Block, None)
            .map(|r| r.map_err(codes))
    });
    out.push(("markdown", outcome(r), t.elapsed().as_millis()));

    if let Some(model) = &model {
        rc.start_top_level(MAX_DEADLINE_MS);
        let t = Instant::now();
        let r = rc.invoke(|b, s| {
            b.site_module_editor()
                .call_serialize_entry(s, model)
                .map(|r| r.map_err(codes))
        });
        out.push(("serialize-entry", outcome(r), t.elapsed().as_millis()));
    }
    (out, model.map(|m| m.len()))
}

/// How `call` must end on `pattern` at the cap: `ok`, except where the
/// canonical form is longer than the source and so over the cap (a blank
/// line after each heading or rule, padded table cells): `parse-entry` then
/// refuses, as the writer refuses any model that writes out over the cap
/// (04 M9; phase 08 proposal 1, `E-MODEL`).
///
/// `parse-entry` refuses a model over the model cap, 16 MiB, so
/// `serialize-entry` takes back every model it returns (RT4, DEC-24).
fn at_the_cap_expected(pattern: &str, call: &str) -> &'static str {
    match (pattern, call) {
        // 175,000 rows of two cells: over the table-cell cap, refused
        // unparsed; the site loads (DEC-24 follow-up).
        ("table rows", "snapshot.load") => "ok",
        ("table rows", _) => E_BUDGET,
        // Canonical forms over the source cap (RT4).
        ("headings" | "rules", "parse-entry") => "refused {\"E-MODEL\"}",
        _ => "ok",
    }
}

/// 04 M9, DEC-24: at the 1 MiB source cap, prose and every dense pattern
/// fit the 256 MiB memory budget through the editor's sequence of calls,
/// Save of the returned model included, on a fresh render-core instance
/// each: every call ends as [`at_the_cap_expected`], with no budget code
/// and no trap, and no returned model is over the model cap (RT4). Before
/// the model's hand-written decoders, Save of `a*`, code spans and hard
/// breaks exhausted memory in serde's derived decoding. At 4 MiB, 13
/// of the first 16 dense patterns exhausted memory at `snapshot.load`, in
/// pulldown-cmark's first pass or the per-line structures, even with a cap
/// of 100,000 elements in render-core's walk.
/// (Times are printed, not checked, so the calls run at the largest
/// deadline a manifest may set.)
#[test]
fn m9_entries_at_the_source_cap() {
    let engine = HostEngine::new().unwrap();
    let component = common::render_core_component(&engine);
    let mut failures = Vec::new();
    for (name, title, body) in at_the_cap() {
        let len = common::entry("d0", "t.echo@0", &title, &body).len();
        assert!(
            len <= MAX_SOURCE_BYTES,
            "{name} is {len} bytes, over the cap"
        );
        assert!(
            len > MAX_SOURCE_BYTES - 2048,
            "{name} is {len} bytes, not at the cap"
        );
        let mut rc = RenderCoreHost::new(&engine, &component).unwrap();
        let (steps, model_len) = editor_sequence(&mut rc, &title, &body);
        // RT4: Save accepts every model `parse-entry` returns.
        if model_len.is_some_and(|n| n > MAX_MODEL_BYTES) {
            failures.push(format!("{name}: parse-entry returned a model over the cap"));
        }
        for (call, r, ms) in steps {
            println!("{name:12} {call:15} {r:?} {ms:>6} ms {model_len:?}");
            let want = at_the_cap_expected(name, call);
            if r != Ok(want.to_owned()) {
                failures.push(format!("{name}: {call}: {r:?}, expected {want}"));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// 04 M9, DEC-24: dense markup over the cap is `E-BUDGET` before it is
/// parsed. `snapshot.load` keeps the site, the entry carrying the error,
/// and every call on the entry is `E-BUDGET`. At the old 4 MiB cap this
/// 2 MiB entry exhausted memory at `snapshot.load`.
#[test]
fn m9_dense_markup_over_the_cap_is_refused_unparsed() {
    let engine = HostEngine::new().unwrap();
    let component = common::render_core_component(&engine);
    let mut rc = RenderCoreHost::new(&engine, &component).unwrap();
    // A fixed 2 MiB, not a multiple of the cap, so the test fails with
    // the old 4 MiB cap.
    let body = "a*".repeat(1 << 20);
    assert!(body.len() > MAX_SOURCE_BYTES);
    let got: Vec<(&str, Result<String, String>)> = editor_sequence(&mut rc, "T", &body)
        .0
        .into_iter()
        .map(|(call, r, _)| (call, r))
        .collect();
    let want = |call| {
        let how = if call == "snapshot.load" {
            "ok"
        } else {
            E_BUDGET
        };
        (call, Ok(how.to_owned()))
    };
    assert_eq!(
        got,
        [
            "snapshot.load",
            "render-preview",
            "parse-entry",
            "annotated",
            "markdown"
        ]
        .map(want)
    );
}

/// 04 M9, DEC-24 (security review of DEC-24): the site index doesn't parse
/// the notes of an entry over the cap for media, at `snapshot.load` or at
/// `apply-delta`. This 2 MiB notes part of dense markup exhausted memory
/// when it was read.
#[test]
fn m9_dense_notes_over_the_cap_are_not_parsed() {
    let engine = HostEngine::new().unwrap();
    let component = common::render_core_component(&engine);
    let mut rc = RenderCoreHost::new(&engine, &component).unwrap();
    let notes = format!("::: notes\n[^a]: {}\n:::\n", "a*".repeat(1 << 20));
    let src = common::entry("d0", "t.echo@0", "T", "B") + &notes;
    assert!(src.len() > MAX_SOURCE_BYTES);
    let codes = |r: Result<Result<(), Vec<model::Diagnostic>>, _>| {
        outcome(r.map(|r| r.map_err(|ds| ds.into_iter().map(|d| d.code).collect())))
    };
    let load = rc.load_snapshot(&common::snapshot(&[("_source/blog/d0.md", src.clone())]));
    assert_eq!(codes(load), Ok("ok".to_owned()));
    let delta = serde_json::to_vec(&serde_json::json!({
        "version": 1,
        "ops": [{"op": "put-entry", "path": "_source/blog/d1.md",
                 "source": src.replace("\"d0\"", "\"d1\"")}]
    }))
    .unwrap();
    assert_eq!(codes(rc.apply_delta(&delta)), Ok("ok".to_owned()));
}

/// An entry of about `size` bytes: `n` nested annotations around dense
/// inline markup (`a*`), and their notes.
fn nested_annotations(n: usize, size: usize) -> String {
    let (body, notes) = nested_parts(n, size);
    common::entry("d0", "t.echo@0", "T", &body) + &format!("::: notes\n{notes}:::\n")
}

/// The body and the notes part of [`nested_annotations`].
fn nested_parts(n: usize, size: usize) -> (String, String) {
    let starts: String = (1..=n).map(|i| format!("[]{{ann-start=a{i}}}")).collect();
    let ends: String = (1..=n)
        .rev()
        .map(|i| format!("[]{{ann-end=a{i}}}"))
        .collect();
    // Canonical: notes apart by a blank line, none before the fence.
    let notes = (1..=n)
        .map(|i| format!("[^a{i}]: n"))
        .collect::<Vec<_>>()
        .join("\n\n")
        + "\n";
    let frame = common::entry("d0", "t.echo@0", "T", &format!("{starts}{ends}"))
        + &format!("::: notes\n{notes}:::\n");
    let room = size - frame.len();
    (format!("{starts}{}{ends}", "a*".repeat(room / 2)), notes)
}

/// 04 M9, DEC-24 and its follow-up: annotations overlapping dense markup.
/// Model items share the lists of IDs over them, so the model costs the
/// same however many annotations cover its items, and its JSON, which
/// writes each item's IDs out, is refused as over the model cap
/// (`E-MODEL`) before it is all written. Spec §3.2 gives every segment a
/// `data-ann` naming each annotation over it, so the article grows with
/// segments times annotations (about 40 MB at 8, gigabytes at 1,000):
/// render-core stops writing it at 01 §4.3's 16 MiB `main` cap, and
/// `render-preview` and `content.annotated` refuse it (`E-BUDGET`).
/// Before, 8 nested annotations around half a million items at the source
/// cap exhausted memory in `render-preview` and `parse-entry`. Every call
/// ends in a result, never a trap, and the site, loaded beforehand, still
/// answers. A quarter of the size, with 8 annotations, fits every call.
#[test]
fn m9_nested_annotations_over_dense_markup_at_the_cap() {
    let engine = HostEngine::new().unwrap();
    let component = common::render_core_component(&engine);
    let codes = |ds: Vec<module_host::rc::bindings::exports::site::module::types::Diagnostic>| {
        ds.into_iter().map(|d| d.code).collect::<Vec<_>>()
    };
    let cap = MAX_SOURCE_BYTES - 1024;
    let model = "refused {\"E-MODEL\"}";
    for (n, size, preview, parse) in [
        (8, cap / 4, "ok", "ok"),
        (4, cap, E_BUDGET, model),
        (8, cap, E_BUDGET, model),
        (32, cap, E_BUDGET, model),
        (1000, cap, E_BUDGET, model),
    ] {
        let src = nested_annotations(n, size);
        assert!(src.len() <= size && src.len() > size - 2048);
        let (body, notes) = nested_parts(n, size);
        let parts = vec![
            ("title".to_owned(), "T".to_owned()),
            ("body".to_owned(), body),
            ("notes".to_owned(), notes),
        ];
        let small = common::entry("d1", "t.echo@0", "Small", "B");
        let snapshot = common::snapshot(&[
            ("_source/blog/d0.md", src.clone()),
            ("_source/blog/d1.md", small),
        ]);
        let mut rc = RenderCoreHost::new(&engine, &component).unwrap();
        assert!(matches!(rc.load_snapshot(&snapshot), Ok(Ok(()))));
        let preview_of = |rc: &mut RenderCoreHost, id: &str| {
            rc.start_top_level(MAX_DEADLINE_MS);
            let id = id.to_owned();
            outcome(rc.invoke(|b, s| {
                b.site_module_editor()
                    .call_render_preview(s, &id)
                    .map(|r| r.map_err(codes))
            }))
        };
        let t = Instant::now();
        let previewed = preview_of(&mut rc, "d0");
        let preview_ms = t.elapsed().as_millis();
        rc.start_top_level(MAX_DEADLINE_MS);
        let t = Instant::now();
        let parsed = outcome(rc.invoke(|b, s| {
            b.site_module_editor()
                .call_parse_entry(s, &src)
                .map(|r| r.map_err(codes))
        }));
        let parse_ms = t.elapsed().as_millis();
        rc.start_top_level(MAX_DEADLINE_MS);
        let t = Instant::now();
        let annotated = outcome(rc.invoke(|b, s| {
            b.site_module_content()
                .call_annotated(s, &parts, None)
                .map(|r| r.map_err(codes))
        }));
        println!(
            "{n:5} annotations, {size:7} bytes: render-preview {previewed:?} {preview_ms} ms, \
             parse-entry {parsed:?} {parse_ms} ms, annotated {annotated:?} {} ms",
            t.elapsed().as_millis()
        );
        assert_eq!(previewed, Ok(preview.to_owned()), "{n} annotations");
        assert_eq!(parsed, Ok(parse.to_owned()), "{n} annotations");
        assert_eq!(annotated, Ok(preview.to_owned()), "{n} annotations");
        // Contained: no trap, and the site still answers.
        assert!(!rc.lost());
        assert_eq!(preview_of(&mut rc, "d1"), Ok("ok".to_owned()), "{n}");
    }
}

/// 04 M9, DEC-24: annotated dense entries whose model is just under the
/// model cap go through `parse-entry` and Save. Every item carries the IDs
/// over it, so its lists must be trimmed as they are read (security review
/// of DEC-24, second pass). Save reads each item's lists afresh, not
/// shared, so many nested annotations with short IDs cost it the most
/// memory per byte of model (security review of the shared lists). With
/// more than one annotation the entry isn't canonical (its end markers are
/// in reverse order), so Save rewrites it, and what it writes must read
/// back canonical.
#[test]
fn m9_an_annotated_dense_entry_saves() {
    let engine = HostEngine::new().unwrap();
    let component = common::render_core_component(&engine);
    for (n, size) in [(1, 860 * 1024), (8, 440 * 1024), (32, 140 * 1024)] {
        let mut rc = RenderCoreHost::new(&engine, &component).unwrap();
        let src = nested_annotations(n, size);
        let snapshot = common::snapshot(&[("_source/blog/d0.md", src.clone())]);
        assert!(matches!(rc.load_snapshot(&snapshot), Ok(Ok(()))));
        let parse = |rc: &mut RenderCoreHost, src: &str| {
            rc.start_top_level(MAX_DEADLINE_MS);
            let parsed = rc.invoke(|b, s| b.site_module_editor().call_parse_entry(s, src));
            let Ok(Ok(json)) = parsed else {
                panic!("{n}: parse-entry: {:?}", parsed.map(|r| r.map(|_| ())));
            };
            serde_json::from_str::<serde_json::Value>(&json).unwrap()
        };
        let model = parse(&mut rc, &src)["model"].to_string();
        assert!(
            model.len() > 12 << 20 && model.len() <= MAX_MODEL_BYTES,
            "{n}: model of {} bytes",
            model.len()
        );
        rc.start_top_level(MAX_DEADLINE_MS);
        let t = Instant::now();
        let saved = rc.invoke(|b, s| b.site_module_editor().call_serialize_entry(s, &model));
        println!(
            "{n:2} annotations: Save of a {} byte model {} ms",
            model.len(),
            t.elapsed().as_millis()
        );
        let Ok(Ok(written)) = saved else {
            panic!("{n}: serialize-entry: {:?}", saved.map(|r| r.map(|_| ())));
        };
        if n == 1 {
            assert_eq!(written, src);
        } else {
            let again = parse(&mut rc, &written);
            assert_eq!(again["diagnostics"], serde_json::json!([]), "{n}");
        }
    }
}

/// A table of `cols` columns whose header and delimiter rows are followed
/// by `rows` lines without pipes: pulldown-cmark takes each as a row and
/// pads it to `cols` cells (at most 2^18 padded cells per table).
fn padded_table(cols: usize, rows: usize) -> String {
    format!(
        "|{}\n|{}\n{}\n",
        "a|".repeat(cols),
        "-|".repeat(cols),
        "x\n".repeat(rows)
    )
}

/// A one-column table of `lines` lines in all, header and delimiter
/// included: one cell per line, without padding.
fn one_column_table(lines: usize) -> String {
    format!("|h|\n|-|\n{}\n", "x\n".repeat(lines - 2))
}

/// How a step ended, briefly: its result, or the code of its trap.
fn brief(steps: &[Step]) -> Vec<(&'static str, String)> {
    steps
        .iter()
        .map(|(call, r, _)| {
            let r = match r {
                Ok(x) => x.clone(),
                Err(e) => e.split(':').next().unwrap_or_default().to_owned(),
            };
            (*call, r)
        })
        .collect()
}

/// 04 M9, DEC-24 follow-up: a table's cells are its columns times its
/// rows, not bounded by its bytes. pulldown-cmark pads each short row to
/// the header's columns, up to 2^18 empty cells per table, and takes lines
/// without pipes as rows, and render-core spends a few hundred bytes per
/// cell. Before the table-cell cap, six padded tables (49 KiB, 1.6 million
/// cells) exhausted memory at `snapshot.load`, so the site couldn't load,
/// and a one-column table of `x` lines to the source cap (524,000 cells)
/// exhausted it in `render-preview`. Now both are refused unparsed
/// (`E-BUDGET`) and the site loads. At the cap, 2^18 cells, padded or not,
/// followed by dense Markdown to the source cap, end every call in a
/// result.
#[test]
fn m9_tables_by_their_cells() {
    let engine = HostEngine::new().unwrap();
    let component = common::render_core_component(&engine);
    let sequence = |body: &str| {
        let mut rc = RenderCoreHost::new(&engine, &component).unwrap();
        let t = Instant::now();
        let (steps, _) = editor_sequence(&mut rc, "T", body);
        let steps = brief(&steps);
        println!(
            "{} KiB, {} ms: {steps:?}",
            body.len() / 1024,
            t.elapsed().as_millis()
        );
        steps
    };
    let model = "refused {\"E-MODEL\"}";
    let six = padded_table(64, 4095).repeat(6);
    assert!(six.len() < 50 * 1024);
    let refused = [
        ("snapshot.load", "ok".to_owned()),
        ("render-preview", E_BUDGET.to_owned()),
        ("parse-entry", E_BUDGET.to_owned()),
        ("annotated", E_BUDGET.to_owned()),
        ("markdown", E_BUDGET.to_owned()),
    ];
    assert_eq!(sequence(&six), refused);
    let lines = (MAX_SOURCE_BYTES - 1024) / 2;
    assert_eq!(sequence(&one_column_table(lines)), refused);
    let fillers = [
        "An ordinary paragraph of prose, with *some* emphasis, a `code span` \
         and [a link](https://example.org/page) in it.\n\n",
        "a*",
        "- a\n",
        "> a\n\n",
        "$x$ ",
    ];
    for table in [padded_table(64, 4094), one_column_table(1 << 18)] {
        for unit in fillers {
            let room = MAX_SOURCE_BYTES - 1024 - table.len();
            let body = table.clone() + &unit.repeat(room / unit.len());
            let steps = sequence(&body);
            assert_eq!(steps[0], ("snapshot.load", "ok".to_owned()), "{unit:?}");
            assert!(
                steps.iter().all(|(_, r)| r != E_BUDGET_MEMORY),
                "{unit:?}: {steps:?}"
            );
            assert!(
                steps.iter().any(|(c, r)| *c == "parse-entry" && r == model),
                "at the cap, not refused: {unit:?}: {steps:?}"
            );
        }
    }
}
