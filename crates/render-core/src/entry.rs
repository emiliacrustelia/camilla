//! The entry model JSON that `editor.parse-entry` returns and
//! `editor.serialize-entry` takes (spec §4.6, §7.7; DEC-8, DEC-21; phase 08
//! decision B). `docs/dev/entry-model.md` is the contract.
//!
//! The model holds content and annotation coverage, never syntax: render-core
//! owns every spelling ([`crate::write`]).

use std::borrow::Borrow;
use std::cell::{OnceCell, RefCell};
use std::collections::BTreeMap;
use std::ops::Deref;
use std::rc::Rc;

use serde::{Deserialize, Serialize, Serializer};

// `Inline` and `Block` are read by hand-written code in `crate::entry_de`
// (04 M9, DEC-24); the types inside them are never read on their own.

use crate::annotate::segments::{self, Leaf};
use crate::annotate::{BlockRef, Covers, Doc, PartDoc, ex_dest, is_block_atom, tx_dest};
use crate::envelope::PartName;
use crate::markdown::{self, Align, AtomKind, BlockKind, Markdown, NodeKind};

/// `E-MODEL`: model JSON that doesn't fit the shapes of
/// `docs/dev/entry-model.md`, or a model or entry that can't be written so
/// that it reads back the same (phase 08 decision B).
pub const E_MODEL: &str = "E-MODEL";

fn is_false(b: &bool) -> bool {
    !*b
}

/// The IDs over an item: annotations in number order, or range anchors by
/// ID. Written as a JSON array (`docs/dev/entry-model.md`).
///
/// A list is shared, never copied: [`from_doc`] builds one per cover set,
/// and every item under that set holds it, so an item costs the same
/// however many annotations cover it (04 M9; DEC-24's known limit, where
/// 8 nested annotations over half a million items, each with its own
/// lists, exhausted the memory budget). An empty list allocates nothing.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Ids(Option<Rc<[String]>>);

impl Ids {
    /// Whether the list is empty.
    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }
}

impl From<Vec<String>> for Ids {
    fn from(ids: Vec<String>) -> Self {
        Self((!ids.is_empty()).then(|| Rc::from(ids)))
    }
}

impl Deref for Ids {
    type Target = [String];

    fn deref(&self) -> &[String] {
        self.0.as_deref().unwrap_or_default()
    }
}

impl std::fmt::Debug for Ids {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

impl Serialize for Ids {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(self.iter())
    }
}

/// An inline element around an item (outermost first in its `marks`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mark {
    /// `**…**` (`strong`).
    Bold,
    /// `*…*` (`em`).
    Italic,
    /// `~~…~~` (`del`).
    Strike,
    /// An inline link; the item's `link` gives its destination.
    Link,
}

/// An inline link's destination and title.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Link {
    /// The destination, decoded.
    pub href: String,
    /// The title; empty when none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
}

/// What every inline item may carry: its elements, its link, the
/// annotations and range anchors that cover it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Common {
    /// Inline elements around the item, outermost first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub marks: Vec<Mark>,
    /// The enclosing link, when `marks` holds `link` (boxed: most items
    /// have none, and every item pays for the field's size, 04 M9).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<Box<Link>>,
    /// Annotation IDs covering the item, in number order (shared).
    #[serde(skip_serializing_if = "Ids::is_empty")]
    pub ann: Ids,
    /// Range anchors covering the item, by ID (shared).
    #[serde(skip_serializing_if = "Ids::is_empty")]
    pub anchors: Ids,
}

/// A run of characters (one atom each, decoded; `"\n"` is a soft break).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Text {
    /// The characters.
    pub text: String,
    /// Elements and coverage.
    #[serde(flatten)]
    pub common: Common,
}

