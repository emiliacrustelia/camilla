//! Citations and bibliographies (spec §7.3, §7.4; B1, B4–B6; DEC-15,
//! DEC-16, DEC-23).
//!
//! - [`refs`]: the `references` part and `refs` values, checked.
//! - [`engine`]: Hayagriva with the two archived styles, and the HTML walk.

pub mod engine;
pub mod refs;

use std::sync::OnceLock;

use model::{CitationStyle, Diagnostic};

pub use engine::{Cite, Cluster, E_CITE_ENGINE, Engine, FormatOutput, Piece, locator};
pub use refs::{E_REF_MISSING, E_REF_SYNTAX, References, Uses, W_REF_UNUSED, is_ref_key};

/// The engine, loaded on first use and kept for the life of the instance
/// (phase 10 decision C: the styles and every archived locale, once). In
/// `render-core.wasm` a static lives as long as the instance; natively, as
/// long as the process. It holds no state between calls.
pub fn engine() -> &'static Engine {
    static ENGINE: OnceLock<Engine> = OnceLock::new();
    ENGINE.get_or_init(Engine::load)
}

/// Formats references and citations in a style, for render-core's CSL
/// golden tests (spec §5.8, §7.3): `references` is a `references` part
/// (TOML); each cluster is a list of `(key, locator)` pairs, sent as one
/// CSL citation (in Chicago, cluster k is note k + 1). Returns each
/// cluster's HTML, split per member, and the bibliography in the style's
/// order, as the entry markup uses them.
pub fn format_toml(
    style: CitationStyle,
    references: &str,
    clusters: &[Vec<(&str, &str)>],
) -> Result<FormatOutput, Vec<Diagnostic>> {
    let (refs, diags) = References::from_toml(references);
    if !diags.is_empty() {
        return Err(diags);
    }
    let requests: Vec<Vec<Cite<'_>>> = clusters
        .iter()
        .map(|c| {
            c.iter()
                .map(|&(key, locator)| Cite { key, locator })
                .collect()
        })
        .collect();
    engine().format(style, &refs, &requests)
}
