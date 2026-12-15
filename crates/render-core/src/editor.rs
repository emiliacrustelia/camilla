//! The `editor` exports and the `content` host functions (01 §3.5, §4.1;
//! DEC-8; spec §4.6): the native types that mirror their WIT records.
//!
//! The functions themselves are methods of [`crate::RenderCore`], so the
//! wasm glue and the native tests call the same code.

use std::collections::BTreeMap;

use model::{Diagnostic, Origin};

use crate::annotate::{self, lex};
use crate::diag::rc_error;
use crate::entry::{self, E_MODEL, Model};
use crate::envelope::PartName;
use crate::markdown::{self, Markdown};
use crate::{Profile, Query, render, write};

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

/// The source as the spec reads it (spec §1.1): one leading BOM dropped,
/// CRLF as LF. W-NONCANON compares the canonical form with this.
fn normalized(source: &str) -> String {
    source
        .strip_prefix('\u{feff}')
        .unwrap_or(source)
        .replace("\r\n", "\n")
}

/// `editor.parse-entry` (spec §4.6, DEC-8, RT4; phase 08 decision B):
/// `{"model": …, "diagnostics": […]}` for a valid entry, every error
/// otherwise. A valid entry that the canonical writer can't write back gives
/// E-MODEL; one whose canonical form differs from its source carries
/// W-NONCANON (AN5).
pub fn parse_entry(source: &str) -> Result<String, Vec<Diagnostic>> {
    // An oversized source is refused before anything reads it: only the
    // site index needs its envelope (04 M9, M12(a)).
    if let Some(d) = too_big(source.len()) {
        return Err(vec![d]);
    }
    let mut doc = annotate::analyse(source);
    if doc.has_errors() {
        return Err(doc.diagnostics);
    }
    let mut diagnostics = std::mem::take(&mut doc.diagnostics);
    let model = entry::from_doc(&doc);
    // The analysis is no longer needed: free it before the writer reads
    // the entry again (04 M9, one memory budget per call). The model's JSON
    // is written now, so the writer can take the model and free it too.
    drop(doc);
    // RT4: a model that `serialize-entry` would refuse is not handed out.
    // A model is up to about 16 times its source for dense markup, and more
    // where annotations overlap (each item writes out the IDs it shares),
    // so an entry under the source cap can have one over the model cap. The
    // JSON is written into a buffer that stops at the cap, so a model of
    // gigabytes is refused without being written (04 M9, DEC-24).
    let mut buf = CappedBuf::new(annotate::MAX_MODEL_BYTES);
    if let Err(e) = serde_json::to_writer(&mut buf, &model) {
        return Err(vec![rc_error(
            E_MODEL,
            if buf.over {
                format!(
                    "the entry is valid but can't be written back unchanged ({}: its model is \
                     over {} bytes, the most allowed)",
                    annotate::E_BUDGET,
                    annotate::MAX_MODEL_BYTES
                )
            } else {
                format!("the model can't be written as JSON: {e}")
            },
        )]);
    }
    let model_json = String::from_utf8(buf.bytes).map_err(|e| {
        vec![rc_error(
            E_MODEL,
            format!("the model can't be written as JSON: {e}"),
        )]
    })?;
    let canonical = write::serialize(model).map_err(|errs| {
        let detail: Vec<String> = errs
            .iter()
            .map(|d| format!("{}: {}", d.code, d.message))
            .collect();
        vec![rc_error(
            E_MODEL,
            format!(
                "the entry is valid but can't be written back unchanged ({})",
                detail.join("; ")
            ),
        )]
    })?;
    if canonical != normalized(source) {
        diagnostics.push(
            Diagnostic::warning(
                annotate::W_NONCANON,
                "the entry isn't in canonical form; saving rewrites it (spec §1.9)",
            )
            .with_origin(Origin::RenderCore),
        );
    }
    let diagnostics_json = serde_json::to_string(&diagnostics).map_err(|e| {
        vec![rc_error(
            E_MODEL,
            format!("the diagnostics can't be written: {e}"),
        )]
    })?;
    Ok(format!(
        "{{\"diagnostics\":{diagnostics_json},\"model\":{model_json}}}"
    ))
}