/// An inline atom other than text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Atom {
    /// `$…$` or `$$…$$`; `tex` is the text between the delimiters, verbatim.
    Math {
        /// The TeX.
        tex: String,
        /// `$$…$$`.
        #[serde(default, skip_serializing_if = "is_false")]
        display: bool,
        /// Elements and coverage.
        #[serde(flatten)]
        common: Common,
    },
    /// A code span (AN16); line endings read as spaces.
    Code {
        /// The code.
        text: String,
        /// Elements and coverage.
        #[serde(flatten)]
        common: Common,
    },
    /// An image that isn't alone in its paragraph.
    Image {
        /// The destination, decoded.
        src: String,
        /// The alt text as written.
        alt: String,
        /// The title; empty when none.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        title: String,
        /// Elements and coverage.
        #[serde(flatten)]
        common: Common,
    },
    /// A citation `![locator](cite:key)` (spec §7.3).
    Citation {
        /// The reference key.
        key: String,
        /// The locator as written.
        locator: String,
        /// Elements and coverage.
        #[serde(flatten)]
        common: Common,
    },
    /// A hard line break, written `\` and a line feed (two atoms).
    HardBreak {
        /// Elements and coverage.
        #[serde(flatten)]
        common: Common,
    },
    /// A raw HTML tag.
    Html {
        /// The tag as written.
        raw: String,
        /// Elements and coverage.
        #[serde(flatten)]
        common: Common,
    },
    /// An autolink; `raw` is the text between `<` and `>`.
    Autolink {
        /// The link text.
        raw: String,
        /// Elements and coverage.
        #[serde(flatten)]
        common: Common,
    },
}

/// One inline item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum Inline {
    /// Any atom but text (tried first: it has a `type`). Boxed, so that a
    /// text item is not as large as the largest atom (04 M9).
    Atom(Box<Atom>),
    /// Text.
    Text(Text),
}

impl Inline {
    /// Its elements and coverage.
    pub fn common(&self) -> &Common {
        match self {
            Inline::Text(t) => &t.common,
            Inline::Atom(a) => match a.as_ref() {
                Atom::Math { common, .. }
                | Atom::Code { common, .. }
                | Atom::Image { common, .. }
                | Atom::Citation { common, .. }
                | Atom::HardBreak { common }
                | Atom::Html { common, .. }
                | Atom::Autolink { common, .. } => common,
            },
        }
    }
}

/// A table column's alignment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColumnAlign {
    /// `:--`.
    Left,
    /// `:-:`.
    Center,
    /// `--:`.
    Right,
}

/// Coverage of a block atom: the annotations and range anchors over it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Cover {
    /// Annotation IDs, in number order (always present on block atoms).
    pub ann: Ids,
    /// Range anchors, by ID.
    #[serde(skip_serializing_if = "Ids::is_empty")]
    pub anchors: Ids,
}

/// The kinds of block.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BlockKindJson {
    /// A paragraph.
    Paragraph {
        /// Its content.
        content: Vec<Inline>,
    },
    /// A heading, levels 1–6 (`#` renders as `h2`, phase 08 decision E).
    Heading {
        /// 1–6.
        level: u8,
        /// Its content.
        content: Vec<Inline>,
    },
    /// A bullet list.
    BulletList {
        /// No blank lines between items.
        tight: bool,
        /// Each item's blocks.
        items: Vec<Vec<Block>>,
        /// Each item's task state, when any item has one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        checked: Option<Vec<Option<bool>>>,
    },
    /// An ordered list.
    OrderedList {
        /// The first number.
        start: u64,
        /// No blank lines between items.
        tight: bool,
        /// Each item's blocks.
        items: Vec<Vec<Block>>,
        /// Each item's task state, when any item has one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        checked: Option<Vec<Option<bool>>>,
    },
    /// A block quote.
    Blockquote {
        /// Its blocks.
        content: Vec<Block>,
    },
    /// A GFM table; row 0 is the header.
    Table {
        /// Each column's alignment.
        align: Vec<Option<ColumnAlign>>,
        /// Rows of cells of inline content.
        rows: Vec<Vec<Vec<Inline>>>,
    },
    /// A fenced code block (AN16).
    CodeBlock {
        /// The info string.
        info: String,
        /// The code, each line ending in a line feed.
        text: String,
        /// Coverage.
        #[serde(flatten)]
        cover: Cover,
    },
    /// A display formula alone in its paragraph; `tex` verbatim.
    DisplayMath {
        /// The TeX between the `$$`s.
        tex: String,
        /// Coverage.
        #[serde(flatten)]
        cover: Cover,
    },
    /// An image alone in its paragraph.
    Picture {
        /// The destination, decoded.
        src: String,
        /// The alt text as written.
        alt: String,
        /// The title; empty when none.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        title: String,
        /// Coverage.
        #[serde(flatten)]
        cover: Cover,
    },
    /// A thematic break.
    Rule {
        /// Coverage.
        #[serde(flatten)]
        cover: Cover,
    },
    /// An HTML block, as written.
    HtmlBlock {
        /// The HTML.
        raw: String,
        /// Coverage.
        #[serde(flatten)]
        cover: Cover,
    },
    /// `![](tx:ENTRY#ANCHOR)` (spec §7.2).
    Transclusion {
        /// The source entry's ID.
        entry: String,
        /// The anchor in it.
        anchor_ref: String,
        /// Coverage.
        #[serde(flatten)]
        cover: Cover,
    },
    /// `![](ex:ID)` (spec §7.5).
    Excerpt {
        /// The capture ID.
        capture: String,
        /// Coverage.
        #[serde(flatten)]
        cover: Cover,
    },
}

