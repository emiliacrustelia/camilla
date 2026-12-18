//! Pictures and videos in a page part (R7, DEC-15; phase 13), on the tree
//! step 1 already parsed, so assembly reads the part once.
//!
//! - Every `<img>` but the first in document order gets `loading="lazy"`
//!   unless it has a `loading`: the first is likely in view, the rest load
//!   as the reader scrolls to them.
//! - An `<img>` with neither `width` nor `height` whose `src` the caller
//!   sizes (a medium of the page's entry, or a module asset of its chain)
//!   gets both. One with only one of them is left as the module wrote it.
//!   Pictures inside a transclusion copy (below an element with
//!   `data-tx-src`) are never sized here: their `src` points at the source
//!   page, and resolving it against the embedding entry's folder could name
//!   another file (04 M12(a); phase 13 decision E).
//! - An `<img>` or `<video>` still without both is counted, with its `src`,
//!   for `W-IMG-SIZE` and `W-VIDEO-SIZE`.

use html5ever::tendril::StrTendril;
use html5ever::{Attribute, LocalName, QualName, ns};

use super::tree::{self, NodeId, Tree};

/// At most this many `src` values are kept per kind; the rest are counted.
pub(crate) const MAX_SAMPLES: usize = 10;

/// The pictures and videos left without both `width` and `height`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Unsized {
    /// How many `<img>`.
    pub images: usize,
    /// The quoted `src` of the first [`MAX_SAMPLES`] of them (`""` when
    /// none).
    pub image_srcs: Vec<String>,
    /// How many `<video>`.
    pub videos: usize,
    /// The quoted `src` of the first [`MAX_SAMPLES`] of them.
    pub video_srcs: Vec<String>,
}

/// The value of plain attribute `name`, if present.
pub(crate) fn attr<'a>(attrs: &'a [Attribute], name: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|a| a.name.ns == ns!() && &*a.name.local == name)
        .map(|a| &*a.value)
}

/// Whether plain attribute `name` is present with a value.
fn has(attrs: &[Attribute], name: &str) -> bool {
    attr(attrs, name).is_some_and(|v| !v.trim_ascii().is_empty())
}

/// Sets plain attribute `name`, replacing any value it had.
pub(crate) fn set(attrs: &mut Vec<Attribute>, name: &str, value: &str) {
    if let Some(a) = attrs
        .iter_mut()
        .find(|a| a.name.ns == ns!() && &*a.name.local == name)
    {
        a.value = StrTendril::from(value);
        return;
    }
    attrs.push(Attribute {
        name: QualName::new(None, ns!(), LocalName::from(name)),
        value: StrTendril::from(value),
    });
}

/// The elements below `root` in document order, each with whether it sits
/// inside a transclusion copy.
pub(crate) fn elements(tree: &Tree, root: NodeId) -> Vec<(NodeId, bool)> {
    let mut out = Vec::new();
    let mut stack = vec![(root, false)];
    while let Some((id, in_copy)) = stack.pop() {
        let Some(node) = tree.nodes.get(id) else {
            continue;
        };
        let mut below = in_copy;
        if let tree::Data::Element { attrs, .. } = &node.data {
            out.push((id, in_copy));
            below |= attr(attrs, "data-tx-src").is_some();
        }
        for &c in node.children.iter().rev() {
            stack.push((c, below));
        }
    }
    out
}

/// Lazy loading, sizes and the count of what stays unsized, as the module
/// docs say; `size` gives a picture's `(width, height)` from its `src`.
pub(crate) fn pass(
    tree: &mut Tree,
    root: NodeId,
    size: &dyn Fn(&str) -> Option<(u32, u32)>,
) -> Unsized {
    let mut out = Unsized::default();
    let mut first = true;
    for (id, in_copy) in elements(tree, root) {
        let Some(tree::Data::Element { name, attrs, .. }) =
            tree.nodes.get_mut(id).map(|n| &mut n.data)
        else {
            continue;
        };
        if name.ns != ns!(html) {
            continue;
        }
        let video = match &*name.local {
            "img" => false,
            "video" => true,
            _ => continue,
        };
        if !video {
            if !first && attr(attrs, "loading").is_none() {
                set(attrs, "loading", "lazy");
            }
            first = false;
            if !in_copy
                && !has(attrs, "width")
                && !has(attrs, "height")
                && let Some((w, h)) = attr(attrs, "src").and_then(size)
            {
                set(attrs, "width", &w.to_string());
                set(attrs, "height", &h.to_string());
            }
        }
        if has(attrs, "width") && has(attrs, "height") {
            continue;
        }
        // Quoted and cut at 64 bytes: a module's `src` can be long.
        let src = crate::diag::shown_code(attr(attrs, "src").unwrap_or_default());
        let (count, srcs) = if video {
            (&mut out.videos, &mut out.video_srcs)
        } else {
            (&mut out.images, &mut out.image_srcs)
        };
        *count += 1;
        if srcs.len() < MAX_SAMPLES {
            srcs.push(src);
        }
    }
    out
}
