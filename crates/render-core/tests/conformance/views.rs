//! The case views read from rendered HTML (spec §3.1–§3.4, §5.2): segments,
//! numbers, markers, focus sets, notes and citation groups, the way the
//! oracle's `marker_string`, `focus_sets`, `segment_list` and `note_html`
//! print them, but taken from the markup render-core emits.
//!
//! - A segment is an element with class `ann-seg`: its cover is its
//!   `data-ann`, its path the inline elements between its block and it
//!   (`strong>em`, `a`), its text the `atom_text` of what it holds.
//! - Plain HTML (an entry without annotations, spec §3.1) has no segment
//!   wrappers: there a segment is a run of text under one block and inline
//!   path, and each atom element stands alone.
//! - `sup.ann-mark` is a number; a change of block is ` ¶ `; anchor spans
//!   are ignored.

use std::collections::BTreeMap;

use super::html::{self, Element, Node};
use super::model::{ModelInfo, PILCROW};

/// One segment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    /// Its block, numbered within its part.
    pub block: usize,
    /// The `atom_text` of its atoms.
    pub text: String,
    /// The inline elements around it, outermost first.
    pub path: Vec<String>,
    /// Its `data-ann` IDs.
    pub cover: Vec<String>,
    /// Whether it is an `.ann-seg` element (not plain HTML).
    pub explicit: bool,
    /// Whether it is one atom element that stands alone (plain HTML).
    pub solo: bool,
    /// The citations it holds: index of the first in the body, and count.
    pub cites: Option<(usize, usize)>,
}

/// What a part shows, in document order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// A segment (index into `segments`).
    Seg(usize),
    /// A number `[n]`.
    Number(u32),
}

/// One part's segments and numbers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PartView {
    /// The segments.
    pub segments: Vec<Segment>,
    /// Segments and numbers, in order.
    pub events: Vec<Event>,
}

impl PartView {
    /// `marker_string`: atoms as text, ` ¶ ` between blocks, `[n]` per
    /// number.
    pub fn markers(&self) -> String {
        let mut out = String::new();
        let mut prev = None;
        for e in &self.events {
            match e {
                Event::Seg(i) => {
                    let Some(s) = self.segments.get(*i) else {
                        continue;
                    };
                    if prev.is_some_and(|b| b != s.block) {
                        out.push_str(PILCROW);
                    }
                    prev = Some(s.block);
                    out.push_str(&s.text);
                }
                Event::Number(n) => out.push_str(&format!("[{n}]")),
            }
        }
        out
    }

    /// `segment_list`: `[text, path, cover]` per segment.
    pub fn segment_list(&self) -> Vec<(String, String, Vec<String>)> {
        self.segments
            .iter()
            .map(|s| (s.text.clone(), s.path.join(">"), s.cover.clone()))
            .collect()
    }

    /// The text of the segments `keep` selects, ` ¶ ` between blocks.
    pub fn joined(&self, keep: impl Fn(&Segment) -> bool) -> String {
        let mut out = String::new();
        let mut prev = None;
        for s in self.segments.iter().filter(|s| keep(s)) {
            if prev.is_some_and(|b| b != s.block) {
                out.push_str(PILCROW);
            }
            prev = Some(s.block);
            out.push_str(&s.text);
        }
        out
    }
}

/// Everything read from one article.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Views {
    /// `title`, `subtitle` (if present) and `body`.
    pub parts: BTreeMap<String, PartView>,
    /// Each note's ID and the inner HTML of its `span.ann-note-body`, in
    /// list order.
    pub notes: Vec<(String, String)>,
    /// Citation groups: keys in source order (DEC-15).
    pub cite_groups: Vec<Vec<String>>,
}

impl Views {
    /// `focus_sets`: per annotation, the texts of the segments it covers.
    pub fn focus(&self, ids: &[String]) -> BTreeMap<String, Vec<String>> {
        ids.iter()
            .map(|id| {
                let texts = ["title", "subtitle", "body"]
                    .iter()
                    .filter_map(|p| self.parts.get(*p))
                    .flat_map(|p| p.segments.iter())
                    .filter(|s| s.cover.contains(id))
                    .map(|s| s.text.clone())
                    .collect();
                (id.clone(), texts)
            })
            .collect()
    }

    /// The note IDs in list order.
    pub fn notes_order(&self) -> Vec<String> {
        self.notes.iter().map(|(id, _)| id.clone()).collect()
    }
}

/// How the walker treats an element.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Segment,
    Number,
    Anchor,
    /// An atom that is its own block (code block, display formula,
    /// picture, embed, rule).
    BlockAtom,
    /// An inline atom.
    Atom,
    /// A hard break inside a text run.
    Break,
    Block,
    Inline,
}