/// A block and its block anchor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Block {
    /// The block.
    #[serde(flatten)]
    pub kind: BlockKindJson,
    /// A block anchor naming this block (spec §7.1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor_block: Option<String>,
}

/// An anchor's kind (derived).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnchorInfo {
    /// `range` or `block`.
    pub kind: String,
}

/// One b-number of the derived [`Citations`] (N-CITE, B5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CitationNote {
    /// `b1`, `b2`, …
    pub b: String,
    /// The reference key.
    pub key: String,
    /// The normalized locator (spec §7.3); empty for none.
    pub locator: String,
    /// `full` for a source's first b-number, else `short`.
    pub form: String,
}

/// Derived: the body's citations (spec §7.3; N-CITE, N-CITE-GROUP). The
/// same in every style; the markup doesn't carry them all (APA shows no
/// b-numbers, and a Chicago group shows no segment without annotations).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Citations {
    /// Each citation's b-number, in body order.
    pub cites: Vec<String>,
    /// The b-numbers in order (the Chicago citation list).
    pub list: Vec<CitationNote>,
    /// Adjacent-citation groups: the first and last citation, as indices
    /// into `cites` (DEC-15).
    pub groups: Vec<[usize; 2]>,
}

impl Citations {
    /// Whether the body has no citation.
    pub fn is_empty(&self) -> bool {
        self.cites.is_empty()
    }

    /// The derived citations of a valid analysed entry.
    fn of(doc: &Doc) -> Self {
        let n = &doc.cites;
        let index: BTreeMap<usize, usize> = n
            .atoms
            .iter()
            .enumerate()
            .map(|(k, c)| (c.atom, k))
            .collect();
        let index_of = |atom: usize| index.get(&atom).copied();
        let groups = doc
            .part(PartName::Body)
            .map(|p| {
                p.cite_groups
                    .iter()
                    .filter_map(|(&first, &last)| Some([index_of(first)?, index_of(last)?]))
                    .collect()
            })
            .unwrap_or_default();
        Self {
            cites: n.atoms.iter().map(|c| format!("b{}", c.b + 1)).collect(),
            list: n
                .list
                .iter()
                .enumerate()
                .map(|(k, x)| CitationNote {
                    b: format!("b{}", k + 1),
                    key: x.key.clone(),
                    locator: x.locator.clone(),
                    form: match x.form {
                        crate::cite::Form::Full => "full",
                        crate::cite::Form::Short => "short",
                    }
                    .to_owned(),
                })
                .collect(),
            groups,
        }
    }
}

