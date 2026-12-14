//! Judging a run (phase 08 decision A) and printing it like `annref.py
//! test`: one line per case, the coverage matrix (spec §5.6) and
//! `N/94 cases pass`.

use std::collections::{BTreeMap, BTreeSet};

use super::deferrals::{self, DEFERRED_CASES};
use super::{Outcome, Report};

/// The requirement IDs the suite covers (`annref.py` `REQS`; AN6 is the
/// suite itself and AN19 is browser-only).
pub const REQS: [&str; 31] = [
    "AN1", "AN2", "AN3", "AN4", "AN5", "AN7", "AN8", "AN9", "AN10", "AN11", "AN12", "AN13", "AN14",
    "AN15", "AN16", "AN17", "AN18", "AN20", "TR4", "TR5", "TR6", "B1", "B4", "B5", "B6", "EX1",
    "EX2", "EX3", "EX4", "EX6", "A7",
];

/// The validation and derivation rules (`annref.py` `RULES`).
pub const RULES: [&str; 42] = [
    "E-ENV",
    "E-LEX",
    "E-UNMATCHED-START",
    "E-UNMATCHED-END",
    "E-END-BEFORE-START",
    "E-DUP-ID",
    "E-CROSS-PART",
    "E-MATH",
    "E-CODE",
    "E-ATOM",
    "E-EMPTY",
    "E-NOTE-MISSING",
    "E-NOTE-ORPHAN",
    "E-NOTE-DUP",
    "E-NOTE-SYNTAX",
    "E-NOTE-MARKER",
    "E-NOTE-CONTENT",
    "E-DISCONTIGUOUS",
    "W-NONCANON",
    "W-NOTE-EMPTY",
    "N-ORDER",
    "N-TIE",
    "N-MARKER",
    "N-ESC",
    "N-ENV-ESC",
    "N-CANON",
    "N-META",
    "E-ANCHOR-BLOCK",
    "E-EMBED-INLINE",
    "E-EMBED-SYNTAX",
    "E-EMBED-PART",
    "E-REF-MISSING",
    "E-REF-SYNTAX",
    "E-EX-MISSING",
    "E-EX-SYNTAX",
    "E-EX-MEDIA",
    "E-EX-UNSAFE",
    "E-HEADER-TYPE",
    "W-REF-UNUSED",
    "W-EX-UNUSED",
    "N-CITE",
    "N-CITE-GROUP",
];

/// A case's standing after the deferrals are applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Every check holds.
    Pass,
    /// Every check holds except deferred ones, which still fail.
    Deferred,
    /// A check fails, or a deferred one passes.
    Fail,
}

/// A judged run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Evaluation {
    /// Every problem, one line each: `case key: message`.
    pub problems: Vec<String>,
    /// Each case's status, in case order.
    pub status: Vec<(String, Status)>,
    /// The printable report (case lines, coverage matrix, summary).
    pub text: String,
}

/// Applies the deferral tables to a run and prints it.
pub fn evaluate(report: &Report) -> Evaluation {
    let mut problems = Vec::new();
    let mut status = Vec::new();
    let mut text = String::new();
    let mut used = BTreeSet::new();
    for case in &report.cases {
        let mut fails = Vec::new();
        let mut deferred = Vec::new();
        let mut skipped = Vec::new();
        for check in &case.checks {
            let deferral = deferrals::deferred(&case.name, &check.key);
            if deferral.is_some() {
                used.insert((case.name.as_str(), check.key.as_str()));
            }
            match (&check.outcome, deferral) {
                (Outcome::Skipped(phase), _) => {
                    skipped.push(format!("{} (phase {phase})", check.key))
                }
                (Outcome::Pass, Some(d)) => fails.push(format!(
                    "{}: passes now; remove the deferral (phase {}: {})",
                    check.key, d.phase, d.reason
                )),
                (Outcome::Fail(_), Some(d)) => {
                    deferred.push(format!("{} (phase {})", d.key, d.phase))
                }
                (Outcome::Pass, None) => {}
                (Outcome::Fail(m), None) => fails.push(format!("{}: {m}", check.key)),
            }
        }
        let s = if !fails.is_empty() {
            Status::Fail
        } else if deferred.is_empty() {
            Status::Pass
        } else {
            Status::Deferred
        };
        match s {
            Status::Pass => text.push_str(&format!("pass  {}", case.name)),
            Status::Deferred => {
                text.push_str(&format!("defer {} [{}]", case.name, deferred.join(", ")))
            }
            Status::Fail => text.push_str(&format!("FAIL  {}", case.name)),
        }
        if !skipped.is_empty() {
            text.push_str(&format!(" (skipped: {})", skipped.join(", ")));
        }
        text.push('\n');
        for f in &fails {
            text.push_str(&format!("      {}\n", f.replace('\n', "\n      ")));
            problems.push(format!("{} {f}", case.name));
        }
        status.push((case.name.clone(), s));
    }
    for d in DEFERRED_CASES {
        if !used.contains(&(d.case, d.key)) {
            let p = format!(
                "{} {}: the deferral names no check the runner makes; remove it",
                d.case, d.key
            );
            text.push_str(&format!("STALE {p}\n"));
            problems.push(p);
        }
    }
    text.push('\n');
    text.push_str(&matrix(report, &status));
    text.push('\n');
    let n = status.len();
    let passed = status.iter().filter(|(_, s)| *s == Status::Pass).count();
    let deferred = status
        .iter()
        .filter(|(_, s)| *s == Status::Deferred)
        .count();
    let failed = n - passed - deferred;
    text.push_str(&format!(
        "{passed}/{n} cases pass, {deferred} deferred, {failed} failing ({})\n",
        report.backend
    ));
    Evaluation {
        problems,
        status,
        text,
    }
}

/// The coverage matrix (spec §5.6), from the cases' `covers` headers. An ID
/// whose cases are all deferred or failing is marked.
fn matrix(report: &Report, status: &[(String, Status)]) -> String {
    let mut cover: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for case in &report.cases {
        for id in &case.covers {
            cover
                .entry(id.as_str())
                .or_default()
                .push(case.name.as_str());
        }
    }
    let of: BTreeMap<&str, Status> = status.iter().map(|(n, s)| (n.as_str(), *s)).collect();
    let missing: Vec<&str> = REQS
        .iter()
        .chain(RULES.iter())
        .copied()
        .filter(|id| !cover.contains_key(id))
        .collect();
    let mut out = format!(
        "Coverage: {} requirement IDs, {} rules; uncovered: {}\n",
        REQS.len(),
        RULES.len(),
        if missing.is_empty() {
            "none".to_owned()
        } else {
            missing.join(", ")
        }
    );
    for id in REQS.iter().chain(RULES.iter()) {
        let cases = cover.get(id).cloned().unwrap_or_default();
        let shown = if cases.is_empty() {
            "-".to_owned()
        } else {
            cases.join(" ")
        };
        let all =
            |want: Status| !cases.is_empty() && cases.iter().all(|c| of.get(c) == Some(&want));
        let mark = if all(Status::Deferred) {
            "   [all deferred]"
        } else if cases.iter().all(|c| of.get(c) != Some(&Status::Pass)) && !cases.is_empty() {
            "   [none passes]"
        } else {
            ""
        };
        out.push_str(&format!("  {id:<20} {shown}{mark}\n"));
    }
    out.push_str(&format!(
        "  {:<20} browser_check.mjs only (narrow-screen scroll)\n",
        "AN19"
    ));
    out.push_str(&format!(
        "  {:<20} + browser_check.mjs (notice shown and article hidden only without JS)\n",
        "AN20"
    ));
    out
}
