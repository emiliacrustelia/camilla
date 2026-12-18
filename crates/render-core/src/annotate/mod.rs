//! The annotation layer (spec §1–§3, draft 3 §7.1; AN1–AN17, TR6; DEC-8,
//! DEC-15): an entry's parts through L2 and L3, markers mapped to gaps, every
//! validation rule of spec §2, numbering (N-ORDER, N-TIE) and cover sets.
//!
//! [`analyse`] follows the reference checker (`annref.py analyse`) rule for
//! rule. Rendering ([`crate::render`]), the model JSON ([`crate::entry`]) and
//! the canonical writer ([`crate::write`]) all start from its [`Doc`].

pub mod lex;
pub mod segments;

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use model::{ByteRange, Diagnostic, Header, Origin};

use crate::Profile;
use crate::cite::{self, References, Uses};
use crate::diag::{byte_range, rc_error};
use crate::envelope::{self, Part, PartName};
use crate::excerpt::{self, Captures};
use crate::markdown::{self, AtomKind, Markdown, NodeKind};
use lex::{Family, Lexed, MarkerKind};

/// `E-ENV`: the envelope or a single-paragraph part is malformed (spec §2).
pub const E_ENV: &str = "E-ENV";
/// `E-LEX`: a `[]{` that starts no valid token (spec §2).
pub const E_LEX: &str = "E-LEX";
/// `E-UNMATCHED-START` (AN15).
pub const E_UNMATCHED_START: &str = "E-UNMATCHED-START";
/// `E-UNMATCHED-END` (AN15).
pub const E_UNMATCHED_END: &str = "E-UNMATCHED-END";
/// `E-END-BEFORE-START`.
pub const E_END_BEFORE_START: &str = "E-END-BEFORE-START";
/// `E-DUP-ID` (AN15).
pub const E_DUP_ID: &str = "E-DUP-ID";
/// `E-CROSS-PART` (A1).
pub const E_CROSS_PART: &str = "E-CROSS-PART";
/// `E-MATH`: a marker inside a formula (AN8).
pub const E_MATH: &str = "E-MATH";
/// `E-CODE`: a marker inside code (AN16).
pub const E_CODE: &str = "E-CODE";
/// `E-ATOM`: a marker inside another atom (AN1).
pub const E_ATOM: &str = "E-ATOM";
/// `E-EMPTY` (AN10).
pub const E_EMPTY: &str = "E-EMPTY";
/// `E-NOTE-MISSING` (AN7).
pub const E_NOTE_MISSING: &str = "E-NOTE-MISSING";
/// `E-NOTE-ORPHAN` (AN7).
pub const E_NOTE_ORPHAN: &str = "E-NOTE-ORPHAN";
/// `E-NOTE-DUP` (AN15).
pub const E_NOTE_DUP: &str = "E-NOTE-DUP";
/// `E-NOTE-SYNTAX`.
pub const E_NOTE_SYNTAX: &str = "E-NOTE-SYNTAX";
/// `E-NOTE-MARKER` (AN4).
pub const E_NOTE_MARKER: &str = "E-NOTE-MARKER";
/// `E-NOTE-CONTENT` (AN4).
pub const E_NOTE_CONTENT: &str = "E-NOTE-CONTENT";
/// `E-DISCONTIGUOUS`: serializer input only (AN15).
pub const E_DISCONTIGUOUS: &str = "E-DISCONTIGUOUS";
/// `W-NONCANON` (AN5).
pub const W_NONCANON: &str = "W-NONCANON";
/// `W-NOTE-EMPTY` (AN4).
pub const W_NOTE_EMPTY: &str = "W-NOTE-EMPTY";
/// `E-ANCHOR-BLOCK` (TR6).
pub const E_ANCHOR_BLOCK: &str = "E-ANCHOR-BLOCK";
/// `E-EMBED-INLINE` (TR4, EX1).
pub const E_EMBED_INLINE: &str = "E-EMBED-INLINE";
/// `E-EMBED-SYNTAX` (TR4, B5).
pub const E_EMBED_SYNTAX: &str = "E-EMBED-SYNTAX";
/// `E-EMBED-PART` (B5).
pub const E_EMBED_PART: &str = "E-EMBED-PART";
/// `E-BUDGET`: an entry over the source, annotation, anchor or nesting caps
/// (04 M9; phase 08 decision D), whose tables could hold more than
/// [`MAX_TABLE_CELLS`], or whose article is over the `main` cap
/// ([`MAX_MAIN_BYTES`]) (DEC-24 follow-up).
pub const E_BUDGET: &str = "E-BUDGET";

/// The codes of the annotation rules (spec §2), which a whole-site index
/// leaves to rendering.
pub const RULE_CODES: [&str; 33] = [
    E_ENV,
    E_LEX,
    E_UNMATCHED_START,
    E_UNMATCHED_END,
    E_END_BEFORE_START,
    E_DUP_ID,
    E_CROSS_PART,
    E_MATH,
    E_CODE,
    E_ATOM,
    E_EMPTY,
    E_NOTE_MISSING,
    E_NOTE_ORPHAN,
    E_NOTE_DUP,
    E_NOTE_SYNTAX,
    E_NOTE_MARKER,
    E_NOTE_CONTENT,
    E_DISCONTIGUOUS,
    W_NONCANON,
    W_NOTE_EMPTY,
    E_ANCHOR_BLOCK,
    E_EMBED_INLINE,
    E_EMBED_SYNTAX,
    E_EMBED_PART,
    E_BUDGET,
    cite::E_REF_MISSING,
    cite::E_REF_SYNTAX,
    cite::W_REF_UNUSED,
    excerpt::E_EX_MISSING,
    excerpt::E_EX_SYNTAX,
    excerpt::E_EX_MEDIA,
    excerpt::E_EX_UNSAFE,
    excerpt::W_EX_UNUSED,
];

/// Whether a code is one of [`RULE_CODES`].
pub fn is_rule_code(code: &str) -> bool {
    RULE_CODES.contains(&code)
}