/// The entry model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Model {
    /// The TOML between the `+++` lines, without the final line feed.
    pub front_matter: Option<String>,
    /// The title.
    pub title: Vec<Inline>,
    /// The subtitle; empty when absent.
    #[serde(default)]
    pub subtitle: Vec<Inline>,
    /// The body.
    pub body: Vec<Block>,
    /// Note ID to note content.
    #[serde(default)]
    pub notes: BTreeMap<String, Vec<Inline>>,
    /// Derived: annotation numbers.
    #[serde(default)]
    pub numbers: BTreeMap<String, usize>,
    /// Derived: anchors and their kinds.
    #[serde(default)]
    pub anchors: BTreeMap<String, AnchorInfo>,
    /// Derived: the body's citations; absent without any.
    #[serde(default, skip_serializing_if = "Citations::is_empty")]
    pub citations: Citations,
    /// The `references` part, verbatim.
    #[serde(default)]
    pub references: Option<String>,
    /// The `excerpts` part, verbatim.
    #[serde(default)]
    pub excerpts: Option<String>,
}

/// The model of a valid analysed entry.
pub fn from_doc(doc: &Doc) -> Model {
    let empty = Vec::new;
    let part = |name: PartName| doc.part(name);
    let title = part(PartName::Title).map_or_else(empty, |p| Builder::new(p, doc).root_inline());
    let subtitle =
        part(PartName::Subtitle).map_or_else(empty, |p| Builder::new(p, doc).root_inline());
    let body = part(PartName::Body).map_or_else(Vec::new, |p| Builder::new(p, doc).blocks(None));
    let notes = doc
        .notes
        .iter()
        .map(|n| {
            let p = PartDoc::plain(PartName::Notes, &n.content, n.md.clone());
            (n.id.clone(), Builder::bare(&p).root_inline())
        })
        .collect();
    let anchors = doc
        .anchors
        .iter()
        .map(|(id, x)| {
            let kind = if x.block.is_some() { "block" } else { "range" };
            (
                id.clone(),
                AnchorInfo {
                    kind: kind.to_owned(),
                },
            )
        })
        .collect();
    Model {
        front_matter: doc.front_matter.clone(),
        title,
        subtitle,
        body,
        notes,
        numbers: doc.numbers.clone(),
        anchors,
        citations: Citations::of(doc),
        references: doc.references.clone(),
        excerpts: doc.excerpts.clone(),
    }
}

/// What an atom's [`Common`] depends on: its innermost inline node, its
/// annotation cover set and its range anchor set.
type CommonKey = (Option<usize>, u32, u32);

/// Builds model items from one part.
struct Builder<'a> {
    part: &'a PartDoc,
    /// The items' annotation lists, one per cover set of the part.
    ann_lists: Lists<&'a Covers>,
    /// The items' range anchor lists, by ID, one per set of the range
    /// anchors over each atom (shared sets, as cover sets).
    anchor_lists: Lists<Covers>,
    block_ids: BTreeMap<BlockRef, String>,
    /// The part's children index, built on first use.
    kids: OnceCell<Kids>,
}

/// The shared [`Ids`] of one [`Covers`], which it holds, so that its
/// lists can't be asked for by another part's sets: built once per set, or
/// per pair of sets for a hard break, and cloned (a reference count) into
/// each item (04 M9). Sets number at most twice the spans plus one, and a
/// hard break's two atoms are adjacent, so this holds a bounded number of
/// lists, whatever the part's length.
struct Lists<C> {
    covers: C,
    of_set: RefCell<BTreeMap<u32, Ids>>,
    of_pair: RefCell<BTreeMap<(u32, u32), Ids>>,
}

impl<C: Borrow<Covers>> Lists<C> {
    fn new(covers: C) -> Self {
        Self {
            covers,
            of_set: RefCell::default(),
            of_pair: RefCell::default(),
        }
    }

    fn covers(&self) -> &Covers {
        self.covers.borrow()
    }

    /// The IDs covering atom `a`.
    fn of(&self, a: usize) -> Ids {
        let covers = self.covers();
        let k = covers.set_of(a);
        self.of_set
            .borrow_mut()
            .entry(k)
            .or_insert_with(|| Ids::from(covers.owned(a)))
            .clone()
    }

    /// The IDs covering atom `a` or atom `b` (a hard break's two atoms).
    fn union(&self, a: usize, b: usize) -> Ids {
        let covers = self.covers();
        let pair = (covers.set_of(a), covers.set_of(b));
        if pair.0 == pair.1 {
            return self.of(a);
        }
        self.of_pair
            .borrow_mut()
            .entry(pair)
            .or_insert_with(|| Ids::from(covers.owned_union(a, b)))
            .clone()
    }
}