/// Block-level tag names.
fn is_block_tag(name: &str) -> bool {
    matches!(
        name,
        "p" | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "ul"
            | "ol"
            | "li"
            | "blockquote"
            | "table"
            | "thead"
            | "tbody"
            | "tfoot"
            | "tr"
            | "td"
            | "th"
            | "div"
            | "figure"
            | "figcaption"
            | "pre"
            | "hr"
            | "header"
            | "aside"
            | "section"
            | "article"
            | "dl"
            | "dt"
            | "dd"
    )
}

fn kind(el: &Element) -> Kind {
    if el.has_class("ann-seg") {
        Kind::Segment
    } else if el.name == "sup" && el.has_class("ann-mark") {
        Kind::Number
    } else if el.name == "span" && el.has_class("anchor") {
        Kind::Anchor
    } else if el.name == "pre"
        || el.name == "figure"
        || el.name == "hr"
        || el.has_class("math-display")
        || el.has_class("tx")
    {
        Kind::BlockAtom
    } else if el.has_class("math")
        || el.name == "code"
        || el.name == "img"
        || (el.name == "a" && el.has_class("cite"))
        || el.has_class("cite-group")
    {
        Kind::Atom
    } else if el.name == "br" {
        Kind::Break
    } else if is_block_tag(&el.name) {
        Kind::Block
    } else {
        Kind::Inline
    }
}

/// Walks one part.
struct Walker<'a> {
    info: &'a ModelInfo,
    /// The next code block (their info strings come from the model).
    code_k: usize,
    /// The next citation.
    cite_k: usize,
    next_block: usize,
    view: PartView,
}

impl Walker<'_> {
    fn fresh(&mut self) -> usize {
        self.next_block += 1;
        self.next_block - 1
    }

    /// `atom_text` of an atom element or of a segment's content.
    fn atom_text(&mut self, el: &Element) -> Result<String, String> {
        if el.has_class("math-display") {
            return Ok(format!("$${}$$", el.text_content()));
        }
        if el.has_class("math-inline") || el.has_class("math") {
            return Ok(format!("${}$", el.text_content()));
        }
        if el.has_class("tx") {
            let entry = el.attr("data-tx-entry").unwrap_or_default();
            let anchor = el.attr("data-tx-anchor").unwrap_or_default();
            return Ok(format!("[tx:{entry}#{anchor}]"));
        }
        if el.name == "figure" && el.has_class("ex") {
            return Ok(format!("[ex:{}]", el.attr("data-ex").unwrap_or_default()));
        }
        if el.has_class("cite-group") {
            let n = el
                .descendants()
                .iter()
                .filter(|e| e.name == "a" && e.has_class("cite"))
                .count();
            return self.cites(n.max(1));
        }
        if el.name == "a" && el.has_class("cite") {
            return self.cites(1);
        }
        match el.name.as_str() {
            "pre" => {
                let info = self
                    .info
                    .code_infos
                    .get(self.code_k)
                    .ok_or("more code blocks in the HTML than in the model")?
                    .clone();
                self.code_k += 1;
                Ok(format!("```{info}\n{}```", el.text_content()))
            }
            "code" => Ok(format!("`{}`", el.text_content())),
            "img" => Ok(format!("![{}]", el.attr("alt").unwrap_or_default())),
            "br" => Ok("\\\n".to_owned()),
            "hr" => Ok("---".to_owned()),
            "figure" => match el.descendants().into_iter().find(|e| e.name == "img") {
                Some(img) => self.atom_text(img),
                None => Err("a figure without an img".to_owned()),
            },
            _ => {
                let mut out = String::new();
                for child in &el.children {
                    match child {
                        Node::Text(t) => out.push_str(t),
                        Node::Comment(_) => {}
                        Node::Element(c) if c.name == "span" && c.has_class("anchor") => {}
                        Node::Element(c) if c.has_class("ann-mark") || c.has_class("ann-seg") => {
                            return Err(format!(
                                "a <{}> nested inside a segment: {:?}",
                                c.name,
                                c.attr("class").unwrap_or_default()
                            ));
                        }
                        Node::Element(c) => out.push_str(&self.atom_text(c)?),
                    }
                }
                Ok(out)
            }
        }
    }

    /// The next `n` citations, with what lies between them in the model.
    fn cites(&mut self, n: usize) -> Result<String, String> {
        let first = self.cite_k;
        self.cite_k += n;
        self.info
            .cite_run(first, first + n - 1)
            .ok_or_else(|| "more citations in the HTML than in the model".to_owned())
    }

    fn push_seg(&mut self, seg: Segment) {
        self.view.events.push(Event::Seg(self.view.segments.len()));
        self.view.segments.push(seg);
    }

    /// Text outside any segment (plain HTML): extends the current run.
    fn push_text(&mut self, block: usize, path: &[String], text: &str) {
        if let Some(Event::Seg(i)) = self.view.events.last()
            && let Some(s) = self.view.segments.get_mut(*i)
            && !s.explicit
            && !s.solo
            && s.block == block
            && s.path == path
        {
            s.text.push_str(text);
            return;
        }
        self.push_seg(Segment {
            block,
            text: text.to_owned(),
            path: path.to_vec(),
            cover: Vec::new(),
            explicit: false,
            solo: false,
            cites: None,
        });
    }

    fn walk(&mut self, el: &Element, block: usize, path: &mut Vec<String>) -> Result<(), String> {
        let has_blocks = el.child_elements().any(|c| is_block_tag(&c.name));
        for child in &el.children {
            let c = match child {
                Node::Comment(_) => continue,
                Node::Text(t) => {
                    if !(has_blocks && t.trim().is_empty()) {
                        self.push_text(block, path, t);
                    }
                    continue;
                }
                Node::Element(c) => c,
            };
            match kind(c) {
                Kind::Segment => {
                    let cites_before = self.cite_k;
                    let text = self.atom_text(c)?;
                    let n = self.cite_k - cites_before;
                    let cover = c
                        .attr("data-ann")
                        .map(|a| a.split_ascii_whitespace().map(str::to_owned).collect())
                        .unwrap_or_default();
                    self.push_seg(Segment {
                        block,
                        text,
                        path: path.clone(),
                        cover,
                        explicit: true,
                        solo: false,
                        cites: (n > 0).then_some((cites_before, n)),
                    });
                }
                Kind::Number => {
                    let t = c.text_content();
                    let n = t
                        .trim()
                        .parse::<u32>()
                        .map_err(|_| format!("a number that isn't one: {t:?}"))?;
                    self.view.events.push(Event::Number(n));
                }
                Kind::Anchor => {
                    if !c.children.is_empty() {
                        return Err("an anchor span with content".to_owned());
                    }
                }
                Kind::Atom | Kind::BlockAtom => {
                    let b = if kind(c) == Kind::BlockAtom {
                        self.fresh()
                    } else {
                        block
                    };
                    let cites_before = self.cite_k;
                    let text = self.atom_text(c)?;
                    let n = self.cite_k - cites_before;
                    self.push_seg(Segment {
                        block: b,
                        text,
                        path: path.clone(),
                        cover: Vec::new(),
                        explicit: false,
                        solo: true,
                        cites: (n > 0).then_some((cites_before, n)),
                    });
                }
                Kind::Break => self.push_text(block, path, "\\\n"),
                Kind::Block => {
                    let b = self.fresh();
                    self.walk(c, b, &mut Vec::new())?;
                }
                Kind::Inline => {
                    path.push(c.name.clone());
                    self.walk(c, block, path)?;
                    path.pop();
                }
            }
        }
        Ok(())
    }
}