/// The largest entry source, in bytes (04 M9, `.claude/rules/module-host-wasm.md`).
/// 1 MiB, not 4 (DEC-24): pulldown-cmark's first pass and the per-line
/// structures cost up to about 180 bytes of linear memory per source byte
/// on dense markup, so at 4 MiB one entry could exhaust the 256 MiB budget
/// of `snapshot.load` before render-core saw a single element. At 1 MiB
/// every dense pattern of the budget corpus fits the memory budget.
/// Annotations overlapping dense markup multiply the model and the article:
/// the model is shared and its JSON capped ([`MAX_MODEL_BYTES`]), and the
/// article is capped ([`MAX_MAIN_BYTES`]) (DEC-24 follow-up).
pub const MAX_SOURCE_BYTES: usize = 1024 * 1024;
/// The most table cells an entry's body (or a block-profile text) may
/// hold, padding included: 2^18 (04 M9, DEC-24 follow-up; user,
/// 2026-12-15). A table's cells are its columns times its rows, not
/// bounded by its bytes (see [`markdown::table_cells`]), and render-core
/// spends a few hundred bytes per cell: six padded tables of 49 KiB
/// exhausted memory at `snapshot.load`. 2^18 is pulldown-cmark's own cap
/// on padded cells per table; a table of 2^18 cells followed by dense
/// Markdown to the source cap fits every editor call. Checked by
/// [`tables_too_big`] before the text is parsed.
pub const MAX_TABLE_CELLS: usize = 1 << 18;
/// The largest model JSON `editor.serialize-entry` reads, in bytes (04 M9):
/// 16 MiB, as before DEC-24. A model is up to about 16 times its source
/// for dense markup, and more where annotations overlap, so
/// `editor.parse-entry` refuses an entry whose model is over this (RT4).
pub const MAX_MODEL_BYTES: usize = 16 * 1024 * 1024;
/// The most HTML a page's `main` may hold, in bytes (01 §4.3: 16 MiB, as
/// each aux file). render-core enforces it on an entry's article as it
/// writes it (04 M9, DEC-24 follow-up): `render-preview`'s `main`, and
/// `content.annotated`'s parts together, are `E-BUDGET` past it. Spec §3.2
/// names every annotation over a segment in its `data-ann`, so an article
/// grows with segments times annotations: over a dense entry at the source
/// cap (`a*`), one annotation writes about 26 MB, 8 nested ones 41 MB and
/// 1,000 about 3 GB. Writing
/// stops soon after the cap, so the call ends in a refusal, not a memory
/// trap. Phase 12 applies the same cap to the assembled page and aux files.
pub const MAX_MAIN_BYTES: usize = 16 * 1024 * 1024;
/// The most annotations per entry (04 M9; phase 08 decision D).
pub const MAX_ANNOTATIONS: usize = 1000;
/// The most anchors per entry (04 M9; phase 08 decision D).
pub const MAX_ANCHORS: usize = 1000;
/// The deepest nesting of block containers (lists, quotes) and of inline
/// elements, counted separately (04 M9; phase 08 decision D).
pub const MAX_NESTING: usize = 32;

/// The parts that hold spans, in numbering order (N-ORDER: title, subtitle,
/// body).
pub const SPAN_PARTS: [PartName; 3] = [PartName::Title, PartName::Subtitle, PartName::Body];

/// The rank of a span part in numbering order.
pub fn part_rank(name: PartName) -> usize {
    match name {
        PartName::Title => 0,
        PartName::Subtitle => 1,
        _ => 2,
    }
}

/// One of title, subtitle and body after L2 and L3.
#[derive(Debug, Clone)]
pub struct PartDoc {
    /// Which part.
    pub name: PartName,
    /// The clean text and the markers.
    pub lexed: Lexed,
    /// Atoms, nodes and images of the clean text.
    pub md: Markdown,
    /// The envelope part, to map ranges to the stored file (DEC-20 D2).
    stored: Option<Part>,
    /// For each atom, the annotation IDs covering it, in number order.
    pub cover: Covers,
    /// For each atom, the range anchors that start at it, by ID.
    pub anchor_starts: BTreeMap<usize, Vec<String>>,
    /// For each atom, the annotations whose last atom it is, in number order
    /// (N-MARKER: their numbers go right after it).
    pub ends_after: BTreeMap<usize, Vec<String>>,
    /// Adjacent-citation groups, first atom to last atom (N-CITE-GROUP,
    /// DEC-15): each is one segment.
    pub cite_groups: BTreeMap<usize, usize>,
}

/// The cover sets of a part's atoms (spec §3.1): which annotations cover
/// each atom, in number order. Atoms share their set: a set changes only at
/// a span's first or last atom, so an entry has at most twice as many sets
/// as spans, whatever its length (04 M9).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Covers {
    /// Annotation IDs in number order.
    names: Vec<String>,
    /// Distinct sets as indices into `names`, ascending; set 0 is empty.
    sets: Vec<Vec<u32>>,
    /// Each atom's set.
    of_atom: Vec<u32>,
}

impl Covers {
    /// Cover sets for `atoms` atoms from the spans `(first, end)` in number
    /// order (`names[i]` covers atoms `spans[i]`).
    pub fn build(atoms: usize, names: Vec<String>, spans: &[(usize, usize)]) -> Self {
        let mut cuts: BTreeSet<usize> = BTreeSet::from([0, atoms]);
        for &(a, b) in spans {
            cuts.insert(a.min(atoms));
            cuts.insert(b.min(atoms));
        }
        let mut index: BTreeMap<Vec<u32>, u32> = BTreeMap::from([(Vec::new(), 0)]);
        let mut sets = vec![Vec::new()];
        let mut of_atom = vec![0; atoms];
        let cuts: Vec<usize> = cuts.into_iter().collect();
        for w in cuts.windows(2) {
            let (Some(&lo), Some(&hi)) = (w.first(), w.get(1)) else {
                continue;
            };
            let set: Vec<u32> = spans
                .iter()
                .enumerate()
                .filter(|(_, (a, b))| *a <= lo && lo < *b)
                .filter_map(|(i, _)| u32::try_from(i).ok())
                .collect();
            let next = u32::try_from(sets.len()).unwrap_or(u32::MAX);
            let k = *index.entry(set.clone()).or_insert_with(|| {
                sets.push(set);
                next
            });
            for x in of_atom.get_mut(lo..hi).into_iter().flatten() {
                *x = k;
            }
        }
        Self {
            names,
            sets,
            of_atom,
        }
    }

    /// The set an atom has (`0`, the empty set, out of range). Two atoms
    /// have the same cover set exactly when these are equal.
    pub fn set_of(&self, atom: usize) -> u32 {
        self.of_atom.get(atom).copied().unwrap_or(0)
    }

    /// The IDs of set `k`, in number order.
    pub fn set(&self, k: u32) -> impl Iterator<Item = &str> {
        let ids = usize::try_from(k)
            .ok()
            .and_then(|k| self.sets.get(k))
            .map_or(&[][..], Vec::as_slice);
        ids.iter().filter_map(|&i| {
            usize::try_from(i)
                .ok()
                .and_then(|i| self.names.get(i))
                .map(String::as_str)
        })
    }

    /// The IDs covering an atom, in number order.
    pub fn of(&self, atom: usize) -> impl Iterator<Item = &str> {
        self.set(self.set_of(atom))
    }

    /// The IDs covering an atom, owned.
    pub fn owned(&self, atom: usize) -> Vec<String> {
        self.of(atom).map(str::to_owned).collect()
    }

    /// The IDs covering atom `a` or atom `b`, in number order (the model's
    /// hard break stands for two atoms).
    pub fn owned_union(&self, a: usize, b: usize) -> Vec<String> {
        let set = |x: usize| {
            self.of_atom
                .get(x)
                .and_then(|&k| self.sets.get(k as usize))
                .map_or(&[][..], Vec::as_slice)
        };
        let mut ids: Vec<u32> = set(a).iter().chain(set(b)).copied().collect();
        ids.sort_unstable();
        ids.dedup();
        ids.into_iter()
            .filter_map(|i| self.names.get(i as usize).cloned())
            .collect()
    }