/// Each container's children in one part, built in one pass, so that
/// listing a container's children doesn't scan the whole part (04 M9: a
/// long list was quadratic).
#[derive(Default)]
struct Kids {
    /// Block nodes by parent (`None`: the body), in node order.
    nodes: BTreeMap<Option<usize>, Vec<usize>>,
    /// Block atoms by containing block node, in atom order.
    atoms: BTreeMap<Option<usize>, Vec<usize>>,
    /// Runs of inline atoms whose nearest block node is the key, in order.
    runs: BTreeMap<usize, Vec<(usize, usize)>>,
}

impl Kids {
    fn build(md: &Markdown) -> Self {
        let mut k = Kids::default();
        for (n, node) in md.nodes.iter().enumerate() {
            if !node.kind.is_inline() {
                k.nodes.entry(node.parent).or_default().push(n);
            }
        }
        for (i, a) in md.atoms.iter().enumerate() {
            if is_block_atom(a.kind) {
                k.atoms.entry(container(md, i)).or_default().push(i);
            } else if let Leaf::Node(c) = segments::leaf_of(md, i) {
                let runs = k.runs.entry(c).or_default();
                match runs.last_mut() {
                    Some((_, end)) if *end == i => *end = i + 1,
                    _ => runs.push((i, i + 1)),
                }
            }
        }
        k
    }
}

impl<'a> Builder<'a> {
    fn bare(part: &'a PartDoc) -> Self {
        Self {
            part,
            ann_lists: Lists::new(&part.cover),
            anchor_lists: Lists::new(Covers::default()),
            block_ids: BTreeMap::new(),
            kids: OnceCell::new(),
        }
    }

    fn kids(&self) -> &Kids {
        self.kids.get_or_init(|| Kids::build(self.md()))
    }

    fn new(part: &'a PartDoc, doc: &Doc) -> Self {
        let mut b = Self::bare(part);
        let mut names = Vec::new();
        let mut spans = Vec::new();
        for (id, x) in &doc.anchors {
            if x.part != part.name {
                continue;
            }
            match x.block {
                Some(r) => {
                    b.block_ids.insert(r, id.clone());
                }
                None => {
                    names.push(id.clone());
                    spans.push((x.gs, x.ge));
                }
            }
        }
        b.anchor_lists = Lists::new(Covers::build(part.md.atoms.len(), names, &spans));
        b
    }

    fn md(&self) -> &Markdown {
        &self.part.md
    }

    fn cover(&self, a: usize) -> Cover {
        Cover {
            ann: self.ann_lists.of(a),
            anchors: self.anchor_lists.of(a),
        }
    }

    /// What an atom's [`Common`] depends on: its innermost inline node (so
    /// its marks and link) and its two cover sets.
    fn common_key(&self, a: usize) -> CommonKey {
        (
            self.md().atom_node.get(a).copied().flatten(),
            self.part.cover.set_of(a),
            self.anchor_lists.covers().set_of(a),
        )
    }

    fn common(&self, a: usize) -> Common {
        let md = self.md();
        let mut marks = Vec::new();
        let mut link = None;
        // Nested elements of one kind (`*_a_*`) count once, as in the
        // editor, whose mark sets hold each mark once.
        let add = |marks: &mut Vec<Mark>, m: Mark| {
            if !marks.contains(&m) {
                marks.push(m);
            }
        };
        for n in segments::path_of(md, a) {
            match md.nodes.get(n).map(|x| &x.kind) {
                Some(NodeKind::Strong) => add(&mut marks, Mark::Bold),
                Some(NodeKind::Emphasis) => add(&mut marks, Mark::Italic),
                Some(NodeKind::Strikethrough) => add(&mut marks, Mark::Strike),
                Some(NodeKind::Link(target)) if link.is_none() => {
                    add(&mut marks, Mark::Link);
                    link = Some(Box::new(Link {
                        href: target.dest.clone(),
                        title: target.title.clone(),
                    }));
                }
                _ => {}
            }
        }
        let c = self.cover(a);
        Common {
            marks,
            link,
            ann: c.ann,
            anchors: c.anchors,
        }
    }

