//! comrak 1.4.0 adapter: sourcepos (line, byte column) -> spec §1.7 atoms. S13 spike code.

use crate::atoms::{image_kind, split_text, Atom, Kind, Shape};
use crate::Profile;
use comrak::nodes::{AstNode, NodeValue, Sourcepos};
use comrak::{Arena, Options};
use std::ops::Range;

pub fn options(p: &Profile, math: bool) -> Options<'static> {
    let mut o = Options::default();
    o.extension.table = true;
    o.extension.strikethrough = true;
    o.extension.tasklist = true;
    o.extension.autolink = p.gfm_autolink;
    o.extension.footnotes = p.footnotes;
    o.extension.math_dollars = math;
    o.parse.escaped_char_spans = true; // keep `\*` as its own node (one atom)
    o
}

pub struct Out {
    pub atoms: Vec<Atom>,
    pub shape: Shape,
    pub errors: Vec<String>,
    pub tasks: usize,
    pub footnote_refs: usize,
    pub tables: usize,
    pub strike: usize,
    pub links: usize,
}

struct Ctx<'s> {
    src: &'s str,
    lines: Vec<usize>,
    o: Out,
}

impl Ctx<'_> {
    fn range(&self, sp: Sourcepos) -> Range<usize> {
        let at = |l: usize, c: usize| self.lines.get(l.wrapping_sub(1)).map_or(self.src.len(), |s| s + c - 1);
        let a = at(sp.start.line, sp.start.column.max(1));
        let b = at(sp.end.line, sp.end.column.max(1)) + 1;
        a.min(self.src.len())..b.min(self.src.len()).max(a.min(self.src.len()))
    }
    fn push(&mut self, r: Range<usize>, kind: Kind) {
        self.o.atoms.push(Atom { start: r.start, end: r.end, kind });
    }
}

fn walk<'a>(c: &mut Ctx<'_>, n: &'a AstNode<'a>) {
    let (value, sp) = {
        let d = n.data();
        (d.value.clone(), d.sourcepos)
    };
    let r = c.range(sp);
    let src = c.src;
    match value {
        NodeValue::Text(t) => {
            if split_text(src, r.clone(), &t, &mut c.o.atoms).is_none() {
                c.o.errors.push(format!("text {:?} vs source {:?} at {:?}", t, &src[r], sp));
            }
            return;
        }
        NodeValue::Escaped => return c.push(r, Kind::Text),
        NodeValue::SoftBreak => {
            let nl = src[r.start..].find('\n').map_or(r.start, |k| r.start + k);
            return c.push(nl..nl + 1, Kind::Soft);
        }
        NodeValue::LineBreak => return c.push(r, Kind::Hard),
        NodeValue::Code(_) => {
            c.o.shape.skip.push(r.clone());
            return c.push(r, Kind::Code);
        }
        NodeValue::Math(m) => return c.push(r, if m.display_math { Kind::MathD } else { Kind::Math }),
        NodeValue::HtmlInline(_) => {
            c.o.shape.skip.push(r.clone());
            return c.push(r, Kind::Html);
        }
        NodeValue::HtmlBlock(_) => {
            let e = r.start + src[r.clone()].trim_end().len();
            return c.push(r.start..e, Kind::Html);
        }
        NodeValue::ThematicBreak(_) => return c.push(r, Kind::Rule),
        NodeValue::CodeBlock(cb) => {
            let s = &src[r.clone()];
            let (mut a, mut b) = (r.start, r.start + s.trim_end_matches('\n').len());
            if !cb.fenced {
                a += s.len() - s.trim_start().len();
                b = r.start + s.trim_end().len();
            }
            return c.push(a..b, Kind::CodeBlock);
        }
        NodeValue::Image(l) => {
            c.o.shape.skip.push(r.clone());
            return c.push(r, image_kind(&l.url));
        }
        NodeValue::Link(_) if src[r.clone()].starts_with('<') || !src[r.clone()].starts_with('[') => {
            // `<…>` autolink or a GFM extended autolink literal: one atom (spec §1.7).
            c.o.shape.skip.push(r.clone());
            return c.push(r, Kind::Html);
        }
        NodeValue::Link(_) => {
            c.o.links += 1;
            let mut text: Option<Range<usize>> = None;
            for ch in n.children() {
                let cr = c.range(ch.data().sourcepos);
                let t = text.get_or_insert(cr.clone());
                t.start = t.start.min(cr.start);
                t.end = t.end.max(cr.end);
            }
            c.o.shape.links.push((r.clone(), text.unwrap_or(r.start + 1..r.start + 1)));
        }
        NodeValue::Paragraph | NodeValue::Heading(_) | NodeValue::TableCell => c.o.shape.leaves.push(r),
        NodeValue::Table(_) => c.o.tables += 1,
        NodeValue::Strikethrough(_) => c.o.strike += 1,
        NodeValue::TaskItem(_) => c.o.tasks += 1,
        NodeValue::FootnoteReference(_) => c.o.footnote_refs += 1,
        _ => {}
    }
    for ch in n.children() {
        walk(c, ch);
    }
}

pub fn atomize(src: &str, p: &Profile, math: bool) -> Out {
    let arena = Arena::new();
    let opts = options(p, math);
    let root = comrak::parse_document(&arena, src, &opts);
    let mut lines = vec![0];
    lines.extend(src.match_indices('\n').map(|(i, _)| i + 1));
    let mut c = Ctx { src, lines, o: Out { atoms: vec![], shape: Shape::default(), errors: vec![],
        tasks: 0, footnote_refs: 0, tables: 0, strike: 0, links: 0 } };
    walk(&mut c, root);
    c.o.atoms.sort();
    c.o
}
