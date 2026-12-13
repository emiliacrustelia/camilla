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

/// One open call: who is calling and what it reported.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Frame {
    caller: Caller,
    reported: Vec<Diagnostic>,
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
        });
    }

    pub(crate) fn exit(&mut self) -> Vec<Diagnostic> {
        match self.frames.pop() {
            Some(frame) => frame.reported,
            None => vec![rc_error(
                E_MODULE_DIAGNOSTIC,
                "exit-call without a matching enter-call",
            )],
        }
    }

    pub(crate) fn stray(&self) -> &[Diagnostic] {
        &self.stray
    }

    pub(crate) fn clear_stray(&mut self) {
        self.stray.clear();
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
                    diagnostic.code
                ),
            ));
            return;
        };
        let module = match ModuleId::parse(&frame.caller.module_id) {
            Ok(id) => id,
            Err(_) => {
                frame.reported.push(rc_error(
                    E_MODULE_DIAGNOSTIC,
                    format!(
                        "caller {:?} is not a module id; its diagnostic {} was dropped",
                        frame.caller.module_id, diagnostic.code
                    ),
                ));
                return;
            }
        };
        if !diagnostic.severity_matches_code() {
            let mut refusal = rc_error(
                E_MODULE_DIAGNOSTIC,
                format!(
                    "module {module} reported {} with severity {:?}; the code's prefix \
                     must match the severity, so it was dropped",
                    diagnostic.code, diagnostic.severity
                ),
            );
            refusal.entry = diagnostic.entry.clone().or_else(|| instance(&frame.caller));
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
    fn d2_byte_range_helper() {
        assert_eq!(byte_range(2, 5).map(|r| (r.start(), r.end())), Some((2, 5)));
        assert_eq!(byte_range(5, 2).map(|r| (r.start(), r.end())), Some((5, 5)));
    }
}