    /// The title, subtitle or a note: every atom, inline.
    fn root_inline(&self) -> Vec<Inline> {
        self.inlines(0..self.md().atoms.len(), false)
    }

    /// Inline items for atoms `range`. In a heading, a soft break reads as
    /// a space (ATX headings are one line).
    fn inlines(&self, range: std::ops::Range<usize>, heading: bool) -> Vec<Inline> {
        let md = self.md();
        let clean = self.part.clean();
        let mut out: Vec<Inline> = Vec::new();
        // Atoms in a run share their key: build `Common` once per run
        // (04 M9: a long text under many spans costs one item, not one per
        // character).
        let mut cached: Option<(CommonKey, Common)> = None;
        // The key of the text item `out` ends with, if it does.
        let mut open_text: Option<CommonKey> = None;
        for i in range {
            let Some(a) = md.atoms.get(i) else { break };
            let slice = clean.get(a.start..a.end).unwrap_or_default();
            let hard = md.hard_breaks.contains(&a.start);
            let text: Option<String> = match a.kind {
                AtomKind::Char if hard => continue, // the `\` of a hard break
                AtomKind::Char => Some(slice.to_owned()),
                AtomKind::Escape => Some(slice.get(1..).unwrap_or_default().to_owned()),
                AtomKind::Entity => Some(md.entity_text(a.start).unwrap_or(slice).to_owned()),
                AtomKind::SoftBreak if hard => None,
                AtomKind::SoftBreak if heading => Some(" ".to_owned()),
                AtomKind::SoftBreak => Some("\n".to_owned()),
                _ => None,
            };
            let key = self.common_key(i);
            if let Some(t) = &text
                && open_text == Some(key)
                && let Some(Inline::Text(prev)) = out.last_mut()
            {
                prev.text.push_str(t);
                continue;
            }
            let common = match &cached {
                Some((k, c)) if *k == key => c.clone(),
                _ => {
                    let c = self.common(i);
                    cached = Some((key, c.clone()));
                    c
                }
            };
            if let Some(t) = text {
                if let Some(Inline::Text(prev)) = out.last_mut()
                    && prev.common == common
                {
                    prev.text.push_str(&t);
                } else {
                    out.push(Inline::Text(Text { text: t, common }));
                }
                open_text = Some(key);
                continue;
            }
            open_text = None;
            let atom = match a.kind {
                AtomKind::SoftBreak => {
                    // One item for the break's two atoms (its `\` and its
                    // line ending): it keeps whatever covers either.
                    let mut common = common;
                    let backslash = i.checked_sub(1).filter(|&b| {
                        md.atoms.get(b).is_some_and(|x| {
                            x.kind == AtomKind::Char && md.hard_breaks.contains(&x.start)
                        })
                    });
                    if let Some(b) = backslash {
                        common.ann = self.ann_lists.union(b, i);
                        common.anchors = self.anchor_lists.union(b, i);
                    }
                    Atom::HardBreak { common }
                }
                AtomKind::InlineMath | AtomKind::DisplayMath => Atom::Math {
                    tex: md.formula_tex(clean, i).into_owned(),
                    display: a.kind == AtomKind::DisplayMath,
                    common,
                },
                AtomKind::CodeSpan => Atom::Code {
                    text: markdown::code_span_text(&md.unprefixed(clean, i, slice))
                        .replace('\n', " "),
                    common,
                },
                AtomKind::Image | AtomKind::Embed => {
                    let (src, alt, title) = self.image(i);
                    Atom::Image {
                        src,
                        alt,
                        title,
                        common,
                    }
                }
                AtomKind::Cite => {
                    let (src, alt, _) = self.image(i);
                    Atom::Citation {
                        key: src.strip_prefix("cite:").unwrap_or(&src).to_owned(),
                        locator: alt,
                        common,
                    }
                }
                AtomKind::InlineHtml => Atom::Html {
                    raw: md.unprefixed(clean, i, slice).into_owned(),
                    common,
                },
                AtomKind::Autolink => Atom::Autolink {
                    raw: slice
                        .get(1..slice.len().saturating_sub(1))
                        .unwrap_or_default()
                        .to_owned(),
                    common,
                },
                _ => continue,
            };
            out.push(Inline::Atom(Box::new(atom)));
        }
        out.shrink_to_fit();
        out
    }

