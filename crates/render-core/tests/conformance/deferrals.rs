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
const MARKUP: &str = "citation and excerpt markup (render gives E-UNIMPLEMENTED until then)";
const EX_SOURCE: &str = "an excerpt's source is used (W-REF-UNUSED), once excerpts are read";
const GROUPS: &str = "adjacent-citation groups (N-CITE-GROUP, DEC-15)";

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
    // Bodies with citation or excerpt atoms: every view of the rendered
    // HTML, and the automatic checks that render.
    d("v32_citations_chicago", "markers", MARKUP),
    d("v32_citations_chicago", "focus", MARKUP),
    d("v32_citations_chicago", "html_has", MARKUP),
    d("v32_citations_chicago", "an12", MARKUP),
    d("v32_citations_chicago", "annotated", MARKUP),
    d("v32_citations_chicago", "rt", MARKUP),
    d("v33_citation_locator_normalized", "an12", MARKUP),
    d("v33_citation_locator_normalized", "annotated", MARKUP),
    d("v33_citation_locator_normalized", "rt", MARKUP),
    d("v34_citations_apa", "html_has", MARKUP),
    d("v34_citations_apa", "html_lacks", MARKUP),
    d("v34_citations_apa", "an12", MARKUP),
    d("v34_citations_apa", "annotated", MARKUP),
    d("v34_citations_apa", "rt", MARKUP),
    d("v35_unused_reference_warning", "an12", MARKUP),
    d("v35_unused_reference_warning", "annotated", MARKUP),
    d("v35_unused_reference_warning", "rt", MARKUP),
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
    d("v40_apa_adjacent_merge", "cite_groups", GROUPS),
    d("v40_apa_adjacent_merge", "segments", MARKUP),
    d("v40_apa_adjacent_merge", "html_has", MARKUP),
    d("v40_apa_adjacent_merge", "an12", MARKUP),
    d("v40_apa_adjacent_merge", "annotated", MARKUP),
    d("v40_apa_adjacent_merge", "rt", MARKUP),
    d("v41_chicago_adjacent_unchanged", "cite_groups", GROUPS),
    d("v41_chicago_adjacent_unchanged", "html_has", MARKUP),
    d("v41_chicago_adjacent_unchanged", "html_lacks", MARKUP),
    d("v41_chicago_adjacent_unchanged", "an12", MARKUP),
    d("v41_chicago_adjacent_unchanged", "annotated", MARKUP),
    d("v41_chicago_adjacent_unchanged", "rt", MARKUP),
    d("v42_apa_no_merge_across_boundaries", "cite_groups", GROUPS),
    d("v42_apa_no_merge_across_boundaries", "focus", MARKUP),
    d("v42_apa_no_merge_across_boundaries", "html_has", MARKUP),
    d("v42_apa_no_merge_across_boundaries", "an12", MARKUP),
    d("v42_apa_no_merge_across_boundaries", "annotated", MARKUP),
    d("v42_apa_no_merge_across_boundaries", "rt", MARKUP),
    d("v43_apa_group_three_annotated", "cite_groups", GROUPS),
    d("v43_apa_group_three_annotated", "markers", MARKUP),
    d("v43_apa_group_three_annotated", "focus", MARKUP),
    d("v43_apa_group_three_annotated", "html_has", MARKUP),
    d("v43_apa_group_three_annotated", "an12", MARKUP),
    d("v43_apa_group_three_annotated", "annotated", MARKUP),
    d("v43_apa_group_three_annotated", "rt", MARKUP),
    // The reference-text ids `reftext-KEY` (DEC-23, spec §7.3).
    d("v45_reference_text_ids_distinct", "html_has", MARKUP),
    d("v45_reference_text_ids_distinct", "html_lacks", MARKUP),
    d("v45_reference_text_ids_distinct", "an12", MARKUP),
    d("v45_reference_text_ids_distinct", "annotated", MARKUP),
    d("v45_reference_text_ids_distinct", "rt", MARKUP),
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