    /// Whether no annotation covers the atom.
    pub fn is_empty(&self, atom: usize) -> bool {
        self.set_of(atom) == 0
    }

    /// Whether `id` covers set `k`.
    pub fn set_has(&self, k: u32, id: &str) -> bool {
        self.set(k).any(|x| x == id)
    }
}

/// What a block anchor names: a block node or a block atom.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BlockRef {
    /// A node in [`Markdown::nodes`].
    Node(usize),
    /// A block atom (code block, HTML block, thematic break).
    Atom(usize),
}

/// A range or block anchor (spec §7.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnchorSpan {
    /// Its part.
    pub part: PartName,
    /// The first gap (inclusive).
    pub gs: usize,
    /// The last gap (exclusive).
    pub ge: usize,
    /// For a block anchor, the block it names.
    pub block: Option<BlockRef>,
}

/// An annotation span: the gap interval `[gs, ge)` of a part (spec §1.7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    /// Its part.
    pub part: PartName,
    /// The first gap (inclusive).
    pub gs: usize,
    /// The last gap (exclusive).
    pub ge: usize,
}

/// One note definition (spec §1.5).
#[derive(Debug, Clone)]
pub struct NoteDoc {
    /// The note ID.
    pub id: String,
    /// The content as written, trimmed.
    pub content: String,
    /// The content's atoms and elements (note profile).
    pub md: Markdown,
}

/// An analysed entry.
#[derive(Debug, Clone)]
pub struct Doc {
    /// The front matter as written, without the `+++` lines.
    pub front_matter: Option<String>,
    /// The parsed header, when valid.
    pub header: Option<Header>,
    /// Title, subtitle and body, in that order (absent parts are empty).
    pub parts: Vec<PartDoc>,
    /// The notes, in file order.
    pub notes: Vec<NoteDoc>,
    /// The `references` part as written (spec §7.4).
    pub references: Option<String>,
    /// The `refs` value given to `content.annotated` (01 §4.1, plan D1):
    /// CSL-JSON items that join the `references` part.
    pub refs_arg: Option<String>,
    /// Its valid items, read (spec §7.4; E-REF-SYNTAX).
    pub refs: References,
    /// The body's citations and their b-numbers (N-CITE), set with the
    /// numbers.
    pub cites: cite::Numbering,
    /// The `excerpts` part as written (spec §7.5).
    pub excerpts: Option<String>,
    /// Its valid captures, read and checked (spec §7.5; E-EX-SYNTAX,
    /// E-EX-UNSAFE, E-EX-MEDIA).
    pub captures: Captures,
    /// How much of each capture is checked: all of it, except for the site
    /// index (04 M9, DEC-24).
    pub(crate) excerpt_checks: excerpt::Checks,
    /// Valid annotation spans, by ID.
    pub ann: BTreeMap<String, Span>,
    /// Valid anchors, by ID.
    pub anchors: BTreeMap<String, AnchorSpan>,
    /// Annotation numbers (N-ORDER, N-TIE).
    pub numbers: BTreeMap<String, usize>,
    /// Every diagnostic, in the order found.
    pub diagnostics: Vec<Diagnostic>,
}

impl Doc {
    /// Whether any diagnostic is an error (spec §2: rendering stops).
    pub fn has_errors(&self) -> bool {
        self.diagnostics.iter().any(Diagnostic::is_error)
    }

    /// The span part with this name.
    pub fn part(&self, name: PartName) -> Option<&PartDoc> {
        self.parts.iter().find(|p| p.name == name)
    }

    /// The note with this ID.
    pub fn note(&self, id: &str) -> Option<&NoteDoc> {
        self.notes.iter().find(|n| n.id == id)
    }

    /// Annotation IDs in number order.
    pub fn ann_order(&self) -> Vec<String> {
        let mut v: Vec<(&usize, &String)> = self.numbers.iter().map(|(k, n)| (n, k)).collect();
        v.sort();
        v.into_iter().map(|(_, k)| k.clone()).collect()
    }
}

impl PartDoc {
    /// A part without annotations or anchors (WIT `content.markdown`).
    pub fn plain(name: PartName, text: &str, md: Markdown) -> Self {
        Self {
            name,
            lexed: Lexed::verbatim(text),
            md,
            stored: None,
            cover: Covers::default(),
            anchor_starts: BTreeMap::new(),
            ends_after: BTreeMap::new(),
            cite_groups: BTreeMap::new(),
        }
        .with_cite_groups()
    }

    /// Sets [`PartDoc::cite_groups`] from the atoms, covers and range
    /// anchors (N-CITE-GROUP); `plain` parts have no covers or anchors.
    fn with_cite_groups(mut self) -> Self {
        self.cite_groups = segments::cite_groups(&self, &BTreeSet::new());
        self
    }

    /// The clean text.
    pub fn clean(&self) -> &str {
        &self.lexed.clean
    }

    /// A clean range as a stored range (DEC-20 D2).
    pub fn range(&self, start: usize, end: usize) -> Option<ByteRange> {
        let l1 = self.lexed.l1_range(start, end);
        l1_to_stored(self.stored.as_ref(), l1)
    }

    /// The block atoms and block nodes that start at clean offset `at`,
    /// outermost first (spec §7.1: a block anchor names the outermost one).
    pub fn blocks_at(&self, at: usize) -> Vec<BlockRef> {
        self.block_starts(&BTreeSet::from([at]))
            .remove(&at)
            .unwrap_or_default()
    }

    /// [`PartDoc::blocks_at`] for each of `offsets`, in one pass over the
    /// part, so that checking many block anchors stays linear and holds
    /// only the blocks at their offsets (04 M9).
    pub fn block_starts(&self, offsets: &BTreeSet<usize>) -> BTreeMap<usize, Vec<BlockRef>> {
        let mut at: BTreeMap<usize, Vec<(usize, BlockRef)>> = BTreeMap::new();
        for (i, n) in self.md.nodes.iter().enumerate() {
            if !n.kind.is_inline() && !is_block_part(&n.kind) && offsets.contains(&n.start) {
                at.entry(n.start)
                    .or_default()
                    .push((depth(&self.md, i), BlockRef::Node(i)));
            }
        }
        for (i, a) in self.md.atoms.iter().enumerate() {
            if is_block_atom(a.kind) && offsets.contains(&a.start) {
                at.entry(a.start)
                    .or_default()
                    .push((usize::MAX, BlockRef::Atom(i)));
            }
        }
        at.into_iter()
            .map(|(k, mut v)| {
                v.sort();
                (k, v.into_iter().map(|(_, b)| b).collect())
            })
            .collect()
    }

    /// The atoms a block covers, as a gap interval.
    pub fn block_atoms(&self, b: BlockRef) -> Range<usize> {
        match b {
            BlockRef::Atom(i) => i..i + 1,
            BlockRef::Node(n) => {
                let Some(node) = self.md.nodes.get(n) else {
                    return 0..0;
                };
                let lo = self.md.atoms.partition_point(|a| a.start < node.start);
                let hi = self.md.atoms.partition_point(|a| a.end <= node.end);
                lo..hi.max(lo)
            }
        }
    }