/// `editor.serialize-entry` (spec §1.9, §4.6): a model's canonical source.
/// JSON that isn't a model gives E-MODEL.
pub fn serialize_entry(model: &str) -> Result<String, Vec<Diagnostic>> {
    if model.len() > annotate::MAX_MODEL_BYTES {
        return Err(vec![rc_error(
            annotate::E_BUDGET,
            format!(
                "the model is {} bytes; at most {} are allowed",
                model.len(),
                annotate::MAX_MODEL_BYTES
            ),
        )]);
    }
    let model: Model = serde_json::from_str(model)
        .map_err(|e| vec![rc_error(E_MODEL, format!("the model JSON is invalid: {e}"))])?;
    write::serialize(model)
}

/// An entry's article and head values (`editor.render-preview` and the
/// conformance runner; phase 08 decision C). Calls no module.
pub fn preview(source: &str) -> Result<Output, Vec<Diagnostic>> {
    if let Some(d) = too_big(source.len()) {
        return Err(vec![d]);
    }
    let doc = annotate::analyse(source);
    if doc.has_errors() {
        return Err(doc.diagnostics);
    }
    let main = render::render_html(&doc)?;
    Ok(Output {
        page: Some(Page {
            main,
            head: render::page_meta(&doc),
            libraries: Vec::new(),
            search_index: None,
        }),
        aux_files: Vec::new(),
    })
}

fn too_big(len: usize) -> Option<Diagnostic> {
    annotate::source_too_big(len)
}

/// A byte buffer that refuses to grow past `cap` bytes, and remembers
/// that it did (04 M9): the model's JSON is written into one, so that a
/// model over the model cap is refused before it is all written.
struct CappedBuf {
    bytes: Vec<u8>,
    cap: usize,
    over: bool,
}

impl CappedBuf {
    fn new(cap: usize) -> Self {
        Self {
            bytes: Vec::new(),
            cap,
            over: false,
        }
    }
}

