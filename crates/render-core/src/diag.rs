//! Diagnostics (01 §3.1 row "Diagnostics"; DEC-20 D2; AN6, SEC5): the one
//! type from `model`, with origin attribution.
//!
//! render-core's own diagnostics carry [`Origin::RenderCore`]. A module
//! reports through the `diagnostics` import during a call that the host
//! brackets with `enter-call`/`exit-call` (01 §3.5, §4.4): the report is
//! recorded with [`Origin::Module`] of the innermost caller. A report whose
//! `E-`/`W-` prefix disagrees with its severity, or one made outside any
//! call, is refused: it is dropped and replaced by an `E-MODULE-DIAGNOSTIC`
//! error that names the module (DEC-20 D2).

use model::{ByteRange, Diagnostic, EntryId, ModuleId, Origin};

use crate::Caller;

/// A module diagnostic was refused (DEC-20 D2).
pub const E_MODULE_DIAGNOSTIC: &str = "E-MODULE-DIAGNOSTIC";

/// A snapshot or delta can't be loaded (01 §3.5 `snapshot`).
pub const E_SNAPSHOT: &str = "E-SNAPSHOT";

/// Two entries share one `id` (DEC-20 D7: the first by path order is kept).
pub const E_ENTRY_ID_DUP: &str = "E-ENTRY-ID-DUP";

/// The site config, the module lock or a manifest doesn't parse.
pub const E_SITE_FILE: &str = "E-SITE-FILE";

/// A byte range from `usize` offsets; `None` only past 4 GiB.
pub(crate) fn byte_range(start: usize, end: usize) -> Option<ByteRange> {
    let s = u32::try_from(start).ok()?;
    let e = u32::try_from(end.max(start)).ok()?;
    ByteRange::new(s, e).ok()
}

/// An error that render-core reports.
pub(crate) fn rc_error(code: &str, message: impl Into<String>) -> Diagnostic {
    Diagnostic::error(code, message).with_origin(Origin::RenderCore)
}

/// The most refusals for reports outside any call that are kept until the
/// next `snapshot.load` (a host bug can't grow render-core's memory without
/// bound; 04 M9).
pub const MAX_STRAY_REPORTS: usize = 100;

/// The most diagnostics one module call keeps; the rest are counted and
/// replaced by one `E-MODULE-DIAGNOSTIC` at `exit-call` (DEC-20 D2; phase 07
/// decision C). Both hosts get the same budget because it lives here.
pub const MAX_REPORTS_PER_CALL: usize = 100;

/// One open call: who is calling and what it reported.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Frame {
    caller: Caller,
    reported: Vec<Diagnostic>,
    /// The module's reports kept (refusals included), and those past
    /// [`MAX_REPORTS_PER_CALL`].
    reports: usize,
    dropped: usize,
    /// render-core's own notes kept, and the code and count of those past
    /// [`MAX_REPORTS_PER_CALL`]: counted apart from the module's reports,
    /// so neither crowds out or is blamed for the other.
    notes: usize,
    notes_dropped: Option<(String, usize)>,
}

/// The host's call stack, as render-core sees it (01 §3.5 `snapshot`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct CallStack {
    frames: Vec<Frame>,
    /// Refusals for reports made outside any call (and `exit-call` without
    /// a call); returned by [`crate::RenderCore::diagnostics`].
    stray: Vec<Diagnostic>,
}

impl CallStack {
    pub(crate) fn enter(&mut self, caller: Caller) {
        self.frames.push(Frame {
            caller,
            reported: Vec::new(),
            reports: 0,
            dropped: 0,
            notes: 0,
            notes_dropped: None,
        });
    }