    /// The clean offset a block starts at.
    pub fn block_start(&self, b: BlockRef) -> usize {
        match b {
            BlockRef::Atom(i) => self.md.atoms.get(i).map_or(0, |a| a.start),
            BlockRef::Node(n) => self.md.nodes.get(n).map_or(0, |x| x.start),
        }
    }
}

/// Whether an atom is a block of its own (spec §1.7).
pub fn is_block_atom(kind: AtomKind) -> bool {
    matches!(
        kind,
        AtomKind::CodeBlock | AtomKind::HtmlBlock | AtomKind::ThematicBreak
    )
}

/// List items and a table's heads, rows and cells are parts of a list or a
/// table, not blocks that carry an anchor (spec §7.1, and §7.7's block
/// nodes): a block anchor at their offset is E-ANCHOR-BLOCK unless the list
/// or table itself starts there. A block anchor names an item's first
/// block instead, and a range anchor a cell's content.
fn is_block_part(kind: &NodeKind) -> bool {
    matches!(
        kind,
        NodeKind::Item { .. } | NodeKind::TableHead | NodeKind::TableRow | NodeKind::TableCell
    )
}

fn depth(md: &Markdown, mut n: usize) -> usize {
    let mut d = 0;
    while let Some(p) = md.nodes.get(n).and_then(|x| x.parent) {
        d += 1;
        n = p;
    }
    d
}

fn l1_to_stored(stored: Option<&Part>, l1: Range<usize>) -> Option<ByteRange> {
    match stored {
        Some(p) => p.stored_range(l1.start, l1.end),
        None => byte_range(l1.start, l1.end),
    }
}

/// A part's L1 text and its envelope part, if any.
struct Input<'a> {
    /// The text when there is no envelope part (`content.annotated`).
    given: &'a str,
    stored: Option<Part>,
}

impl Input<'_> {
    /// The L1 text: the envelope part's, else the given text.
    fn text(&self) -> &str {
        self.stored.as_ref().map_or(self.given, |p| p.text.as_str())
    }
}

/// Whether `src` holds the opening of an anchor token, `[]{anchor-`
/// (spec §1.4, §7.1), anywhere: also one the analysis refuses. L2 tokens
/// are lexed before Markdown, so one in code is a token too.
pub(crate) fn has_anchor_token(src: &str) -> bool {
    src.contains("[]{anchor-")
}

/// Analyses an entry file (spec §1.2): envelope, L2, L3, positions,
/// validation, numbering. E-ENV stops at the envelope (spec §2).
pub fn analyse(src: &str) -> Doc {
    analyse_in(src, excerpt::Checks::Full).0
}

/// What the site index reads from an entry's envelope besides the
/// analysis, so that it reads each envelope once (04 M9, DEC-24).
pub(crate) struct EnvelopeRest {
    /// The header where the analysis stopped at the envelope, an entry over
    /// the source cap, and so left [`Doc::header`] empty.
    pub header: Option<Header>,
    /// The notes part's clean text (markers removed, spec §1.10), as the
    /// analysis lexed it, where the analysis went past the envelope.
    pub notes_clean: Option<String>,
}

/// [`analyse`] for the site index, also returning the rest of the envelope
/// that the index reads (04 M9, DEC-24). Captures are checked only as far
/// as the index needs ([`excerpt::Checks::Index`]): their HTML isn't, so
/// this `Doc` must never be rendered.
pub(crate) fn analyse_with_rest(src: &str) -> (Doc, EnvelopeRest) {
    analyse_in(src, excerpt::Checks::Index)
}

fn analyse_in(src: &str, checks: excerpt::Checks) -> (Doc, EnvelopeRest) {
    let mut doc = Doc {
        front_matter: None,
        header: None,
        parts: Vec::new(),
        notes: Vec::new(),
        references: None,
        refs_arg: None,
        refs: References::default(),
        cites: cite::Numbering::default(),
        excerpts: None,
        captures: Captures::default(),
        excerpt_checks: checks,
        ann: BTreeMap::new(),
        anchors: BTreeMap::new(),
        numbers: BTreeMap::new(),
        diagnostics: Vec::new(),
    };
    // The envelope is read before the size cap is checked, so an entry over
    // the cap still reports its envelope and header errors and the publish
    // view fails closed on it (04 M12(a)). Reading the envelope is linear.
    let mut env = envelope::parse(src);
    doc.diagnostics.extend(env.diagnostics.iter().cloned());
    let too_big = source_too_big(src.len());
    let stop = too_big.is_some() || env.diagnostics.iter().any(|d| d.code == E_ENV);
    doc.diagnostics.extend(too_big);
    if stop {
        // The index still reads the header of an entry stopped here, so the
        // publish view can fail closed on it (04 M12(a)). It reads no notes:
        // an entry over the cap isn't parsed, and E-ENV leaves no header.
        let rest = EnvelopeRest {
            header: env.header.take(),
            notes_clean: None,
        };
        return (doc, rest);
    }
    doc.front_matter = env
        .front_matter
        .as_ref()
        .map(|f| f.strip_suffix('\n').unwrap_or(f).to_owned());
    doc.header = env.header.take();
    // The parts are moved out of the envelope, not copied: a part's text
    // (and, for CRLF, its map's shifts) are as long as the part, and a copy
    // of the body's would be live while the body is parsed (04 M9, DEC-24).
    let mut take = |name: PartName| -> Option<Part> {
        let i = env.parts.iter().position(|p| p.name == name)?;
        Some(env.parts.swap_remove(i))
    };
    let parts: Vec<(PartName, Input<'_>)> = [
        PartName::Title,
        PartName::Subtitle,
        PartName::Body,
        PartName::Notes,
    ]
    .into_iter()
    .map(|n| {
        (
            n,
            Input {
                given: "",
                stored: take(n),
            },
        )
    })
    .collect();
    doc.references = take(PartName::References).map(|p| p.text);
    doc.excerpts = take(PartName::Excerpts).map(|p| p.text);
    let rest = EnvelopeRest {
        header: None,
        notes_clean: finish_analysis(&mut doc, parts),
    };
    (doc, rest)
}

/// The `E-BUDGET` error for a source of `len` bytes, if that is over
/// [`MAX_SOURCE_BYTES`] (04 M9; phase 08 decision D). Callers that don't
/// need the envelope of an oversized source check this before
/// [`analyse`], which reads the envelope first for the publish view.
pub fn source_too_big(len: usize) -> Option<Diagnostic> {
    (len > MAX_SOURCE_BYTES).then(|| {
        rc_error(
            E_BUDGET,
            format!("the entry is {len} bytes; at most {MAX_SOURCE_BYTES} are allowed"),
        )
    })
}