impl std::io::Write for CappedBuf {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        if self.bytes.len().saturating_add(b.len()) > self.cap {
            self.over = true;
            return Err(std::io::Error::other("over the cap"));
        }
        self.bytes.extend_from_slice(b);
        Ok(b.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn parse_profile(src: &str, profile: Profile) -> Markdown {
    let p = match profile {
        Profile::Fragment => Profile::Block,
        p => p,
    };
    markdown::parse(src, p)
}

/// `E-BUDGET` for a block or fragment text whose tables could hold more
/// than the cap, checked before it is parsed (04 M9, DEC-24 follow-up).
fn tables_too_big(src: &str, profile: Profile) -> Option<Diagnostic> {
    matches!(profile, Profile::Block | Profile::Fragment)
        .then(|| annotate::tables_too_big(src))
        .flatten()
}

/// `content.markdown` (01 §4.1): Markdown in a profile as HTML, without
/// annotation markup. A fragment parses as a body. Citations are
/// E-UNIMPLEMENTED until phase 10; formulas over budget are E-MATH-BUDGET.
pub fn markdown_html(src: &str, profile: Profile) -> Result<String, Vec<Diagnostic>> {
    if let Some(d) = too_big(src.len()).or_else(|| tables_too_big(src, profile)) {
        return Err(vec![d]);
    }
    let md = parse_profile(src, profile);
    if annotate::nests_too_deep(&md) {
        return Err(vec![annotate::nesting_error()]);
    }
    if let Some(d) = render::unimplemented_atoms(&md) {
        return Err(vec![d]);
    }
    let over: Vec<Diagnostic> = md
        .over_budget(src)
        .into_iter()
        .map(|(_, why)| rc_error(crate::math::E_MATH_BUDGET, why.message()))
        .collect();
    if !over.is_empty() {
        return Err(over);
    }
    Ok(match profile {
        Profile::Note => render::note_html(&md, src),
        Profile::Inline => render::plain_html(md, src, true),
        Profile::Block | Profile::Fragment => render::plain_html(md, src, false),
    })
}

/// `content.annotated` (01 §4.1; spec §3.2): an entry's parts, as name and
/// source pairs, rendered with its notes.
pub fn annotated(parts: &[(String, String)]) -> Result<AnnotatedEntry, Vec<Diagnostic>> {
    let doc = annotate::analyse_parts(parts);
    if doc.has_errors() {
        return Err(doc.diagnostics);
    }
    let article = render::render(&doc)?;
    let numbers: BTreeMap<&String, usize> = doc.numbers.iter().map(|(k, v)| (k, *v)).collect();
    Ok(AnnotatedEntry {
        header: article.header,
        body: article.body,
        notes: article.notes,
        citations: None,
        bibliography: None,
        numbers: serde_json::to_string(&numbers).unwrap_or_else(|_| "{}".to_owned()),
        plain_title: doc
            .part(PartName::Title)
            .map(render::part_text)
            .unwrap_or_default(),
        plain_summary: render::summary(&doc),
    })
}

/// `content.plain-text` (01 §4.1): the text of Markdown in a profile,
/// markers removed; formulas as TeX, code as its text, pictures as alt
/// text. A source over the size budget gives `""` (this function has no
/// error result; 04 M9).
pub fn plain_text(src: &str, profile: Profile) -> String {
    if too_big(src.len()).is_some() {
        return String::new();
    }
    let lexed = lex::lex(src);
    if tables_too_big(&lexed.clean, profile).is_some() {
        return String::new();
    }
    let md = parse_profile(&lexed.clean, profile);
    render::plain_text(&md, &lexed.clean, 0..md.atoms.len())
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::{CappedBuf, markdown_html, plain_text};
    use crate::Profile;
    use crate::annotate::{E_BUDGET, MAX_TABLE_CELLS};

    /// 04 M9, DEC-24 follow-up: `content.markdown` and `content.plain-text`
    /// refuse, unparsed, a body or fragment whose tables could hold more
    /// than `MAX_TABLE_CELLS` cells. The same text in an inline profile
    /// holds no table and parses.
    #[test]
    fn m9_markdown_refuses_tables_over_the_cap() {
        let rows = MAX_TABLE_CELLS - 1;
        let over = format!("|h|\n|-|\n{}", "x\n".repeat(rows));
        let at = format!("|h|\n|-|\n{}", "x\n".repeat(rows - 1));
        for p in [Profile::Block, Profile::Fragment] {
            let ds = markdown_html(&over, p).expect_err("over the cap");
            assert_eq!(ds.len(), 1, "{ds:?}");
            assert_eq!(ds[0].code, E_BUDGET, "{ds:?}");
            assert_eq!(plain_text(&over, p), "");
        }
        assert!(markdown_html(&at, Profile::Block).is_ok());
        assert!(!plain_text(&at, Profile::Block).is_empty());
        assert!(markdown_html(&over, Profile::Inline).is_ok());
    }

    /// 04 M9, DEC-24: the model's JSON buffer takes writes up to its cap
    /// exactly, refuses the one that would pass it whole, and says so, so
    /// `parse-entry` never holds more than the model cap of JSON.
    #[test]
    fn m9_the_model_buffer_stops_at_its_cap() {
        let mut buf = CappedBuf::new(8);
        buf.write_all(b"12345").unwrap();
        buf.write_all(b"678").unwrap();
        assert_eq!((buf.bytes.as_slice(), buf.over), (&b"12345678"[..], false));
        let mut buf = CappedBuf::new(8);
        buf.write_all(b"12345").unwrap();
        assert!(buf.write_all(b"6789").is_err());
        assert_eq!((buf.bytes.as_slice(), buf.over), (&b"12345"[..], true));
        // serde_json stops at the first refused write.
        let mut buf = CappedBuf::new(16);
        let long = vec!["0123456789"; 4];
        assert!(serde_json::to_writer(&mut buf, &long).is_err());
        assert!(buf.over && buf.bytes.len() <= 16);
    }
}
