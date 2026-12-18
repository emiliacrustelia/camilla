//! Why an image can't be scanned or stripped (04 M9 spirit, M12(b)).

/// Why [`scan`](crate::scan), [`strip`](crate::strip) or
/// [`orientation`](crate::orientation) refused an image.
///
/// Malformed or oversized input is an error, never a panic or an unbounded
/// loop or allocation (04 M9 spirit). The `&'static str` names the structure
/// that failed, never a value read from the file, so a message is safe to log
/// and to show to the author.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum MetaError {
    /// Not a JPEG, PNG, WebP or HEIC image: [`Format::sniff`](crate::Format::sniff)
    /// gives `None` for it.
    #[error("not a JPEG, PNG, WebP or HEIC image")]
    UnknownFormat,

    /// The data ends inside the named structure.
    #[error("{0}: truncated")]
    Truncated(&'static str),

    /// The named structure is inconsistent: a bad length, offset or
    /// signature, a loop, or an overlap.
    #[error("{0}: malformed")]
    Malformed(&'static str),

    /// A size or a count is over one of the crate's caps (see the crate
    /// documentation, "Caps").
    #[error("{0}: over the limit")]
    Limit(&'static str),

    /// Valid, but not handled by this crate (see the crate documentation,
    /// "Known limits").
    #[error("{0}: not supported")]
    Unsupported(&'static str),

    /// The strip's own check of its output failed: metadata it should have
    /// removed is still there, the orientation changed, or the output does
    /// not parse. No output is returned (fail closed, DEC-19).
    #[error("strip check failed: {0}")]
    StripCheck(&'static str),
}