    /// Whether no call is open: a call starting now is a top-level call.
    pub(crate) fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    pub(crate) fn exit(&mut self) -> Vec<Diagnostic> {
        match self.frames.pop() {
            Some(mut frame) => {
                if frame.dropped > 0 {
                    let mut over = rc_error(
                        E_MODULE_DIAGNOSTIC,
                        format!(
                            "module {} reported {} more diagnostics in this call than the \
                             {MAX_REPORTS_PER_CALL} allowed; they were dropped",
                            shown_code(&frame.caller.module_id),
                            frame.dropped
                        ),
                    );
                    over.entry = instance(&frame.caller);
                    frame.reported.push(over);
                }
                if let Some((code, n)) = frame.notes_dropped {
                    let mut over = Diagnostic::warning(
                        code.clone(),
                        format!(
                            "{n} more {code} diagnostics in this call than the \
                             {MAX_REPORTS_PER_CALL} kept were dropped"
                        ),
                    )
                    .with_origin(Origin::RenderCore);
                    over.entry = instance(&frame.caller);
                    frame.reported.push(over);
                }
                frame.reported
            }
            None => vec![rc_error(
                E_MODULE_DIAGNOSTIC,
                "exit-call without a matching enter-call",
            )],
        }
    }

    pub(crate) fn stray(&self) -> &[Diagnostic] {
        &self.stray
    }

    /// Forgets every open call and stray refusal (`snapshot.load`). A host
    /// that skipped `exit-call` after a module trap can't leave a stale
    /// frame that absorbs later reports (security review finding 4).
    pub(crate) fn reset(&mut self) {
        self.frames.clear();
        self.stray.clear();
    }

    /// The innermost call's caller, if a call is open.
    pub(crate) fn caller(&self) -> Option<&Caller> {
        self.frames.last().map(|f| &f.caller)
    }

    /// Records render-core's own diagnostic in the innermost call, with the
    /// caller's instance as its entry unless it names one (phase 11
    /// decision B: `W-TX-MISSING`). At most [`MAX_REPORTS_PER_CALL`] are
    /// kept, apart from the module's reports; the rest become one summary
    /// of the same code at `exit-call`. Outside any call it is dropped: the
    /// caller has the markup that says it.
    pub(crate) fn note(&mut self, diagnostic: Diagnostic) {
        let Some(frame) = self.frames.last_mut() else {
            return;
        };
        if frame.notes >= MAX_REPORTS_PER_CALL {
            let (_, n) = frame
                .notes_dropped
                .get_or_insert_with(|| (diagnostic.code.clone(), 0));
            *n += 1;
            return;
        }
        frame.notes += 1;
        let mut d = diagnostic.with_origin(Origin::RenderCore);
        if d.entry.is_none() {
            d.entry = instance(&frame.caller);
        }
        frame.reported.push(d);
    }

    /// Records a module's report in the innermost call (DEC-20 D2).
    pub(crate) fn report(&mut self, diagnostic: Diagnostic) {
        let Some(frame) = self.frames.last_mut() else {
            if self.stray.len() >= MAX_STRAY_REPORTS {
                return;
            }
            self.stray.push(rc_error(
                E_MODULE_DIAGNOSTIC,
                format!(
                    "a module reported {} outside any call; it was dropped",
                    shown_code(&diagnostic.code)
                ),
            ));
            return;
        };
        if frame.reports >= MAX_REPORTS_PER_CALL {
            frame.dropped += 1;
            return;
        }
        frame.reports += 1;
        let module = match ModuleId::parse(&frame.caller.module_id) {
            Ok(id) => id,
            Err(_) => {
                frame.reported.push(rc_error(
                    E_MODULE_DIAGNOSTIC,
                    format!(
                        "caller {} is not a module id; its diagnostic {} was dropped",
                        shown_code(&frame.caller.module_id),
                        shown_code(&diagnostic.code)
                    ),
                ));
                return;
            }
        };
        // render-core's own code (phase 11 decision B): a module can't
        // report it, so the host can attribute it to render-core.
        if diagnostic.code == crate::transclude::W_TX_MISSING {
            let mut refusal = rc_error(
                E_MODULE_DIAGNOSTIC,
                format!(
                    "module {module} reported {}, which only render-core reports, so it was \
                     dropped",
                    shown_code(&diagnostic.code)
                ),
            );
            refusal.entry = instance(&frame.caller);
            frame.reported.push(refusal);
            return;
        }
        if !diagnostic.severity_matches_code() {
            let mut refusal = rc_error(
                E_MODULE_DIAGNOSTIC,
                format!(
                    "module {module} reported {} with severity {:?}; the code's prefix \
                     must match the severity, so it was dropped",
                    shown_code(&diagnostic.code),
                    diagnostic.severity
                ),
            );
            // render-core's own diagnostic: its entry comes from the caller,
            // never from what the module claimed.
            refusal.entry = instance(&frame.caller);
            frame.reported.push(refusal);
            return;
        }
        let mut d = diagnostic.with_origin(Origin::Module(module));
        if d.entry.is_none() {
            d.entry = instance(&frame.caller);
        }
        frame.reported.push(d);
    }
}

