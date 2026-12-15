//! Segments (spec §3.1; AN12, AN13, AN16; D7).
//!
//! A segment is a maximal run of consecutive text atoms with the same leaf
//! block, the same inline element path (the particular `strong`, `em`, `del`
//! and `a` instances) and the same cover set. Every other atom is a segment
//! of its own, and a range anchor's first atom starts a new segment (draft 3).
//! Adjacent-citation groups (N-CITE-GROUP) come with phase 10.

use std::collections::BTreeMap;
use std::ops::Range;

use super::{PartDoc, is_block_atom};
use crate::markdown::{AtomKind, Markdown};

/// The block a segment sits in: the innermost block node above its atoms,
/// or a block atom on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Leaf {
    /// A node in [`Markdown::nodes`] (paragraph, heading, item, cell…).
    Node(usize),
    /// A block atom (code block, HTML block, thematic break).
    Atom(usize),
}

/// One segment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    /// Its atoms (indices in [`Markdown::atoms`]).
    pub atoms: Range<usize>,
    /// Its leaf block.
    pub leaf: Leaf,
    /// The inline elements around it, outermost first (node indices).
    pub path: Vec<usize>,
    /// Whether it is a single non-text atom.
    pub solo: bool,
}

/// Whether an atom is text: a character, an escape, an entity or a break.
pub fn is_text(kind: AtomKind) -> bool {
    matches!(
        kind,
        AtomKind::Char | AtomKind::Escape | AtomKind::Entity | AtomKind::SoftBreak
    )
}

/// An atom's leaf block.
pub fn leaf_of(md: &Markdown, atom: usize) -> Leaf {
    if md.atoms.get(atom).is_some_and(|a| is_block_atom(a.kind)) {
        return Leaf::Atom(atom);
    }
    let mut cur = md.atom_node.get(atom).copied().flatten();
    while let Some(n) = cur {
        let Some(node) = md.nodes.get(n) else { break };
        if !node.kind.is_inline() {
            return Leaf::Node(n);
        }
        cur = node.parent;
    }
    // Text outside any node can't happen in a block profile; treat it as
    // its own block rather than panic.
    Leaf::Atom(atom)
}

/// An atom's inline element path below its leaf block, outermost first.
pub fn path_of(md: &Markdown, atom: usize) -> Vec<usize> {
    let mut path = Vec::new();
    let mut cur = md.atom_node.get(atom).copied().flatten();
    while let Some(n) = cur {
        let Some(node) = md.nodes.get(n) else { break };
        if !node.kind.is_inline() {
            break;
        }
        path.push(n);
        cur = node.parent;
    }
    path.reverse();
    path
}

/// The segments of a part whose cover sets and anchor starts are set, as
/// [`super::analyse`] leaves them.
pub fn build(part: &PartDoc) -> Vec<Segment> {
    let md = &part.md;
    let mut segs: Vec<Segment> = Vec::new();
    for (i, a) in md.atoms.iter().enumerate() {
        let leaf = leaf_of(md, i);
        let path = path_of(md, i);
        let solo = !is_text(a.kind);
        let cut = part.anchor_starts.contains_key(&i);
        let joins = segs.last().is_some_and(|s| {
            !solo
                && !s.solo
                && !cut
                && s.leaf == leaf
                && s.path == path
                && part.cover.set_of(s.atoms.start) == part.cover.set_of(i)
        });
        match segs.last_mut() {
            Some(s) if joins => s.atoms.end = i + 1,
            _ => segs.push(Segment {
                atoms: i..i + 1,
                leaf,
                path,
                solo,
            }),
        }
    }
    segs
}

/// The AN12 self-check (spec §3.1): for each annotation of the part, the
/// segments whose cover contains it are exactly its atoms. Returns the IDs
/// that fail.
pub fn self_check(
    part: &PartDoc,
    segs: &[Segment],
    spans: &[(String, Range<usize>)],
) -> Vec<String> {
    // Each ID's lit segments, in order: one pass over the segments.
    let mut lit: BTreeMap<&str, Vec<Range<usize>>> = BTreeMap::new();
    for sg in segs {
        for id in part.cover.of(sg.atoms.start) {
            lit.entry(id).or_default().push(sg.atoms.clone());
        }
    }
    let mut bad = Vec::new();
    for (id, atoms) in spans {
        let runs = lit.get(id.as_str()).map_or(&[][..], Vec::as_slice);
        let mut at = atoms.start;
        let exact = runs.iter().all(|r| {
            let ok = r.start == at;
            at = r.end;
            ok
        }) && at == atoms.end;
        if !exact {
            bad.push(id.clone());
        }
    }
    bad
}