    /// An image atom's destination (as written for `cite:`, `tx:` and
    /// `ex:`), alt text as written, and title.
    fn image(&self, a: usize) -> (String, String, String) {
        let md = self.md();
        let Some(img) = md.image(a) else {
            return Default::default();
        };
        let kind = md.atoms.get(a).map(|x| x.kind);
        let src = match kind {
            Some(AtomKind::Cite | AtomKind::Embed) => {
                img.raw_dest.clone().unwrap_or_else(|| img.dest.clone())
            }
            _ => img.dest.clone(),
        };
        let alt = md.image_alt(self.part.clean(), a).into_owned();
        (src, alt, img.title.clone())
    }

    /// The children of a container (`None`: the body), as blocks.
    fn blocks(&self, of: Option<usize>) -> Vec<Block> {
        let md = self.md();
        let index = self.kids();
        let mut kids: Vec<(usize, Kid)> = Vec::new();
        for &n in index.nodes.get(&of).into_iter().flatten() {
            let start = md.nodes.get(n).map_or(0, |x| x.start);
            kids.push((start, Kid::Node(n)));
        }
        for &i in index.atoms.get(&of).into_iter().flatten() {
            kids.push((atom_start(md, i), Kid::Atom(i)));
        }
        // Inline atoms directly in a container (a tight list item) form a
        // paragraph in the model.
        if let Some(c) = of {
            for &(s, e) in index.runs.get(&c).into_iter().flatten() {
                kids.push((atom_start(md, s), Kid::Run(s, e)));
            }
        }
        kids.sort_by_key(|(s, _)| *s);
        kids.into_iter().filter_map(|(_, k)| self.kid(k)).collect()
    }

    fn kid(&self, k: Kid) -> Option<Block> {
        let md = self.md();
        let (kind, anchor_block) = match k {
            Kid::Run(s, e) => (
                BlockKindJson::Paragraph {
                    content: self.inlines(s..e, false),
                },
                None,
            ),
            Kid::Atom(i) => {
                let a = md.atoms.get(i)?;
                let clean = self.part.clean();
                let cover = self.cover(i);
                let kind = match a.kind {
                    AtomKind::CodeBlock => {
                        let c = md.code_block(i);
                        BlockKindJson::CodeBlock {
                            info: c.map(|c| c.info.clone()).unwrap_or_default(),
                            text: c.map(|c| c.text.clone()).unwrap_or_default(),
                            cover,
                        }
                    }
                    AtomKind::ThematicBreak => BlockKindJson::Rule { cover },
                    _ => BlockKindJson::HtmlBlock {
                        raw: md
                            .unprefixed(clean, i, clean.get(a.start..a.end).unwrap_or_default())
                            .into_owned(),
                        cover,
                    },
                };
                (kind, self.block_ids.get(&BlockRef::Atom(i)).cloned())
            }
            Kid::Node(n) => (
                self.node(n)?,
                self.block_ids.get(&BlockRef::Node(n)).cloned(),
            ),
        };
        Some(Block { kind, anchor_block })
    }