/// The `E-BUDGET` error for a block-profile text whose tables could hold
/// more than [`MAX_TABLE_CELLS`] cells (04 M9, DEC-24 follow-up). Callers
/// check it before they parse the text.
pub fn tables_too_big(text: &str) -> Option<Diagnostic> {
    let cells = markdown::table_cells(text);
    (cells > MAX_TABLE_CELLS).then(|| {
        rc_error(
            E_BUDGET,
            format!(
                "the entry's tables could hold {cells} cells (columns times rows, short \
                 rows padded); at most {MAX_TABLE_CELLS} are allowed"
            ),
        )
    })
}

/// Analyses an entry given as parts (WIT `content.annotated`): name and L1
/// text pairs. Ranges count in the given text. An unknown part name is
/// E-ENV; a missing part is empty.
pub fn analyse_parts(given: &[(String, String)], refs: Option<&str>) -> Doc {
    let mut doc = Doc {
        front_matter: None,
        header: None,
        parts: Vec::new(),
        notes: Vec::new(),
        references: None,
        refs_arg: None,
        refs: References::default(),
        cites: cite::Numbering::default(),
        excerpts: None,
        captures: Captures::default(),
        excerpt_checks: excerpt::Checks::Full,
        ann: BTreeMap::new(),
        anchors: BTreeMap::new(),
        numbers: BTreeMap::new(),
        diagnostics: Vec::new(),
    };
    let total: usize = given.iter().map(|(_, t)| t.len()).sum();
    if total > MAX_SOURCE_BYTES {
        doc.diagnostics.push(rc_error(
            E_BUDGET,
            format!("the parts are {total} bytes; at most {MAX_SOURCE_BYTES} are allowed"),
        ));
        return doc;
    }
    let mut seen = BTreeSet::new();
    for (name, _) in given {
        let known = PartName::ALL.iter().any(|p| p.as_str() == name);
        if !known || !seen.insert(name.as_str()) {
            doc.diagnostics.push(rc_error(
                E_ENV,
                format!("unknown or repeated part '{}'", truncate(name, 64)),
            ));
        }
    }
    if doc.has_errors() {
        return doc;
    }
    let text_of = |n: PartName| {
        given
            .iter()
            .find(|(k, _)| k == n.as_str())
            .map(|(_, t)| t.as_str())
    };
    let parts: Vec<(PartName, Input<'_>)> = [
        PartName::Title,
        PartName::Subtitle,
        PartName::Body,
        PartName::Notes,
    ]
    .into_iter()
    .map(|n| {
        (
            n,
            Input {
                given: text_of(n).unwrap_or(""),
                stored: None,
            },
        )
    })
    .collect();
    doc.references = text_of(PartName::References).map(str::to_owned);
    doc.refs_arg = refs.map(str::to_owned);
    doc.excerpts = text_of(PartName::Excerpts).map(str::to_owned);
    finish_analysis(&mut doc, parts);
    doc
}

fn truncate(s: &str, max: usize) -> &str {
    let mut end = s.len().min(max);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s.get(..end).unwrap_or_default()
}

fn err(code: &str, msg: String, part: PartName, range: Option<ByteRange>) -> Diagnostic {
    let mut d = rc_error(code, msg).with_part(part.as_str());
    d.range = range;
    d
}

/// A marker after positioning.
#[derive(Debug, Clone)]
struct Placed {
    part: PartName,
    offset: usize,
    /// `None` when the marker fell inside an atom (already reported).
    gap: Option<usize>,
    range: Option<ByteRange>,
}

#[derive(Debug, Default)]
struct Ends {
    start: Vec<Placed>,
    end: Vec<Placed>,
    block: Vec<Placed>,
}

