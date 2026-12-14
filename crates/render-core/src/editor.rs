//! The `editor` exports and the `content` host functions (01 §3.5, §4.1;
//! DEC-8; spec §4.6): the native types that mirror their WIT records.
//!
//! The functions themselves are methods of [`crate::RenderCore`], so the
//! wasm glue and the native tests call the same code.

use crate::Query;

/// Page-head values derived from an entry (WIT `types.head-meta`; spec §3.9
/// N-META, AN20).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HeadMeta {
    /// Plain text of the title part.
    pub title: String,
    /// Front matter `description`, else the subtitle's plain text, else the
    /// body's plain text cut to 160 characters.
    pub description: Option<String>,
    /// Front matter `image`, else the first picture block in the body.
    pub image: Option<String>,
    /// Front matter `image_alt`, else that picture's alt text.
    pub image_alt: Option<String>,
    /// Front matter `date`.
    pub published: Option<String>,
    /// Front matter `updated`.
    pub modified: Option<String>,
}

/// One page (WIT `types.page`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Page {
    /// The page's main HTML.
    pub main: String,
    /// Its head values.
    pub head: HeadMeta,
    /// Library names (requirement M1b).
    pub libraries: Vec<String>,
    /// The query the host writes `index.json` for (A3).
    pub search_index: Option<Query>,
}

/// A render result (WIT `types.output`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Output {
    /// At most one page (requirement M3).
    pub page: Option<Page>,
    /// Non-HTML files with non-reserved names (01 §2.6).
    pub aux_files: Vec<(String, Vec<u8>)>,
}

/// An annotated entry's HTML (WIT `content.annotated-entry`; spec §3.2).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AnnotatedEntry {
    /// The `<header>` with the title and subtitle.
    pub header: String,
    /// The body's blocks.
    pub body: String,
    /// The notes list (`<aside class="ann-notes">`).
    pub notes: String,
    /// The citation list (phase 10).
    pub citations: Option<String>,
    /// The bibliography (phase 10).
    pub bibliography: Option<String>,
    /// Annotation numbers as a JSON object, ID to number.
    pub numbers: String,
    /// The title's plain text.
    pub plain_title: String,
    /// The page description (spec §3.9 N-META).
    pub plain_summary: String,
}
