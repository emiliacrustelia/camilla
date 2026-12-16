//! What the conformance runner may not yet require (phase 08 decision A).
//!
//! - [`DEFERRED_KEYS`]: expectation keys a later phase implements. They are
//!   skipped on every case and reported. Only keys of phase 08 task 9's
//!   five (`cites`, `citation_list`, `bibliography`, `excerpts`,
//!   `fragments`) could be here; phase 10 removed four and phase 11
//!   `fragments`, so it is empty and stays so.
//! - [`DEFERRED_CASES`]: single checks, `(case, key)`, that wait for a later
//!   phase. A deferred check must still **fail**: when it passes, the run
//!   fails with "remove the deferral", so the table only shrinks. Phase 10
//!   emptied it. A row that names no check the runner makes also fails
//!   the run.
//!
//! The keys of a check: `errors` (invalid cases), `valid`, `warnings`, every
//! expectation key (`numbers`, `markers`, `focus`, `segments`,
//! `notes_html`, `notes_order`, `meta`, `anchors`, `html_has`,
//! `html_lacks`, `cites`, `citation_list`, `bibliography`, `cite_groups`,
//! `excerpts`, `fragments`), and the automatic checks: `an12` (the segment self-check,
//! spec §3.1), `annotated` (`content.annotated` agrees with
//! `render-preview`), `rt` (RT2 and RT3, spec §4.7), `canonical` (the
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

/// Expectation keys later phases implement: key, phase, reason. Phase 11
/// emptied it (its acceptance criterion).
pub const DEFERRED_KEYS: &[(&str, u8, &str)] = &[];

/// Checks that wait for a later phase (phase 08 decision A). Phase 10
/// emptied it.
pub const DEFERRED_CASES: &[Deferral] = &[];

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