/// Returns the notes part's clean text, which the site index reads whole.
fn finish_analysis(doc: &mut Doc, inputs: Vec<(PartName, Input<'_>)>) -> Option<String> {
    let mut notes_input = None;
    for (name, input) in inputs {
        if name == PartName::Notes {
            notes_input = Some(input);
            continue;
        }
        let part = lex_and_parse(doc, name, input);
        doc.parts.push(part);
    }
    let notes = notes_input.map(|input| parse_notes(doc, &input));
    check_budget(doc);
    if doc.has_errors() && doc.diagnostics.iter().any(|d| d.code == E_BUDGET) {
        return notes;
    }
    // Positions (spec §1.7) and pairing (spec §2).
    let mut spans: BTreeMap<String, Ends> = BTreeMap::new();
    let mut anchors_raw: BTreeMap<String, Ends> = BTreeMap::new();
    let mut found = Vec::new();
    for p in &doc.parts {
        for m in &p.lexed.markers {
            let range = l1_to_stored(p.stored.as_ref(), m.raw.clone());
            let gap = match markdown::gap(&p.md.atoms, m.offset) {
                Ok(g) => Some(g),
                Err(k) => {
                    let kind = p.md.atoms.get(k).map(|a| a.kind);
                    let code = match kind {
                        Some(k) if k.is_formula() => E_MATH,
                        Some(k) if k.is_code() => E_CODE,
                        _ => E_ATOM,
                    };
                    let fam = if m.family == Family::Ann {
                        "ann"
                    } else {
                        "anchor"
                    };
                    found.push(err(
                        code,
                        format!(
                            "{fam} {} marker '{}' falls inside an indivisible atom",
                            m.kind.as_str(),
                            m.id
                        ),
                        p.name,
                        range,
                    ));
                    None
                }
            };
            let placed = Placed {
                part: p.name,
                offset: m.offset,
                gap,
                range,
            };
            let map = if m.family == Family::Ann {
                &mut spans
            } else {
                &mut anchors_raw
            };
            let e = map.entry(m.id.clone()).or_default();
            match m.kind {
                MarkerKind::Start => e.start.push(placed),
                MarkerKind::End => e.end.push(placed),
                MarkerKind::Block => e.block.push(placed),
            }
        }
    }
    doc.diagnostics.extend(found);
    pair_anchors(doc, anchors_raw);
    pair_spans(doc, &spans);
    let note_ids: BTreeSet<&str> = doc.notes.iter().map(|n| n.id.as_str()).collect();
    for id in spans.keys() {
        if !note_ids.contains(id.as_str()) {
            let range = spans
                .get(id)
                .and_then(|e| e.start.first().or(e.end.first()))
                .and_then(|p| p.range);
            let part = spans
                .get(id)
                .and_then(|e| e.start.first().or(e.end.first()))
                .map_or(PartName::Body, |p| p.part);
            doc.diagnostics.push(err(
                E_NOTE_MISSING,
                format!("span '{id}' has no note definition"),
                part,
                range,
            ));
        }
    }
    let mut orphans: Vec<&str> = note_ids
        .iter()
        .copied()
        .filter(|id| !spans.contains_key(*id))
        .collect();
    orphans.sort_unstable();
    for id in orphans {
        let mut d = rc_error(E_NOTE_ORPHAN, format!("note '{id}' has no span"))
            .with_part(PartName::Notes.as_str());
        d.range = None;
        doc.diagnostics.push(d);
    }
    check_embeds(doc);
    check_sources(doc);
    if !doc.has_errors() {
        number(doc);
    }
    notes
}

fn lex_and_parse(doc: &mut Doc, name: PartName, input: Input<'_>) -> PartDoc {
    let lexed = lex::lex(input.text());
    for bad in &lexed.bad {
        let snippet = input.text().get(bad.clone()).unwrap_or_default();
        doc.diagnostics.push(err(
            E_LEX,
            format!("malformed annotation token: {snippet:?}"),
            name,
            l1_to_stored(input.stored.as_ref(), bad.clone()),
        ));
    }
    let profile = if name == PartName::Body {
        Profile::Block
    } else {
        Profile::Inline
    };
    // Tables over the cap are refused unparsed: the analysis then stops at
    // the budget check (04 M9, DEC-24 follow-up). Inline profiles can't
    // hold a table: each line starts with a no-break space.
    let over = (profile == Profile::Block)
        .then(|| tables_too_big(&lexed.clean))
        .flatten();
    let md = match over {
        Some(d) => {
            doc.diagnostics.push(d);
            Markdown::default()
        }
        None => markdown::parse(&lexed.clean, profile),
    };
    let part = PartDoc {
        name,
        lexed,
        md,
        stored: input.stored,
        cover: Covers::default(),
        anchor_starts: BTreeMap::new(),
        ends_after: BTreeMap::new(),
        cite_groups: BTreeMap::new(),
    };
    if let Some(blank) = part.md.blank_lines.first() {
        doc.diagnostics.push(err(
            E_ENV,
            format!("part '{}' must be a single paragraph", name.as_str()),
            name,
            part.range(blank.start, blank.end),
        ));
    }
    for (atom, why) in part.md.over_budget(&part.lexed.clean) {
        let range = part
            .md
            .atoms
            .get(atom)
            .and_then(|a| part.range(a.start, a.end));
        doc.diagnostics
            .push(err(crate::math::E_MATH_BUDGET, why.message(), name, range));
    }
    part
}

/// `[^ID]: content` (spec §1.5, §1.10 notes grammar), on a line without its
/// trailing blanks. Returns the ID and the content's byte range in the line.
fn note_def(line: &str) -> Option<(&str, Range<usize>)> {
    let rest = line.strip_prefix("[^")?;
    let close = rest.find("]:")?;
    let id = rest.get(..close)?;
    if !lex::is_id(id) {
        return None;
    }
    let after_colon = 2 + close + 2;
    let tail = line.get(after_colon..)?;
    if tail.is_empty() {
        return Some((id, line.len()..line.len()));
    }
    let lead = tail.len() - tail.trim_start_matches([' ', '\t']).len();
    if lead == 0 {
        return None;
    }
    Some((id, after_colon + lead..line.len()))
}

/// Returns the notes' clean text.
fn parse_notes(doc: &mut Doc, input: &Input<'_>) -> String {
    let lexed = lex::lex(input.text());
    let stored = input.stored.as_ref();
    for bad in &lexed.bad {
        doc.diagnostics.push(err(
            E_LEX,
            "malformed annotation token in the notes".to_owned(),
            PartName::Notes,
            l1_to_stored(stored, bad.clone()),
        ));
    }
    for m in &lexed.markers {
        doc.diagnostics.push(err(
            E_NOTE_MARKER,
            format!("marker for '{}' inside the notes part", m.id),
            PartName::Notes,
            l1_to_stored(stored, m.raw.clone()),
        ));
    }
    let clean = &lexed.clean;
    let mut off = 0;
    let mut pieces: Vec<&str> = clean.split('\n').collect();
    if pieces.last() == Some(&"") {
        pieces.pop();
    }
    let mut seen = BTreeSet::new();
    for line in pieces {
        let line_start = off;
        off += line.len() + 1;
        if crate::unicode::is_py_blank(line) {
            continue;
        }
        let range = l1_to_stored(stored, lexed.l1_range(line_start, line_start + line.len()));
        let trimmed = line.trim_end_matches([' ', '\t']);
        let Some((id, content)) = note_def(trimmed) else {
            doc.diagnostics.push(err(
                E_NOTE_SYNTAX,
                format!("not a note definition: {:?}", truncate(line, 64)),
                PartName::Notes,
                range,
            ));
            continue;
        };
        if !seen.insert(id.to_owned()) {
            doc.diagnostics.push(err(
                E_NOTE_DUP,
                format!("note '{id}' is defined twice"),
                PartName::Notes,
                range,
            ));
            continue;
        }
        let text = trimmed.get(content).unwrap_or_default().to_owned();
        if crate::unicode::is_py_blank(&text) {
            let mut d = Diagnostic::warning(W_NOTE_EMPTY, format!("note '{id}' is empty"))
                .with_origin(Origin::RenderCore)
                .with_part(PartName::Notes.as_str());
            d.range = range;
            doc.diagnostics.push(d);
        }
        let md = markdown::parse(&text, Profile::Note);
        for (_, why) in md.over_budget(&text) {
            doc.diagnostics.push(err(
                crate::math::E_MATH_BUDGET,
                why.message(),
                PartName::Notes,
                range,
            ));
        }
        if let Some(why) = note_content_problem(&md) {
            doc.diagnostics.push(err(
                E_NOTE_CONTENT,
                format!("note '{id}': {why} is not allowed (AN4)"),
                PartName::Notes,
                range,
            ));
        }
        doc.notes.push(NoteDoc {
            id: id.to_owned(),
            content: text,
            md,
        });
    }
    lexed.clean
}

/// The first construct a note may not contain (spec §1.5, AN4).
pub fn note_content_problem(md: &Markdown) -> Option<&'static str> {
    for a in &md.atoms {
        let bad = match a.kind {
            AtomKind::Image => "an image",
            AtomKind::Cite => "a citation",
            AtomKind::Embed => "an embed",
            AtomKind::InlineHtml => "raw HTML",
            AtomKind::Autolink => "an autolink",
            AtomKind::SoftBreak => "a line break",
            AtomKind::CodeBlock | AtomKind::HtmlBlock | AtomKind::ThematicBreak => "a block",
            AtomKind::DisplayMath => "display math",
            _ => continue,
        };
        return Some(bad);
    }
    for n in &md.nodes {
        match &n.kind {
            NodeKind::Strikethrough => return Some("strikethrough"),
            NodeKind::Link(link) if !link.inline => return Some("a reference link"),
            _ => {}
        }
    }
    None
}

