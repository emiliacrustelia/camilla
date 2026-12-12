//! pulldown-cmark 0.13.6 adapter: offset iterator -> spec §1.7 atoms. S13 spike code.

use crate::atoms::{image_kind, split_text, Atom, Kind, Shape};
use crate::Profile;
use pulldown_cmark::{CodeBlockKind, Event, LinkType, Options, Parser, Tag, TagEnd};
use std::ops::Range;

pub fn options(p: &Profile, math: bool) -> Options {
    let mut o = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    if p.footnotes {
        o |= Options::ENABLE_FOOTNOTES;
    }
    if math {
        o |= Options::ENABLE_MATH;
    }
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

pub fn atomize(src: &str, p: &Profile, math: bool) -> Out {
    let mut o = Out { atoms: vec![], shape: Shape::default(), errors: vec![], tasks: 0,
        footnote_refs: 0, tables: 0, strike: 0, links: 0 };
    let mut opaque = 0usize; // >0 inside an image, autolink or code block
    let mut items: Vec<Option<usize>> = vec![]; // tight-list item text start, if open
    let mut html_block = false;
    let mut link_stack: Vec<(Range<usize>, Option<Range<usize>>)> = vec![];
    for (ev, r) in Parser::new_ext(src, options(p, math)).into_offset_iter() {
        // Track link text extents (children ranges) for the math plug-in.
        if let Some((_, text)) = link_stack.last_mut() {
            if !matches!(ev, Event::End(TagEnd::Link)) {
                let t = text.get_or_insert(r.clone());
                t.start = t.start.min(r.start);
                t.end = t.end.max(r.end);
            }
        }
        // Tight list items have no Paragraph event: their text up to the first
        // nested block is an inline leaf too.
        let block_start = matches!(&ev, Event::Start(Tag::Paragraph | Tag::List(_) | Tag::CodeBlock(_)
            | Tag::BlockQuote(_) | Tag::Heading { .. } | Tag::Table(_) | Tag::HtmlBlock | Tag::Item));
        if block_start || matches!(ev, Event::End(TagEnd::Item)) {
            if let Some(slot) = items.last_mut() {
                if let Some(s0) = slot.take() {
                    let e = o.atoms.last().map_or(s0, |a| a.end.max(s0));
                    if e > s0 {
                        o.shape.leaves.push(s0..e);
                    }
                }
            }
        }
        match ev {
            Event::Start(Tag::Item) => items.push(Some(r.start)),
            Event::End(TagEnd::Item) => { items.pop(); }
            Event::Start(Tag::HtmlBlock) => {
                let e = r.start + src[r.clone()].trim_end().len();
                o.atoms.push(Atom { start: r.start, end: e, kind: Kind::Html });
                html_block = true;
            }
            Event::End(TagEnd::HtmlBlock) => html_block = false,
            Event::Html(_) if html_block => {}
            Event::Start(Tag::Image { dest_url, .. }) => {
                if opaque == 0 {
                    o.atoms.push(Atom { start: r.start, end: r.end, kind: image_kind(&dest_url) });
                    o.shape.skip.push(r.clone());
                }
                opaque += 1;
            }
            Event::End(TagEnd::Image) => opaque -= 1,
            Event::Start(Tag::Link { link_type: LinkType::Autolink | LinkType::Email, .. }) => {
                o.atoms.push(Atom { start: r.start, end: r.end, kind: Kind::Html });
                o.shape.skip.push(r.clone());
                opaque += 1;
                link_stack.push((r, None));
            }
            Event::Start(Tag::Link { .. }) => {
                o.links += 1;
                link_stack.push((r, None));
            }
            Event::End(TagEnd::Link) => {
                if let Some((whole, text)) = link_stack.pop() {
                    if src[whole.clone()].starts_with('<') {
                        opaque -= 1;
                    } else {
                        o.shape.links.push((whole.clone(), text.unwrap_or(whole.start + 1..whole.start + 1)));
                    }
                }
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                let s = &src[r.clone()];
                let mut a = r.start;
                let mut b = r.start + s.trim_end_matches('\n').len();
                if let CodeBlockKind::Indented = kind {
                    a += s.len() - s.trim_start().len();
                    b = r.start + s.trim_end().len();
                }
                o.atoms.push(Atom { start: a, end: b, kind: Kind::CodeBlock });
                opaque += 1;
            }
            Event::End(TagEnd::CodeBlock) => opaque -= 1,
            Event::Start(Tag::Paragraph | Tag::Heading { .. } | Tag::TableCell) => o.shape.leaves.push(r),
            Event::Start(Tag::Table(_)) => o.tables += 1,
            Event::Start(Tag::Strikethrough) => o.strike += 1,
            _ if opaque > 0 => {}
            Event::Text(t) => {
                let mut r = r;
                // pulldown-cmark drops the backslash of an escape from the range.
                let prev_end = o.atoms.last().map_or(0, |a| a.end);
                if r.start > prev_end && src.as_bytes()[r.start - 1] == b'\\'
                    && src.as_bytes().get(r.start).is_some_and(u8::is_ascii_punctuation)
                {
                    r.start -= 1;
                }
                if split_text(src, r.clone(), &t, &mut o.atoms).is_none() {
                    o.errors.push(format!("text {:?} vs source {:?}", t, &src[r]));
                }
            }
            Event::Code(_) => {
                o.atoms.push(Atom { start: r.start, end: r.end, kind: Kind::Code });
                o.shape.skip.push(r);
            }
            Event::InlineMath(_) => o.atoms.push(Atom { start: r.start, end: r.end, kind: Kind::Math }),
            Event::DisplayMath(_) => o.atoms.push(Atom { start: r.start, end: r.end, kind: Kind::MathD }),
            Event::Html(_) | Event::InlineHtml(_) => {
                let e = r.start + src[r.clone()].trim_end().len();
                o.atoms.push(Atom { start: r.start, end: e, kind: Kind::Html });
                o.shape.skip.push(r);
            }
            Event::SoftBreak => {
                let nl = src[r.clone()].find('\n').map_or(r.start, |k| r.start + k);
                o.atoms.push(Atom { start: nl, end: nl + 1, kind: Kind::Soft });
            }
            Event::HardBreak => o.atoms.push(Atom { start: r.start, end: r.end, kind: Kind::Hard }),
            Event::Rule => o.atoms.push(Atom { start: r.start, end: r.start + src[r].trim_end().len(), kind: Kind::Rule }),
            Event::TaskListMarker(_) => o.tasks += 1,
            Event::FootnoteReference(_) => o.footnote_refs += 1,
            _ => {}
        }
    }
    o.atoms.sort();
    o
}
