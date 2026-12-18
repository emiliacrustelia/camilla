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
/// The workspace or the data folder can't be read.
pub const E_BUILD_IO: &str = "E-BUILD-IO";
/// A site file the build needs as text (an entry, the config, the lock)
/// isn't UTF-8.
pub const E_SOURCE_FILE: &str = "E-SOURCE-FILE";
/// A name under `_source/` is left out: a link, an invalid name or a case
/// twin (04 M8, D4).
pub const W_SOURCE_REFUSED: &str = "W-SOURCE-REFUSED";
/// The module host failed (wasmtime, a busy pool), or render-core's
/// answers don't match the host's inputs.
pub const E_BUILD_HOST: &str = "E-BUILD-HOST";
/// A copy the plan names fails the host's own check (04 M8): not media,
/// outside the entry's folder or chain, or a different destination.
pub const E_MEDIA_COPY: &str = "E-MEDIA-COPY";
/// A carried image has location, owner or camera metadata, or can't be
/// read for it (D10, DEC-19).
pub const W_MEDIA_METADATA: &str = "W-MEDIA-METADATA";
/// Photo details can't be stripped from a file: not an image this build
/// reads, malformed, too large, or changed while it was being stripped
/// (D10, DEC-19, 04 M12(b)).
pub const E_MEDIA_STRIP: &str = "E-MEDIA-STRIP";