/// Spec §2 draft 3: placement and syntax of `cite:`, `tx:` and `ex:` atoms.
fn check_embeds(doc: &mut Doc) {
    let mut found = Vec::new();
    for p in &doc.parts {
        // The atoms that start an embed block, once per part: a scan of the
        // blocks per embed made 55,000 `tx:` embeds take 1.1 s in wasm
        // (04 M9; phase 11 measurement).
        let alone: BTreeSet<usize> =
            p.md.blocks
                .iter()
                .filter(|b| b.kind == markdown::BlockKind::Embed)
                .map(|b| b.atom)
                .collect();
        for img in &p.md.images {
            let Some(a) = p.md.atoms.get(img.atom) else {
                continue;
            };
            if !matches!(a.kind, AtomKind::Cite | AtomKind::Embed) {
                continue;
            }
            let src = img.raw_dest.as_deref().unwrap_or(&img.dest);
            let range = p.range(a.start, a.end);
            if p.name != PartName::Body {
                found.push(err(
                    E_EMBED_PART,
                    format!("{:?} is allowed only in the body", truncate(src, 64)),
                    p.name,
                    range,
                ));
                continue;
            }
            if a.kind == AtomKind::Cite {
                if !is_cite_dest(src) {
                    found.push(err(
                        E_EMBED_SYNTAX,
                        format!("bad citation target {:?}", truncate(src, 64)),
                        p.name,
                        range,
                    ));
                }
                continue;
            }
            let alt = p.lexed.clean.get(img.alt.clone()).unwrap_or_default();
            if !(tx_dest(src).is_some() || ex_dest(src).is_some()) || !alt.trim().is_empty() {
                found.push(err(
                    E_EMBED_SYNTAX,
                    format!("bad embed {:?}", truncate(src, 64)),
                    p.name,
                    range,
                ));
            } else if !alone.contains(&img.atom) {
                found.push(err(
                    E_EMBED_INLINE,
                    format!("{:?} must be alone in its paragraph", truncate(src, 64)),
                    p.name,
                    range,
                ));
            }
        }
    }
    doc.diagnostics.extend(found);
}

/// Spec §2 draft 3, §7.4, §7.5 (B1, B4, EX1): the `references` part
/// (E-REF-SYNTAX) and the `excerpts` part (E-EX-SYNTAX, E-EX-UNSAFE,
/// E-EX-MEDIA); each citation's key against the references and each
/// `ex:` atom against the captures (E-REF-MISSING, E-EX-MISSING), in body
/// order; each valid capture's `ref` against the references
/// (E-REF-MISSING), and the captures not placed (W-EX-UNUSED); last, the
/// items that no citation and no capture uses (W-REF-UNUSED). The valid
/// items and captures stay on the doc for rendering.
fn check_sources(doc: &mut Doc) {
    let (mut refs, mut found) =
        References::from_toml(doc.references.as_deref().unwrap_or_default());
    if let Some(json) = doc.refs_arg.as_deref() {
        let (given, ds) = References::from_json(json);
        found.extend(ds);
        found.extend(refs.merge(given));
    }
    if let Some(mut d) = refs.over_budget() {
        if doc.references.is_some() {
            d.part = Some("references".to_owned());
        }
        found.push(d);
    }
    let (captures, ds) = Captures::read(
        doc.excerpts.as_deref().unwrap_or_default(),
        doc.excerpt_checks,
    );
    found.extend(ds);
    let mut uses = Uses::default();
    let mut placed: BTreeSet<&str> = BTreeSet::new();
    // Citations and embeds are allowed only in the body (E-EMBED-PART).
    if let Some(p) = doc.part(PartName::Body) {
        for img in &p.md.images {
            let Some(a) = p.md.atoms.get(img.atom) else {
                continue;
            };
            let src = img.raw_dest.as_deref().unwrap_or(&img.dest);
            let d = match a.kind {
                AtomKind::Cite => {
                    let Some(key) = src.strip_prefix("cite:").filter(|k| cite::is_ref_key(k))
                    else {
                        continue;
                    };
                    uses.add(key);
                    refs.missing(key, "a citation")
                }
                AtomKind::Embed => {
                    let Some(id) = ex_dest(src) else { continue };
                    placed.insert(id);
                    captures.missing(id)
                }
                _ => continue,
            };
            if let Some(mut d) = d {
                d.part = Some(PartName::Body.as_str().to_owned());
                d.range = p.range(a.start, a.end);
                found.push(d);
            }
        }
    }
    for (id, c) in captures.iter() {
        uses.add(&c.reference);
        if let Some(mut d) = refs.missing(&c.reference, &format!("excerpt '{id}'")) {
            d.part = Some("excerpts".to_owned());
            found.push(d);
        }
    }
    found.extend(captures.unused(&placed));
    found.extend(refs.unused(&uses));
    doc.diagnostics.extend(found);
    doc.refs = refs;
    doc.captures = captures;
}

fn is_entry_id(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty()
        && b.len() <= 64
        && b.first()
            .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
}

/// `cite:KEY` (spec §1.10 `CiteDest`).
pub fn is_cite_dest(src: &str) -> bool {
    src.strip_prefix("cite:").is_some_and(cite::is_ref_key)
}

/// `tx:ENTRY#ANCHOR` (spec §1.10 `TxDest`): the entry and the anchor.
pub fn tx_dest(src: &str) -> Option<(&str, &str)> {
    let (entry, anchor) = src.strip_prefix("tx:")?.split_once('#')?;
    (is_entry_id(entry) && lex::is_id(anchor)).then_some((entry, anchor))
}

/// `ex:ID` (spec §1.10 `ExDest`): the capture ID.
pub fn ex_dest(src: &str) -> Option<&str> {
    src.strip_prefix("ex:").filter(|id| lex::is_id(id))
}

fn pair_anchors(doc: &mut Doc, raw: BTreeMap<String, Ends>) {
    // The blocks at the block anchors' offsets, per part, found in one pass
    // over each part on its first block anchor (04 M9).
    let mut wanted: BTreeMap<PartName, BTreeSet<usize>> = BTreeMap::new();
    for m in raw.values().flat_map(|e| e.block.first()) {
        if m.gap.is_some() {
            wanted.entry(m.part).or_default().insert(m.offset);
        }
    }
    let mut block_starts: BTreeMap<usize, BTreeMap<usize, Vec<BlockRef>>> = BTreeMap::new();
    for (id, e) in raw {
        let first = e
            .start
            .first()
            .or(e.end.first())
            .or(e.block.first())
            .map(|p| (p.part, p.range));
        let (part, range) = first.unwrap_or((PartName::Body, None));
        if e.start.len() > 1
            || e.end.len() > 1
            || e.block.len() > 1
            || (!e.block.is_empty() && (!e.start.is_empty() || !e.end.is_empty()))
        {
            doc.diagnostics.push(err(
                E_DUP_ID,
                format!("anchor ID '{id}' is used more than once in this entry"),
                part,
                range,
            ));
            continue;
        }
        if let Some(m) = e.block.first() {
            if m.gap.is_none() {
                continue;
            }
            let Some((pi, p)) = doc.parts.iter().enumerate().find(|(_, p)| p.name == m.part) else {
                continue;
            };
            let starts = block_starts
                .entry(pi)
                .or_insert_with(|| p.block_starts(wanted.get(&p.name).unwrap_or(&BTreeSet::new())));
            let Some(&block) = starts.get(&m.offset).and_then(|v| v.first()) else {
                doc.diagnostics.push(err(
                    E_ANCHOR_BLOCK,
                    format!("block anchor '{id}' is not at the start of a block"),
                    m.part,
                    m.range,
                ));
                continue;
            };
            let atoms = p.block_atoms(block);
            if atoms.is_empty() {
                doc.diagnostics.push(err(
                    E_EMPTY,
                    format!("block anchor '{id}' names an empty block"),
                    m.part,
                    m.range,
                ));
                continue;
            }
            doc.anchors.insert(
                id,
                AnchorSpan {
                    part: m.part,
                    gs: atoms.start,
                    ge: atoms.end,
                    block: Some(block),
                },
            );
            continue;
        }
        if let Some(span) = pair_one(doc, &id, &e, "anchor") {
            doc.anchors.insert(
                id,
                AnchorSpan {
                    part: span.part,
                    gs: span.gs,
                    ge: span.ge,
                    block: None,
                },
            );
        }
    }
}

