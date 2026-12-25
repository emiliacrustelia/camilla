//! The `editor` exports and the `content` host functions (01 §3.5, §4.1;
//! DEC-8; spec §4.6): the native types that mirror their WIT records.
//!
//! The functions themselves are methods of [`crate::RenderCore`], so the
//! wasm glue and the native tests call the same code.

use std::collections::BTreeMap;

use model::{CitationStyle, Diagnostic, Origin};

use crate::annotate::{self, PartDoc, lex};
use crate::cite::{self, References};
use crate::diag::{byte_range, rc_error};
use crate::entry::{self, E_MODEL, Model};
use crate::envelope::PartName;
use crate::excerpt;
use crate::links::Links;
use crate::markdown::{self, AtomKind, Markdown};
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
/// conformance runner; phase 08 decision C), citations in the site's
/// `style` (B4). Calls no module.
pub fn preview(source: &str, style: CitationStyle) -> Result<Output, Vec<Diagnostic>> {
    preview_in(source, style, None)
}

/// [`preview`], with body transclusions completed from `site` (spec §7.2).
pub(crate) fn preview_in(
    source: &str,
    style: CitationStyle,
    site: Option<&dyn render::Embeds>,
) -> Result<Output, Vec<Diagnostic>> {
    if let Some(d) = too_big(source.len()) {
        return Err(vec![d]);
    }
    let doc = annotate::analyse(source);
    if doc.has_errors() {
        return Err(doc.diagnostics);
    }
    let main = render::render_html_in(&doc, style, site)?;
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
/// annotation markup. A fragment parses as a body. Formulas over budget are
/// E-MATH-BUDGET.
///
/// Citations (plan D1; spec §7.3) render as markers in `style`, APA groups
/// as one parenthetical; their keys must be items of `refs` (a JSON array
/// of CSL-JSON items, E-REF-SYNTAX), else E-REF-MISSING, and a bad target
/// is E-EMBED-SYNTAX. No citation list or bibliography is written
/// (`content.bibliography` gives the latter). In the fragment profile
/// (spec §7.1, §7.3 "Fragments") a citation is `<cite>` text in the style's
/// short in-text form, an APA group one `<cite>`, and a transclusion
/// `p.tx-ref`.
///
/// The call has no `excerpts` part, so an `ex:` atom names no capture:
/// E-EX-MISSING (spec §7.5).
pub fn markdown_html(
    src: &str,
    profile: Profile,
    refs: Option<&str>,
    style: CitationStyle,
) -> Result<String, Vec<Diagnostic>> {
    markdown_html_in(src, profile, refs, style, None)
}

/// [`markdown_html`], with the links to the author's own entries as
/// `links` resolves them (spec §7.9).
pub(crate) fn markdown_html_in(
    src: &str,
    profile: Profile,
    refs: Option<&str>,
    style: CitationStyle,
    links: Option<&dyn Links>,
) -> Result<String, Vec<Diagnostic>> {
    if let Some(d) = too_big(src.len()).or_else(|| tables_too_big(src, profile)) {
        return Err(vec![d]);
    }
    let md = parse_profile(src, profile);
    if annotate::nests_too_deep(&md) {
        return Err(vec![annotate::nesting_error()]);
    }
    let excerpts = excerpt_atoms(&md);
    if !excerpts.is_empty() {
        return Err(excerpts);
    }
    let over: Vec<Diagnostic> = md
        .over_budget(src)
        .into_iter()
        .map(|(_, why)| rc_error(crate::math::E_MATH_BUDGET, why.message()))
        .collect();
    if !over.is_empty() {
        return Err(over);
    }
    let part = PartDoc::plain(PartName::Body, src, md);
    let cites = cite::Numbering::of(&part);
    if let Some(d) = cites.over_budget(&part.cite_groups) {
        return Err(vec![d]);
    }
    let markup = if cites.is_empty() && !has_cite_atoms(&part) {
        None
    } else {
        let refs = check_markdown_cites(&part, refs)?;
        Some(if profile == Profile::Fragment {
            let all = 0..part.md.atoms.len();
            cite::fragment_markup(style, &refs, &cites, all, &part.cite_groups)?
        } else {
            cite::markup(style, &refs, &cites, &part.cite_groups)?
        })
    };
    let m = markup.as_ref();
    Ok(match profile {
        Profile::Note => render::note_html(&part.md, src, m, &part.cite_groups, links),
        Profile::Inline => render::plain_html(&part, true, m, false, links),
        Profile::Block => render::plain_html(&part, false, m, false, links),
        Profile::Fragment => render::plain_html(&part, false, m, true, links),
    })
}

/// E-EX-MISSING for each `ex:` atom of a text without an `excerpts` part
/// (`content.markdown`; spec §7.5).
fn excerpt_atoms(md: &Markdown) -> Vec<Diagnostic> {
    md.images
        .iter()
        .filter(|img| {
            md.atoms
                .get(img.atom)
                .is_some_and(|a| a.kind == AtomKind::Embed)
        })
        .filter_map(|img| annotate::ex_dest(img.raw_dest.as_deref().unwrap_or(&img.dest)))
        .map(|id| {
            rc_error(
                excerpt::E_EX_MISSING,
                format!(
                    "excerpt '{id}' can't be placed here: content.markdown has no excerpts part"
                ),
            )
        })
        .collect()
}

/// Whether a part has a `cite:` atom, valid or not.
fn has_cite_atoms(part: &PartDoc) -> bool {
    part.md.atoms.iter().any(|a| a.kind == AtomKind::Cite)
}

/// `content.markdown`'s citation checks (plan D1): `refs` read as CSL-JSON
/// (E-REF-SYNTAX), each target a valid `cite:` key (E-EMBED-SYNTAX) that
/// `refs` defines (E-REF-MISSING). Returns the items.
fn check_markdown_cites(part: &PartDoc, refs: Option<&str>) -> Result<References, Vec<Diagnostic>> {
    let (refs, mut found) = match refs {
        Some(json) => References::from_json(json),
        None => (References::default(), Vec::new()),
    };
    found.extend(refs.over_budget());
    for img in &part.md.images {
        let Some(a) = part
            .md
            .atoms
            .get(img.atom)
            .filter(|a| a.kind == AtomKind::Cite)
        else {
            continue;
        };
        let src = img.raw_dest.as_deref().unwrap_or(&img.dest);
        let shown: String = src.chars().take(64).collect();
        let d = match src.strip_prefix("cite:").filter(|k| cite::is_ref_key(k)) {
            None => Some(rc_error(
                annotate::E_EMBED_SYNTAX,
                format!("bad citation target {shown:?}"),
            )),
            Some(key) => refs.missing(key, "a citation"),
        };
        if let Some(mut d) = d {
            d.range = byte_range(a.start, a.end);
            found.push(d);
        }
    }
    if found.is_empty() {
        Ok(refs)
    } else {
        Err(found)
    }
}

/// `content.bibliography` (01 §4.1; plan D1): the bibliography section of
/// `refs` (a JSON array of CSL-JSON items) in `style`; `""` for none.
pub fn bibliography(refs: &str, style: CitationStyle) -> Result<String, Vec<Diagnostic>> {
    let (refs, mut found) = References::from_json(refs);
    found.extend(refs.over_budget());
    if !found.is_empty() {
        return Err(found);
    }
    cite::bibliography_html(style, &refs)
}

/// `content.annotated` (01 §4.1; spec §3.2): an entry's parts, as name and
/// source pairs, rendered with its notes, citations in `style`. `refs`
/// items join the `references` part (plan D1). `citations` is the citation
/// list, `bibliography` the bibliography and then the pop-up.
pub fn annotated(
    parts: &[(String, String)],
    refs: Option<&str>,
    style: CitationStyle,
) -> Result<AnnotatedEntry, Vec<Diagnostic>> {
    annotated_in(parts, refs, style, None)
}

/// [`annotated`], with body transclusions completed from `site` (spec
/// §7.2).
pub(crate) fn annotated_in(
    parts: &[(String, String)],
    refs: Option<&str>,
    style: CitationStyle,
    site: Option<&dyn render::Embeds>,
) -> Result<AnnotatedEntry, Vec<Diagnostic>> {
    let doc = annotate::analyse_parts(parts, refs);
    if doc.has_errors() {
        return Err(doc.diagnostics);
    }
    let article = render::render_in(&doc, style, site)?;
    let numbers: BTreeMap<&String, usize> = doc.numbers.iter().map(|(k, v)| (k, *v)).collect();
    Ok(AnnotatedEntry {
        header: article.header,
        body: article.body,
        notes: article.notes,
        citations: Some(article.citations).filter(|s| !s.is_empty()),
        bibliography: Some(article.bibliography).filter(|s| !s.is_empty()),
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

    use super::{CappedBuf, CitationStyle, annotated, bibliography, markdown_html, plain_text};
    use crate::Profile;
    use crate::annotate::{E_BUDGET, MAX_TABLE_CELLS};
    use crate::cite::MAX_REFERENCES;

    /// 04 M9 (phase 10 decision): every way in refuses more than
    /// `MAX_REFERENCES` references with E-BUDGET, before the CSL engine
    /// runs: an entry's part, `refs`, and `content.bibliography`.
    #[test]
    fn m9_more_than_max_references_is_e_budget_everywhere() {
        let n = MAX_REFERENCES + 1;
        let toml: String = (0..n)
            .map(|i| format!("[k{i}]\ntype = \"book\"\ntitle = \"T\"\n"))
            .collect();
        let json = format!(
            "[{}]",
            (0..n)
                .map(|i| format!("{{\"id\": \"k{i}\", \"type\": \"book\", \"title\": \"T\"}}"))
                .collect::<Vec<_>>()
                .join(",")
        );
        let body = "Text ![](cite:k0).".to_owned();
        let parts = vec![
            ("title".to_owned(), "T".to_owned()),
            ("body".to_owned(), body.clone()),
            ("references".to_owned(), toml),
        ];
        let has_budget = |ds: &[model::Diagnostic]| ds.iter().any(|d| d.code == E_BUDGET);
        let ds = annotated(&parts, None, CitationStyle::Apa).expect_err("over the cap");
        assert!(has_budget(&ds), "{ds:?}");
        let parts = vec![
            ("title".to_owned(), "T".to_owned()),
            ("body".to_owned(), body.clone()),
        ];
        let ds = annotated(&parts, Some(&json), CitationStyle::Chicago).expect_err("over the cap");
        assert!(has_budget(&ds), "{ds:?}");
        let ds = bibliography(&json, CitationStyle::Apa).expect_err("over the cap");
        assert!(has_budget(&ds), "{ds:?}");
        let ds = markdown_html(&body, Profile::Block, Some(&json), CitationStyle::Apa)
            .expect_err("over the cap");
        assert!(has_budget(&ds), "{ds:?}");
    }

    /// 04 M9 (phase 10 security review, the user's cap): more than
    /// `MAX_CITATIONS` citations, or more than `MAX_GROUP_CITATIONS` in one
    /// group, is `E-BUDGET` in `content.annotated` and `content.markdown`,
    /// before any is formatted; at the caps both format.
    #[test]
    fn m9_citation_caps_are_e_budget_everywhere() {
        use crate::cite::{MAX_CITATIONS, MAX_GROUP_CITATIONS};
        let toml = "[k0]\ntype = \"book\"\ntitle = \"T\"\n".to_owned();
        let json = r#"[{"id": "k0", "type": "book", "title": "T"}]"#;
        let apart = |n: usize| -> String { (0..n).map(|_| "![](cite:k0) x ").collect() };
        let group = |n: usize| -> String { (0..n).map(|_| "![](cite:k0)").collect() };
        let has_budget = |ds: &[model::Diagnostic]| ds.iter().any(|d| d.code == E_BUDGET);
        let parts = |body: String| {
            vec![
                ("title".to_owned(), "T".to_owned()),
                ("body".to_owned(), body),
                ("references".to_owned(), toml.clone()),
            ]
        };
        for (at, over) in [
            (apart(MAX_CITATIONS), apart(MAX_CITATIONS + 1)),
            (group(MAX_GROUP_CITATIONS), group(MAX_GROUP_CITATIONS + 1)),
        ] {
            for style in [CitationStyle::Apa, CitationStyle::Chicago] {
                annotated(&parts(at.clone()), None, style).expect("at the cap");
                let ds = annotated(&parts(over.clone()), None, style).expect_err("over the cap");
                assert!(has_budget(&ds), "{ds:?}");
            }
            markdown_html(&at, Profile::Block, Some(json), CitationStyle::Apa).expect("at the cap");
            let ds = markdown_html(&over, Profile::Block, Some(json), CitationStyle::Apa)
                .expect_err("over the cap");
            assert!(has_budget(&ds), "{ds:?}");
        }
    }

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
            let ds =
                markdown_html(&over, p, None, CitationStyle::Chicago).expect_err("over the cap");
            assert_eq!(ds.len(), 1, "{ds:?}");
            assert_eq!(ds[0].code, E_BUDGET, "{ds:?}");
            assert_eq!(plain_text(&over, p), "");
        }
        assert!(markdown_html(&at, Profile::Block, None, CitationStyle::Chicago).is_ok());
        assert!(!plain_text(&at, Profile::Block).is_empty());
        assert!(markdown_html(&over, Profile::Inline, None, CitationStyle::Chicago).is_ok());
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

    const SMITH: &str = r#"[{"id": "smith2020", "type": "book", "title": "Margins",
        "author": [{"family": "Smith", "given": "Jane"}], "issued": {"date-parts": [[2020]]}},
        {"id": "doe2021", "type": "book", "title": "Notes",
        "author": [{"family": "Doe", "given": "John"}], "issued": {"date-parts": [[2021]]}}]"#;

    fn codes(r: Result<String, Vec<model::Diagnostic>>) -> Vec<String> {
        r.expect_err("refused")
            .into_iter()
            .map(|d| d.code)
            .collect()
    }

    /// Plan D1: `content.markdown` renders citations as markers in the
    /// site's style, its keys items of `refs`; E-REF-MISSING without them,
    /// E-EMBED-SYNTAX for a bad target, E-REF-SYNTAX for bad `refs`.
    #[test]
    fn d1_markdown_renders_citations_from_refs() {
        let src = "See ![p. 3](cite:smith2020) ![](cite:doe2021).";
        let apa = markdown_html(src, Profile::Block, Some(SMITH), CitationStyle::Apa).unwrap();
        assert!(
            apa.contains("<span class=\"cite-group\" data-cite-refs=\"doe2021 smith2020\">(<a "),
            "{apa}"
        );
        assert!(!apa.contains("bibliography"), "{apa}");
        let chicago =
            markdown_html(src, Profile::Inline, Some(SMITH), CitationStyle::Chicago).unwrap();
        assert!(
            chicago.contains("data-cite=\"b1\" aria-describedby=\"cite-b1-text\">[b1]</a> <a"),
            "{chicago}"
        );
        let note = markdown_html(src, Profile::Note, Some(SMITH), CitationStyle::Apa).unwrap();
        assert!(note.contains("class=\"cite-group\""), "{note}");
        for p in [Profile::Block, Profile::Inline, Profile::Note] {
            assert_eq!(
                codes(markdown_html(src, p, None, CitationStyle::Apa)),
                ["E-REF-MISSING", "E-REF-MISSING"]
            );
        }
        assert_eq!(
            codes(markdown_html(
                "![](cite:_bad)",
                Profile::Block,
                Some(SMITH),
                CitationStyle::Apa
            )),
            ["E-EMBED-SYNTAX"]
        );
        assert_eq!(
            codes(markdown_html(
                src,
                Profile::Block,
                Some("{}"),
                CitationStyle::Apa
            )),
            ["E-REF-SYNTAX", "E-REF-MISSING", "E-REF-MISSING"]
        );
        // Spec §7.3 "Fragments": the fragment profile checks `refs` too.
        assert_eq!(
            codes(markdown_html(
                src,
                Profile::Fragment,
                Some("{}"),
                CitationStyle::Apa
            )),
            ["E-REF-SYNTAX", "E-REF-MISSING", "E-REF-MISSING"]
        );
        // Without citations, `refs` isn't read.
        assert!(markdown_html("Plain.", Profile::Block, Some("{}"), CitationStyle::Apa).is_ok());
    }

    /// Spec §7.1, §7.3 "Fragments" (TR5, DEC-21; phase 11 decision E):
    /// `content.markdown` in the fragment profile writes each citation as
    /// `<cite>` text with no link, an APA group as one `<cite>`, Chicago
    /// citations one `<cite>` each in the short form, and a transclusion as
    /// `p.tx-ref`; it keeps the block structure.
    #[test]
    fn tr5_markdown_fragment_profile() {
        let src = "See ![p. 3](cite:smith2020) ![](cite:doe2021).\n\n\
                   ![](tx:01jfz3k2q8m4v7x9b2c5d8e1f9#margins)\n\n- one";
        let apa = markdown_html(src, Profile::Fragment, Some(SMITH), CitationStyle::Apa).unwrap();
        assert_eq!(
            apa,
            "<p>See <cite>(Doe, 2021; Smith, 2020, p. 3)</cite>.</p>\n\
             <p class=\"tx-ref\" data-tx-entry=\"01jfz3k2q8m4v7x9b2c5d8e1f9\" \
             data-tx-anchor=\"margins\"></p>\n<ul>\n  <li>one</li>\n</ul>"
        );
        let chicago =
            markdown_html(src, Profile::Fragment, Some(SMITH), CitationStyle::Chicago).unwrap();
        assert!(
            chicago.starts_with(
                "<p>See <cite>(Smith, <i>Margins</i>, 3)</cite> <cite>(Doe, <i>Notes</i>)</cite>.</p>"
            ),
            "{chicago}"
        );
        for html in [&apa, &chicago] {
            for absent in ["class=\"cite", "cite-pop", "<a ", "data-tx-src", "<div"] {
                assert!(!html.contains(absent), "{absent} in {html}");
            }
        }
    }

    /// Spec §7.5, §2: `content.markdown` has no `excerpts` part, so every
    /// `ex:` atom is E-EX-MISSING, in any profile.
    #[test]
    fn ex1_markdown_has_no_excerpts() {
        for p in [
            Profile::Block,
            Profile::Inline,
            Profile::Note,
            Profile::Fragment,
        ] {
            assert_eq!(
                codes(markdown_html(
                    "![](ex:q1)\n\nSee ![](ex:q2).",
                    p,
                    None,
                    CitationStyle::Apa
                )),
                ["E-EX-MISSING", "E-EX-MISSING"]
            );
        }
    }

    /// Plan D1: `content.annotated`'s `refs` join the references part (a
    /// key in both is E-REF-SYNTAX); the citation list and the bibliography
    /// with the pop-up come back apart.
    #[test]
    fn d1_annotated_refs_join_the_part() {
        let parts = |body: &str| {
            vec![
                ("title".to_owned(), "T".to_owned()),
                ("body".to_owned(), body.to_owned()),
            ]
        };
        let e = annotated(
            &parts("See ![](cite:smith2020)."),
            Some(SMITH),
            CitationStyle::Chicago,
        )
        .unwrap();
        let list = e.citations.unwrap_or_default();
        assert!(list.starts_with("  <section class=\"cite-list\""), "{list}");
        let bib = e.bibliography.unwrap_or_default();
        assert!(
            bib.starts_with("  <section class=\"bibliography\""),
            "{bib}"
        );
        assert!(bib.contains("id=\"ref-doe2021\""), "{bib}");
        assert!(
            bib.ends_with(
                "  <div class=\"cite-pop\" id=\"cite-pop\" role=\"tooltip\" \
             aria-hidden=\"true\" hidden></div>"
            ),
            "{bib}"
        );
        let apa = annotated(&parts("No cites."), Some(SMITH), CitationStyle::Apa).unwrap();
        assert!(apa.citations.is_none());
        assert!(apa.bibliography.is_some_and(|b| !b.contains("cite-pop")));
        let mut both = parts("See ![](cite:smith2020).");
        both.push((
            "references".to_owned(),
            "[smith2020]\ntype = \"book\"\n".to_owned(),
        ));
        let ds = annotated(&both, Some(SMITH), CitationStyle::Apa)
            .err()
            .unwrap_or_default();
        assert!(ds.iter().any(|d| d.code == "E-REF-SYNTAX"), "{ds:?}");
    }

    /// Plan D1: `content.bibliography` gives the section in the style, ""
    /// for no items, E-REF-SYNTAX for bad `refs`.
    #[test]
    fn d1_bibliography() {
        let apa = bibliography(SMITH, CitationStyle::Apa).unwrap();
        assert!(apa.contains("<h2 id=\"bib-h\">References</h2>"), "{apa}");
        assert!(apa.contains("<li id=\"ref-smith2020\"><span id=\"reftext-smith2020\">Smith, J. (2020). <i>Margins</i>.</span></li>"), "{apa}");
        assert_eq!(bibliography("[]", CitationStyle::Apa).unwrap(), "");
        let ds = bibliography("[{\"id\": \"x\"}]", CitationStyle::Chicago).unwrap_err();
        assert_eq!(ds[0].code, "E-REF-SYNTAX");
    }

    /// Spec §7.3, N-CITE, N-CITE-GROUP: the model carries the derived
    /// citations (absent without any), and `serialize-entry` ignores them.
    #[test]
    fn n_cite_model_citations_are_derived() {
        let src = "+++\nformat = \"blog-entry/1\"\n+++\n::: title\nT\n:::\n::: body\n\
                   A ![p.  45](cite:smith2020) ![](cite:doe2021). B ![p. 45](cite:smith2020).\n\
                   :::\n::: references\n[smith2020]\ntype = \"book\"\n\n[doe2021]\n\
                   type = \"book\"\n:::\n";
        let parsed: serde_json::Value =
            serde_json::from_str(&super::parse_entry(src).unwrap()).unwrap();
        let model = &parsed["model"];
        assert_eq!(
            model["citations"],
            serde_json::json!({
                "cites": ["b1", "b2", "b1"],
                "list": [
                    {"b": "b1", "key": "smith2020", "locator": "p. 45", "form": "full"},
                    {"b": "b2", "key": "doe2021", "locator": "", "form": "full"},
                ],
                "groups": [[0, 1]],
            })
        );
        let mut changed = model.clone();
        changed["citations"]["cites"] = serde_json::json!(["b9"]);
        let a = super::serialize_entry(&model.to_string()).unwrap();
        let b = super::serialize_entry(&changed.to_string()).unwrap();
        assert_eq!(a, b);
        let plain = super::parse_entry(
            &src.replace("![](cite:doe2021)", "x")
                .replace(" ![p.  45](cite:smith2020)", "")
                .replace(" ![p. 45](cite:smith2020)", ""),
        )
        .unwrap();
        assert!(!plain.contains("\"citations\""), "{plain}");
    }
}