/// The most bytes of a module-supplied string quoted in render-core's own
/// messages (security review finding 4).
const MAX_SHOWN: usize = 64;

/// A module-supplied string as render-core quotes it: Rust-escaped, cut to
/// [`MAX_SHOWN`] bytes at a character boundary.
pub(crate) fn shown_code(s: &str) -> String {
    let mut end = s.len().min(MAX_SHOWN);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    let cut = s.get(..end).unwrap_or_default();
    if cut.len() < s.len() {
        format!("{cut:?}…")
    } else {
        format!("{cut:?}")
    }
}

/// The caller's instance as an entry ID, if it is one.
fn instance(caller: &Caller) -> Option<EntryId> {
    caller
        .instance
        .as_deref()
        .and_then(|s| EntryId::parse(s).ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use model::Severity;

    fn caller(id: &str) -> Caller {
        Caller {
            module_id: id.to_owned(),
            instance: Some("e1".to_owned()),
        }
    }

    /// DEC-20 D2, phase 07 decision C: a call keeps 100 reports; the rest
    /// become one E-MODULE-DIAGNOSTIC with the count, on the caller's entry.
    #[test]
    fn dec20_d2_reports_per_call_are_capped() {
        let mut stack = CallStack::default();
        stack.enter(caller("me.flood"));
        for i in 0..MAX_REPORTS_PER_CALL + 7 {
            stack.report(Diagnostic::warning("W-FLOOD", format!("n{i}")));
        }
        let out = stack.exit();
        assert_eq!(out.len(), MAX_REPORTS_PER_CALL + 1);
        assert!(
            out[..MAX_REPORTS_PER_CALL]
                .iter()
                .all(|d| d.code == "W-FLOOD")
        );
        let last = &out[MAX_REPORTS_PER_CALL];
        assert_eq!(last.code, E_MODULE_DIAGNOSTIC);
        assert_eq!(last.origin, Origin::RenderCore);
        assert!(
            last.message.contains("7 more diagnostics"),
            "{}",
            last.message
        );
        assert_eq!(last.entry.as_ref().map(|e| e.as_str()), Some("e1"));
    }

    /// The cap is per call: a nested call has its own budget, and the
    /// outer call's count is unaffected.
    #[test]
    fn dec20_d2_cap_is_per_frame() {
        let mut stack = CallStack::default();
        stack.enter(caller("me.outer"));
        stack.report(Diagnostic::warning("W-A", "a"));
        stack.enter(caller("me.inner"));
        for _ in 0..MAX_REPORTS_PER_CALL {
            stack.report(Diagnostic::warning("W-B", "b"));
        }
        assert_eq!(stack.exit().len(), MAX_REPORTS_PER_CALL);
        assert_eq!(stack.exit().len(), 1);
    }

    /// Phase 11 security review: render-core's notes have their own cap,
    /// so a module that fills its 100 reports doesn't silence
    /// `W-TX-MISSING`, and the notes past the cap are summed up as
    /// render-core's, never blamed on the module.
    #[test]
    fn tr2_notes_are_capped_apart_from_reports() {
        let mut stack = CallStack::default();
        stack.enter(caller("me.flood"));
        for _ in 0..MAX_REPORTS_PER_CALL {
            stack.report(Diagnostic::warning("W-FLOOD", "m"));
        }
        for _ in 0..MAX_REPORTS_PER_CALL + 3 {
            stack.note(Diagnostic::warning(crate::transclude::W_TX_MISSING, "n"));
        }
        let out = stack.exit();
        assert_eq!(out.len(), 2 * MAX_REPORTS_PER_CALL + 1);
        assert!(!out.iter().any(|d| d.code == E_MODULE_DIAGNOSTIC));
        let notes: Vec<_> = out
            .iter()
            .filter(|d| d.code == crate::transclude::W_TX_MISSING)
            .collect();
        assert_eq!(notes.len(), MAX_REPORTS_PER_CALL + 1);
        assert!(notes.iter().all(|d| d.origin == Origin::RenderCore));
        let last = out.last().map(|d| d.message.as_str()).unwrap_or_default();
        assert!(last.starts_with("3 more W-TX-MISSING"), "{last}");

        // The other order: render-core's notes first, then a report.
        stack.enter(caller("me.flood"));
        for _ in 0..MAX_REPORTS_PER_CALL + 1 {
            stack.note(Diagnostic::warning(crate::transclude::W_TX_MISSING, "n"));
        }
        stack.report(Diagnostic::warning("W-MINE", "m"));
        let out = stack.exit();
        assert!(
            !out.iter().any(|d| d.code == E_MODULE_DIAGNOSTIC),
            "{out:?}"
        );
        assert_eq!(out.iter().filter(|d| d.code == "W-MINE").count(), 1);
    }

    #[test]
    fn d2_module_origin_and_instance_attribution() {
        let mut stack = CallStack::default();
        stack.enter(caller("core.blog"));
        stack.report(Diagnostic::warning("W-X", "m"));
        let out = stack.exit();
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].origin.to_string(), "module:core.blog");
        assert_eq!(out[0].entry.as_ref().map(EntryId::as_str), Some("e1"));
        assert_eq!(out[0].severity, Severity::Warning);
    }

    #[test]
    fn d2_refusals_quote_and_cut_the_module_code() {
        let mut stack = CallStack::default();
        stack.enter(caller("core.blog"));
        let long = format!("W-{}\n<b>", "x".repeat(200));
        stack.report(Diagnostic::error(long, "m").with_entry(EntryId::parse("other").unwrap()));
        let out = stack.exit();
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].code, E_MODULE_DIAGNOSTIC);
        assert_eq!(out[0].origin, Origin::RenderCore);
        assert!(!out[0].message.contains('\n'), "{}", out[0].message);
        assert!(!out[0].message.contains("<b>"), "{}", out[0].message);
        assert!(out[0].message.len() < 200, "{}", out[0].message);
        // The refusal's entry is the caller's instance, not the module's claim.
        assert_eq!(out[0].entry.as_ref().map(EntryId::as_str), Some("e1"));
    }

    #[test]
    fn d2_reset_drops_stale_frames() {
        let mut stack = CallStack::default();
        stack.enter(caller("core.blog"));
        stack.reset();
        stack.report(Diagnostic::warning("W-X", "m"));
        assert_eq!(
            stack.stray().len(),
            1,
            "a report after reset is outside any call"
        );
        assert_eq!(stack.exit()[0].code, E_MODULE_DIAGNOSTIC);
    }

    #[test]
    fn m9_stray_reports_are_capped() {
        let mut stack = CallStack::default();
        for _ in 0..MAX_STRAY_REPORTS + 1 {
            stack.report(Diagnostic::warning("W-X", "m"));
        }
        assert_eq!(stack.stray().len(), MAX_STRAY_REPORTS);
        stack.reset();
        assert!(stack.stray().is_empty());
    }

    #[test]
    fn d2_byte_range_helper() {
        assert_eq!(byte_range(2, 5).map(|r| (r.start(), r.end())), Some((2, 5)));
        assert_eq!(byte_range(5, 2).map(|r| (r.start(), r.end())), Some((5, 5)));
    }
}
