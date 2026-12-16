//! Segments (spec §3.1; AN12, AN13, AN16; D7).
//!
//! A segment is a maximal run of consecutive text atoms with the same leaf
//! block, the same inline element path (the particular `strong`, `em`, `del`
//! and `a` instances) and the same cover set. Every other atom is a segment
//! of its own, and a range anchor's first atom starts a new segment (draft 3).
//! An adjacent-citation group is one segment (N-CITE-GROUP, DEC-15).

use std::collections::{BTreeMap, BTreeSet};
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
    let mut skip_to = None;
    for (i, a) in md.atoms.iter().enumerate() {
        if skip_to.is_some_and(|last| i <= last) {
            continue;
        }
        if let Some(&last) = part.cite_groups.get(&i) {
            skip_to = Some(last);
            segs.push(Segment {
                atoms: i..last + 1,
                leaf: leaf_of(md, i),
                path: path_of(md, i),
                solo: true,
            });
            continue;
        }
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

/// Whether an atom is whitespace between citations: a soft break, or a
/// space or tab character (the checker's `is_space`).
fn is_space(md: &Markdown, text: &str, i: usize) -> bool {
    md.atoms.get(i).is_some_and(|a| match a.kind {
        AtomKind::SoftBreak => true,
        AtomKind::Char => matches!(text.get(a.start..a.end), Some(" " | "\t")),
        _ => false,
    })
}

/// Adjacent-citation groups (N-CITE-GROUP, DEC-15), first atom to last
/// atom: maximal runs of two or more citations in one leaf block with only
/// whitespace atoms between them, the same inline element path and cover
/// set throughout, and no range anchor boundary in `bounds` (a range
/// anchor's first atom, or the atom after its last) after the first member
/// up to the last. The same in every style.
pub fn cite_groups(part: &PartDoc, bounds: &BTreeSet<usize>) -> BTreeMap<usize, usize> {
    let md = &part.md;
    let text = part.clean();
    let key = |i: usize| (leaf_of(md, i), path_of(md, i), part.cover.set_of(i));
    let mut groups = BTreeMap::new();
    // The current run: its first and last citation, the last one's key.
    let mut cur: Option<(usize, usize)> = None;
    let mut last_key = None;
    let mut pending: Vec<usize> = Vec::new();
    let close = |cur: Option<(usize, usize)>, groups: &mut BTreeMap<usize, usize>| {
        if let Some((first, last)) = cur
            && last > first
        {
            groups.insert(first, last);
        }
    };
    for (i, a) in md.atoms.iter().enumerate() {
        if a.kind == AtomKind::Cite {
            let k = key(i);
            let ok = cur.is_some_and(|(_, last)| {
                last_key.as_ref() == Some(&k)
                    && pending.iter().all(|&w| key(w) == k)
                    && bounds.range(last + 1..=i).next().is_none()
            });
            if ok {
                if let Some((_, last)) = cur.as_mut() {
                    *last = i;
                }
            } else {
                close(cur, &mut groups);
                cur = Some((i, i));
            }
            last_key = Some(k);
            pending.clear();
        } else if cur.is_some() && is_space(md, text, i) {
            pending.push(i);
        } else {
            close(cur, &mut groups);
            cur = None;
            last_key = None;
            pending.clear();
        }
    }
    close(cur, &mut groups);
    groups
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
