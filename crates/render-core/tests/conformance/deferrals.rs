//! What the conformance runner may not yet require (phase 08 decision A).
//!
//! - [`DEFERRED_KEYS`]: expectation keys a later phase implements. They are
//!   skipped on every case and reported. Only these five keys may be here
//!   (phase 08 task 9).
//! - [`DEFERRED_CASES`]: single checks, `(case, key)`, that wait for a later
//!   phase. A deferred check must still **fail**: when it passes, the run
//!   fails with "remove the deferral", so the table only shrinks. Phase 10
//!   removes its rows and phase 11 empties the table. A row that names no
//!   check the runner makes also fails the run.
//!
//! The keys of a check: `errors` (invalid cases), `valid`, `warnings`, every
//! expectation key (`numbers`, `markers`, `focus`, `segments`,
//! `notes_html`, `notes_order`, `meta`, `anchors`, `html_has`,
//! `html_lacks`, `cite_groups`), and the automatic checks: `an12` (the
//! segment self-check, spec §3.1), `annotated` (`content.annotated` agrees
//! with `render-preview`), `rt` (RT2 and RT3, spec §4.7), `canonical` (the
//! canonical form matches the case) and, for model cases, `model` and
//! `serialize` (spec §5.4).

/// One deferred check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Deferral {
    /// The case's file name without `.case`.
    pub case: &'static str,
    /// The check's key.
    pub key: &'static str,
    /// The phase that makes it pass.
    pub phase: u8,
    /// Why it can't pass yet.
    pub reason: &'static str,
}

/// Expectation keys later phases implement: key, phase, reason.
pub const DEFERRED_KEYS: &[(&str, u8, &str)] = &[
    ("cites", 10, "citation b-numbers (B5)"),
    ("citation_list", 10, "the citation list (B5)"),
    ("bibliography", 10, "the bibliography (B4)"),
    ("excerpts", 10, "excerpt attribution and media (EX1-EX6)"),
    ("fragments", 11, "the fragment profile (TR5)"),
];

const REF_EX: &str = "references and excerpts validation (E-REF-*, E-EX-*, W-*-UNUSED)";
const MARKUP: &str = "excerpt markup (render gives E-UNIMPLEMENTED until then)";
const EX_SOURCE: &str = "an excerpt's source is used (W-REF-UNUSED), once excerpts are read";
const GROUPS: &str = "adjacent-citation groups (N-CITE-GROUP, DEC-15) in the model: a Chicago group shows no \
     segment in HTML without annotations";

const fn d(case: &'static str, key: &'static str, reason: &'static str) -> Deferral {
    Deferral {
        case,
        key,
        phase: 10,
        reason,
    }
}

/// Checks that wait for phase 10 (phase 08 decision A).
pub const DEFERRED_CASES: &[Deferral] = &[
    // Invalid cases whose errors come from the references and excerpts parts.
    d("e41_excerpt_missing", "errors", REF_EX),
    d("e42_excerpt_media_unchosen", "errors", REF_EX),
    d("e43_excerpt_unsafe_html", "errors", REF_EX),
    d("e44_excerpt_ref_missing", "errors", REF_EX),
    d("e45_excerpt_missing_field", "errors", REF_EX),
    // Unused-source warnings. An excerpt's source counts as used once the
    // excerpts part is read (W-REF-UNUSED, spec §7.4).
    d("v36_excerpt", "warnings", EX_SOURCE),
    d("v37_excerpt_unused_warning", "warnings", REF_EX),
    d("v39_worked_example_3", "warnings", EX_SOURCE),
    // Bodies with excerpt atoms: every view of the rendered HTML, and the
    // automatic checks that render.
    d("v36_excerpt", "html_has", MARKUP),
    d("v36_excerpt", "html_lacks", MARKUP),
    d("v36_excerpt", "an12", MARKUP),
    d("v36_excerpt", "annotated", MARKUP),
    d("v36_excerpt", "rt", MARKUP),
    d("v39_worked_example_3", "markers", MARKUP),
    d("v39_worked_example_3", "focus", MARKUP),
    d("v39_worked_example_3", "meta", MARKUP),
    d("v39_worked_example_3", "an12", MARKUP),
    d("v39_worked_example_3", "annotated", MARKUP),
    d("v39_worked_example_3", "rt", MARKUP),
    d("v41_chicago_adjacent_unchanged", "cite_groups", GROUPS),
];

/// The deferral of one check, if any.
pub fn deferred(case: &str, key: &str) -> Option<&'static Deferral> {
    DEFERRED_CASES
        .iter()
        .find(|d| d.case == case && d.key == key)
}

/// The phase and reason of a deferred expectation key, if it is one.
pub fn deferred_key(key: &str) -> Option<(u8, &'static str)> {
    DEFERRED_KEYS
        .iter()
        .find(|(k, _, _)| *k == key)
        .map(|(_, phase, why)| (*phase, *why))
}