fn find<'a>(all: &[&'a Element], name: &str, class: &str) -> Option<&'a Element> {
    all.iter()
        .copied()
        .find(|e| e.name == name && e.has_class(class))
}

/// Reads the views from an article's HTML. `info` supplies what the markup
/// doesn't carry (code block info strings, citation keys).
pub fn derive(source: &str, info: &ModelInfo) -> Result<Views, String> {
    let forest = html::parse(source)?;
    let all = html::all_elements(&forest);
    let mut views = Views::default();
    let mut walker = Walker {
        info,
        code_k: 0,
        cite_k: 0,
        next_block: 0,
        view: PartView::default(),
    };
    let roots = [
        ("title", find(&all, "h1", "entry-title")),
        ("subtitle", find(&all, "p", "entry-subtitle")),
        ("body", find(&all, "div", "entry-body")),
    ];
    for (part, root) in roots {
        let Some(root) = root else {
            if part == "subtitle" {
                continue;
            }
            return Err(format!("no {part} element in the HTML"));
        };
        walker.next_block = 0;
        walker.view = PartView::default();
        let block = walker.fresh();
        walker.walk(root, block, &mut Vec::new())?;
        views
            .parts
            .insert(part.to_owned(), std::mem::take(&mut walker.view));
    }
    if let Some(body) = views.parts.get("body") {
        for s in &body.segments {
            if let Some((first, n)) = s.cites
                && n > 1
            {
                let keys = (first..first + n)
                    .filter_map(|k| info.cites.get(k).map(|c| c.key.clone()))
                    .collect();
                views.cite_groups.push(keys);
            }
        }
    }
    if let Some(aside) = find(&all, "aside", "ann-notes") {
        for li in aside.descendants() {
            let Some(id) = li.attr("data-ann-note") else {
                continue;
            };
            let body = li
                .descendants()
                .into_iter()
                .find(|e| e.name == "span" && e.has_class("ann-note-body"))
                .ok_or_else(|| format!("note {id:?} has no span.ann-note-body"))?;
            let inner = source
                .get(body.inner.0..body.inner.1)
                .ok_or("a note body outside the HTML")?;
            views.notes.push((id.to_owned(), inner.to_owned()));
        }
    }
    Ok(views)
}