/// The pairing rules shared by annotations and range anchors (spec §2).
fn pair_one(doc: &mut Doc, id: &str, e: &Ends, what: &str) -> Option<Span> {
    let (Some(s), Some(t)) = (e.start.first(), e.end.first()) else {
        let (code, msg, p) = match (e.start.first(), e.end.first()) {
            (None, Some(t)) => (
                E_UNMATCHED_END,
                format!("{what} end '{id}' has no start"),
                t,
            ),
            (Some(s), None) => (
                E_UNMATCHED_START,
                format!("{what} start '{id}' has no end"),
                s,
            ),
            _ => return None,
        };
        doc.diagnostics.push(err(code, msg, p.part, p.range));
        return None;
    };
    if s.part != t.part {
        doc.diagnostics.push(err(
            E_CROSS_PART,
            format!(
                "{what} '{id}' starts in {} and ends in {}",
                s.part.as_str(),
                t.part.as_str()
            ),
            s.part,
            s.range,
        ));
        return None;
    }
    let (Some(gs), Some(ge)) = (s.gap, t.gap) else {
        return None; // already E-MATH, E-CODE or E-ATOM
    };
    if t.offset < s.offset {
        doc.diagnostics.push(err(
            E_END_BEFORE_START,
            format!("{what} end '{id}' precedes its start"),
            t.part,
            t.range,
        ));
        return None;
    }
    if ge <= gs {
        doc.diagnostics.push(err(
            E_EMPTY,
            format!("{what} '{id}' covers no content"),
            s.part,
            s.range,
        ));
        return None;
    }
    Some(Span {
        part: s.part,
        gs,
        ge,
    })
}

fn pair_spans(doc: &mut Doc, spans: &BTreeMap<String, Ends>) {
    for (id, e) in spans {
        if e.start.len() > 1 || e.end.len() > 1 {
            let p = e.start.first().or(e.end.first());
            doc.diagnostics.push(err(
                E_DUP_ID,
                format!(
                    "ID '{id}' has {} start and {} end markers (one span per note, AN15)",
                    e.start.len(),
                    e.end.len()
                ),
                p.map_or(PartName::Body, |p| p.part),
                p.and_then(|p| p.range),
            ));
            continue;
        }
        if let Some(span) = pair_one(doc, id, e, "span") {
            doc.ann.insert(id.clone(), span);
        }
    }
}

/// 04 M9 (phase 08 decision D): annotation, anchor and nesting caps.
fn check_budget(doc: &mut Doc) {
    let count = |fam: Family| -> usize {
        let mut ids = BTreeSet::new();
        for p in &doc.parts {
            for m in &p.lexed.markers {
                if m.family == fam {
                    ids.insert(m.id.as_str());
                }
            }
        }
        ids.len()
    };
    let anns = count(Family::Ann);
    let anchors = count(Family::Anchor);
    if anns > MAX_ANNOTATIONS {
        doc.diagnostics.push(rc_error(
            E_BUDGET,
            format!("the entry has {anns} annotations; at most {MAX_ANNOTATIONS} are allowed"),
        ));
    }
    if anchors > MAX_ANCHORS {
        doc.diagnostics.push(rc_error(
            E_BUDGET,
            format!("the entry has {anchors} anchors; at most {MAX_ANCHORS} are allowed"),
        ));
    }
    let too_deep = doc
        .parts
        .iter()
        .map(|p| &p.md)
        .chain(doc.notes.iter().map(|n| &n.md))
        .any(nests_too_deep);
    if too_deep {
        doc.diagnostics.push(nesting_error());
    }
}

/// Whether block quotes and lists, or inline elements, nest deeper than
/// [`MAX_NESTING`] (04 M9). Walks at most `MAX_NESTING + 1` parents per node.
pub fn nests_too_deep(md: &Markdown) -> bool {
    (0..md.nodes.len()).any(|i| {
        let mut block = 0;
        let mut inline = 0;
        let mut cur = Some(i);
        while let Some(c) = cur {
            let Some(x) = md.nodes.get(c) else { break };
            if x.kind.is_inline() {
                inline += 1;
            } else if matches!(x.kind, NodeKind::BlockQuote | NodeKind::List(_)) {
                block += 1;
            }
            if block > MAX_NESTING || inline > MAX_NESTING {
                return true;
            }
            cur = x.parent;
        }
        false
    })
}

/// The `E-BUDGET` error for [`nests_too_deep`].
pub fn nesting_error() -> Diagnostic {
    rc_error(
        E_BUDGET,
        format!("the entry nests deeper than {MAX_NESTING} levels"),
    )
}

/// N-ORDER and N-TIE (AN3, AN17): numbers by (part rank, gs, ge, ID); then
/// cover sets, anchor starts and number positions (N-MARKER, AN14).
fn number(doc: &mut Doc) {
    let mut order: Vec<(usize, usize, usize, &String)> = doc
        .ann
        .iter()
        .map(|(id, s)| (part_rank(s.part), s.gs, s.ge, id))
        .collect();
    order.sort();
    let ids: Vec<String> = order.into_iter().map(|(_, _, _, id)| id.clone()).collect();
    for (n, id) in ids.iter().enumerate() {
        doc.numbers.insert(id.clone(), n + 1);
    }
    for p in &mut doc.parts {
        let mut names = Vec::new();
        let mut spans = Vec::new();
        for id in &ids {
            let Some(s) = doc.ann.get(id).filter(|s| s.part == p.name) else {
                continue;
            };
            names.push(id.clone());
            spans.push((s.gs, s.ge));
            p.ends_after.entry(s.ge - 1).or_default().push(id.clone());
        }
        p.cover = Covers::build(p.md.atoms.len(), names, &spans);
        // A range anchor's first atom, and the atom after its last, bound
        // a citation group (N-CITE-GROUP).
        let mut bounds = BTreeSet::new();
        for (xid, x) in &doc.anchors {
            if x.part == p.name && x.block.is_none() {
                p.anchor_starts.entry(x.gs).or_default().push(xid.clone());
                bounds.insert(x.gs);
                bounds.insert(x.ge);
            }
        }
        p.cite_groups = segments::cite_groups(p, &bounds);
    }
    if let Some(body) = doc.part(PartName::Body) {
        let cites = cite::Numbering::of(body);
        let over = cites.over_budget(&body.cite_groups);
        doc.cites = cites;
        doc.diagnostics
            .extend(over.map(|d| d.with_part(PartName::Body.as_str())));
    }
}

#[cfg(test)]
mod tests;
