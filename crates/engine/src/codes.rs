//! The engine's diagnostic codes (origin `host`).

/// A file in `site/` or the commit is over 100 MiB, GitHub's limit
/// (02 §2.6, R7, DEC-15).
pub const E_MEDIA_SIZE: &str = "E-MEDIA-SIZE";
/// An image over 1 MiB: very large for a web page (R7, DEC-15).
pub const W_MEDIA_LARGE: &str = "W-MEDIA-LARGE";
/// A file over 50 MiB, where GitHub starts warning (02 §2.6).
pub const W_MEDIA_VERY_LARGE: &str = "W-MEDIA-VERY-LARGE";
/// `site/` reached 1 GB, GitHub Pages' limit (02 §2.6).
pub const E_SITE_SIZE: &str = "E-SITE-SIZE";
/// Two outputs on one path, compared case-folded (01 §3.4, 04 M8).
pub const E_OUTPUT_COLLISION: &str = "E-OUTPUT-COLLISION";
