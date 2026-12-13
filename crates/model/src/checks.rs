//! The responsive-check criteria (02 §4.3, DEC-12, P5, P7) and the standard
//! slot names (01 §3.2, 05 B24), as used by manifest validation (D8).

/// One row of 02 §4.3's number ↔ id table (05 B12).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Criterion {
    /// The criterion's number, 1–16.
    pub number: u8,
    /// The id manifests, check plans and reports use.
    pub id: &'static str,
    /// Hard-coded in the harness; no waiver may name it (P5e).
    pub non_waivable: bool,
}

const fn criterion(number: u8, id: &'static str) -> Criterion {
    Criterion {
        number,
        id,
        non_waivable: false,
    }
}

const fn non_waivable(number: u8, id: &'static str) -> Criterion {
    Criterion {
        number,
        id,
        non_waivable: true,
    }
}

/// All 16 criteria of 02 §4.3, in number order. 1–12 are the baseline;
/// 13–16 are `core.blog`'s probes (D8). Added check ids may reuse none of
/// these ids (D8).
pub const CRITERIA: [Criterion; 16] = [
    criterion(1, "layout-shift"),
    non_waivable(2, "blank-screen"),
    criterion(3, "overlap"),
    criterion(4, "horizontal-overflow"),
    criterion(5, "clipped-content"),
    criterion(6, "small-text"),
    criterion(7, "tap-targets"),
    criterion(8, "media-size"),
    criterion(9, "resize-rotation"),
    criterion(10, "hidden-under-fixed"),
    criterion(11, "jank"),
    non_waivable(12, "broken-resources"),
    criterion(13, "blog-wide-math"),
    criterion(14, "blog-margin-notes"),
    criterion(15, "blog-focus-shift"),
    criterion(16, "blog-render-complete"),
];

/// How many of [`CRITERIA`] are the site-wide baseline (D8).
pub const BASELINE_COUNT: usize = 12;

/// The site-wide baseline, criteria 1–12, which runs on every page by
/// default (P5a, D8). A waiver may name these or any check added in the
/// module's chain.
pub const BASELINE: &[Criterion] = CRITERIA.as_slice().split_at(BASELINE_COUNT).0;

/// The ids no waiver may name: `blank-screen` and `broken-resources` (P5e).
pub const NON_WAIVABLE: [&str; 2] = ["blank-screen", "broken-resources"];

/// The criterion with this id.
pub fn criterion_by_id(id: &str) -> Option<&'static Criterion> {
    CRITERIA.iter().find(|c| c.id == id)
}

/// Whether `id` is one of the 16 criterion ids.
pub fn is_criterion_id(id: &str) -> bool {
    criterion_by_id(id).is_some()
}

/// Whether `id` is a baseline criterion (1–12).
pub fn is_baseline_id(id: &str) -> bool {
    BASELINE.iter().any(|c| c.id == id)
}

/// Whether no waiver may name `id` (P5e).
pub fn is_non_waivable(id: &str) -> bool {
    NON_WAIVABLE.contains(&id)
}

/// The standard slots, "once and for all" (01 §3.2 step 2, 05 B24, A5).
/// Modules may add inner slots, but never under these names.
pub const STANDARD_SLOTS: [&str; 4] = ["head-links", "header", "after-entry", "footer"];

/// Whether `slot` is a standard slot.
pub fn is_standard_slot(slot: &str) -> bool {
    STANDARD_SLOTS.contains(&slot)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn p5_criteria_numbered_in_order() {
        for (i, c) in CRITERIA.iter().enumerate() {
            assert_eq!(usize::from(c.number), i + 1, "{c:?}");
        }
        assert_eq!(BASELINE.len(), 12);
        assert_eq!(BASELINE.last().map(|c| c.id), Some("broken-resources"));
    }

    #[test]
    fn p5e_non_waivable_are_2_and_12() {
        let flagged: Vec<u8> = CRITERIA
            .iter()
            .filter(|c| c.non_waivable)
            .map(|c| c.number)
            .collect();
        assert_eq!(flagged, [2, 12]);
        for id in NON_WAIVABLE {
            assert!(criterion_by_id(id).is_some_and(|c| c.non_waivable), "{id}");
        }
    }

    #[test]
    fn d8_blog_probes_not_baseline() {
        for id in [
            "blog-wide-math",
            "blog-margin-notes",
            "blog-focus-shift",
            "blog-render-complete",
        ] {
            assert!(is_criterion_id(id) && !is_baseline_id(id), "{id}");
        }
        assert!(is_baseline_id("overlap"));
        assert!(!is_criterion_id("recipe-steps-visible"));
    }
}