    fn node(&self, n: usize) -> Option<BlockKindJson> {
        let md = self.md();
        let node = md.nodes.get(n)?;
        let atoms = self.part.block_atoms(BlockRef::Node(n));
        Some(match &node.kind {
            // A paragraph with no atoms (only an empty link, `[](…)`) has
            // nothing to write: the model leaves it out.
            NodeKind::Paragraph if atoms.is_empty() => return None,
            NodeKind::Paragraph => {
                if let Some(b) = self.derived(atoms.clone()) {
                    return Some(b);
                }
                BlockKindJson::Paragraph {
                    content: self.inlines(atoms, false),
                }
            }
            NodeKind::Heading(level) => BlockKindJson::Heading {
                level: *level,
                content: self.inlines(atoms, true),
            },
            NodeKind::BlockQuote => BlockKindJson::Blockquote {
                content: self.blocks(Some(n)),
            },
            NodeKind::List(start) => {
                let items: Vec<usize> = self.child_nodes(n);
                // Loose when an item holds a paragraph the model keeps.
                let tight = !items.iter().any(|&i| {
                    self.child_nodes(i).iter().any(|&c| {
                        md.nodes
                            .get(c)
                            .is_some_and(|x| x.kind == NodeKind::Paragraph)
                            && !self.part.block_atoms(BlockRef::Node(c)).is_empty()
                    })
                });
                let checked: Vec<Option<bool>> = items
                    .iter()
                    .map(|&i| match md.nodes.get(i).map(|x| &x.kind) {
                        Some(NodeKind::Item { task }) => *task,
                        _ => None,
                    })
                    .collect();
                let checked = checked.iter().any(Option::is_some).then_some(checked);
                let items = items.iter().map(|&i| self.blocks(Some(i))).collect();
                match start {
                    Some(start) => BlockKindJson::OrderedList {
                        start: *start,
                        tight,
                        items,
                        checked,
                    },
                    None => BlockKindJson::BulletList {
                        tight,
                        items,
                        checked,
                    },
                }
            }
            NodeKind::Table(align) => {
                let align = align
                    .iter()
                    .map(|a| match a {
                        Align::None => None,
                        Align::Left => Some(ColumnAlign::Left),
                        Align::Center => Some(ColumnAlign::Center),
                        Align::Right => Some(ColumnAlign::Right),
                    })
                    .collect();
                let rows = self
                    .child_nodes(n)
                    .into_iter()
                    .map(|r| {
                        self.child_nodes(r)
                            .into_iter()
                            .map(|c| self.inlines(self.part.block_atoms(BlockRef::Node(c)), false))
                            .collect()
                    })
                    .collect();
                BlockKindJson::Table { align, rows }
            }
            _ => return None,
        })
    }

    /// A paragraph that is only a picture, a display formula or an embed,
    /// with no element around it.
    fn derived(&self, atoms: std::ops::Range<usize>) -> Option<BlockKindJson> {
        let md = self.md();
        if atoms.len() != 1 {
            return None;
        }
        let a = atoms.start;
        let b = md.blocks.iter().find(|b| b.atom == a)?;
        if !segments::path_of(md, a).is_empty() {
            return None;
        }
        let cover = self.cover(a);
        Some(match b.kind {
            BlockKind::Picture => {
                let (src, alt, title) = self.image(a);
                BlockKindJson::Picture {
                    src,
                    alt,
                    title,
                    cover,
                }
            }
            BlockKind::DisplayMath => BlockKindJson::DisplayMath {
                tex: md.formula_tex(self.part.clean(), a).into_owned(),
                cover,
            },
            BlockKind::Embed => {
                let (src, _, _) = self.image(a);
                if let Some((entry, anchor)) = tx_dest(&src) {
                    BlockKindJson::Transclusion {
                        entry: entry.to_owned(),
                        anchor_ref: anchor.to_owned(),
                        cover,
                    }
                } else {
                    BlockKindJson::Excerpt {
                        capture: ex_dest(&src).unwrap_or_default().to_owned(),
                        cover,
                    }
                }
            }
        })
    }

    fn child_nodes(&self, n: usize) -> Vec<usize> {
        self.kids().nodes.get(&Some(n)).cloned().unwrap_or_default()
    }
}

#[derive(Debug, Clone, Copy)]
enum Kid {
    Node(usize),
    Atom(usize),
    Run(usize, usize),
}

fn atom_start(md: &Markdown, i: usize) -> usize {
    md.atoms.get(i).map_or(0, |a| a.start)
}

/// The nearest block node containing an atom.
fn container(md: &Markdown, atom: usize) -> Option<usize> {
    let mut cur = md.atom_node.get(atom).copied().flatten();
    while let Some(n) = cur {
        let node = md.nodes.get(n)?;
        if !node.kind.is_inline() {
            return Some(n);
        }
        cur = node.parent;
    }
    None
}
