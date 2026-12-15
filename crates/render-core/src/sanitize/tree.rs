//! The sanitizer's tree (04 M6; phase 09 decision A): a small arena that
//! html5ever builds through [`TreeSink`] and that the SVG reader fills
//! directly.
//!
//! The arena keeps memory bounded (04 M9, phase 09 decision D). Past the
//! node cap, or once a node lands deeper than the depth cap, the tree is
//! marked over budget. From then on the sink still hands html5ever a
//! distinct element for every element it creates, so the tree builder's
//! own state stays consistent, but each is slim (a name, no attributes),
//! text and comments are not kept, and nothing is attached. The caller
//! stops feeding input at the next chunk and discards the tree.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::fmt;
use std::marker::PhantomData;
use std::rc::Rc;

use html5ever::interface::{ElemName, ElementFlags, NodeOrText, QuirksMode, TreeSink};
use html5ever::tendril::StrTendril;
use html5ever::{Attribute, LocalName, Namespace, QualName, local_name, ns};

/// A node's index in [`Tree::nodes`].
pub(crate) type NodeId = usize;

/// The document node, the root of every tree.
pub(crate) const DOCUMENT: NodeId = 0;
/// A node that is never attached: what a non-template element's template
/// contents would be, and what non-elements become past a cap.
pub(crate) const OVERFLOW: NodeId = 1;

/// What a node is.
#[derive(Debug)]
pub(crate) enum Data {
    Document,
    Element {
        name: QualName,
        attrs: Vec<Attribute>,
        /// A `template`'s contents, a separate fragment (dropped with the
        /// element, phase 09 decision C).
        template: Option<NodeId>,
        /// The input line the element starts on, for E-POLICY.
        line: u64,
        /// A MathML `annotation-xml` whose `encoding` is `text/html` or
        /// `application/xhtml+xml`: an HTML integration point, so its
        /// content parses as HTML, as in browsers (04 T4.4).
        html_point: bool,
    },
    Text(StrTendril),
    /// A comment, processing instruction, doctype or template contents:
    /// never output.
    Other,
}

#[derive(Debug)]
pub(crate) struct Node {
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
    /// The depth the node had when it was attached; the walk checks the
    /// final depth again.
    depth: u32,
    pub data: Data,
}

/// A parsed tree.
#[derive(Debug)]
pub(crate) struct Tree {
    pub nodes: Vec<Node>,
    /// Nodes plus attributes, which the node cap counts.
    units: usize,
}

/// What a node counts against the node cap: itself and its attributes.
fn weight(data: &Data) -> usize {
    match data {
        Data::Element { attrs, .. } => attrs.len().saturating_add(1),
        _ => 1,
    }
}

impl Tree {
    /// An empty tree: the document node and the overflow placeholder.
    pub(crate) fn new() -> Self {
        let root = |data| Node {
            parent: None,
            children: Vec::new(),
            depth: 0,
            data,
        };
        Tree {
            nodes: vec![root(Data::Document), root(Data::Other)],
            units: 0,
        }
    }

    /// Appends a node under `parent`; `None` past the caps.
    pub(crate) fn push(&mut self, parent: NodeId, data: Data, caps: Caps) -> Option<NodeId> {
        let depth = self.nodes.get(parent)?.depth.saturating_add(1);
        let units = self.units.saturating_add(weight(&data));
        if units > caps.nodes || depth > caps.depth {
            return None;
        }
        self.units = units;
        self.nodes.push(Node {
            parent: Some(parent),
            children: Vec::new(),
            depth,
            data,
        });
        let id = self.nodes.len() - 1;
        self.nodes.get_mut(parent)?.children.push(id);
        Some(id)
    }

    /// The element's name, if `id` is an element.
    pub(crate) fn name(&self, id: NodeId) -> Option<&QualName> {
        match &self.nodes.get(id)?.data {
            Data::Element { name, .. } => Some(name),
            _ => None,
        }
    }
}

/// The caps a tree is built under (04 M9).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Caps {
    pub nodes: usize,
    pub depth: u32,
}

/// What the caller watches while it feeds input.
#[derive(Debug, Default)]
pub(crate) struct State {
    /// A cap was passed: the tree is incomplete and must be discarded.
    pub over: Cell<bool>,
}

/// The html5ever sink that builds a [`Tree`].
pub(crate) struct Sink {
    nodes: RefCell<Vec<Node>>,
    /// Nodes plus attributes so far (the node cap counts both).
    units: Cell<usize>,
    caps: Caps,
    state: Rc<State>,
    line: Cell<u64>,
    /// The name handed out for anything that isn't an element.
    placeholder: QualName,
}

impl Sink {
    pub(crate) fn new(caps: Caps, state: Rc<State>) -> Self {
        Sink {
            nodes: RefCell::new(Tree::new().nodes),
            units: Cell::new(0),
            caps,
            state,
            line: Cell::new(1),
            placeholder: QualName::new(None, ns!(html), local_name!("span")),
        }
    }

    fn over(&self) -> bool {
        self.state.over.get()
    }

    fn alloc(&self, data: Data) -> NodeId {
        let units = self.units.get().saturating_add(weight(&data));
        self.units.set(units);
        if units > self.caps.nodes {
            self.state.over.set(true);
        }
        let data = if self.over() {
            match data {
                // html5ever needs a distinct handle with the right name
                // for every element, or its stack of open elements goes
                // wrong; the rest is dropped.
                Data::Element {
                    name,
                    line,
                    html_point,
                    ..
                } => Data::Element {
                    name,
                    attrs: Vec::new(),
                    template: None,
                    line,
                    html_point,
                },
                _ => return OVERFLOW,
            }
        } else {
            data
        };
        let mut nodes = self.nodes.borrow_mut();
        nodes.push(Node {
            parent: None,
            children: Vec::new(),
            depth: 0,
            data,
        });
        nodes.len() - 1
    }

    /// Detaches `child` from its parent, if it has one.
    fn detach(nodes: &mut [Node], child: NodeId) {
        let Some(parent) = nodes.get_mut(child).and_then(|c| c.parent.take()) else {
            return;
        };
        if let Some(siblings) = nodes.get_mut(parent).map(|p| &mut p.children)
            && let Some(i) = siblings.iter().position(|&c| c == child)
        {
            siblings.remove(i);
        }
    }

    /// Puts the detached `child` under `parent` at `index` (the end when
    /// `None`) and records its depth; marks the tree over budget past the
    /// depth cap.
    fn attach(&self, nodes: &mut [Node], parent: NodeId, index: Option<usize>, child: NodeId) {
        let Some(depth) = nodes.get(parent).map(|p| p.depth.saturating_add(1)) else {
            return;
        };
        if let Some(c) = nodes.get_mut(child) {
            c.parent = Some(parent);
            c.depth = depth;
        }
        if let Some(siblings) = nodes.get_mut(parent).map(|p| &mut p.children) {
            match index {
                Some(i) => siblings.insert(i.min(siblings.len()), child),
                None => siblings.push(child),
            }
        }
        if depth > self.caps.depth {
            self.state.over.set(true);
        }
    }

    /// Appends text to `parent` at `index` (the end when `None`), merging
    /// it with an adjacent text node as html5ever requires.
    fn insert_text(&self, parent: NodeId, index: Option<usize>, text: StrTendril) {
        if self.over() || parent == OVERFLOW {
            return;
        }
        let merged = {
            let mut nodes = self.nodes.borrow_mut();
            let before = nodes.get(parent).and_then(|p| match index {
                Some(0) => None,
                Some(i) => p.children.get(i - 1).copied(),
                None => p.children.last().copied(),
            });
            match before.and_then(|b| nodes.get_mut(b)).map(|n| &mut n.data) {
                Some(Data::Text(t)) => {
                    t.push_tendril(&text);
                    true
                }
                _ => false,
            }
        };
        if merged {
            return;
        }
        let id = self.alloc(Data::Text(text));
        if id != OVERFLOW {
            self.attach(&mut self.nodes.borrow_mut(), parent, index, id);
        }
    }

    /// Inserts the node `child` into `parent` at `index` (the end when
    /// `None`).
    fn insert_node(&self, parent: NodeId, index: Option<usize>, child: NodeId) {
        if self.over() || parent == OVERFLOW || child == OVERFLOW || parent == child {
            return;
        }
        let mut nodes = self.nodes.borrow_mut();
        Self::detach(&mut nodes, child);
        self.attach(&mut nodes, parent, index, child);
    }

    fn insert(&self, parent: NodeId, index: Option<usize>, child: NodeOrText<NodeId>) {
        match child {
            NodeOrText::AppendNode(n) => self.insert_node(parent, index, n),
            NodeOrText::AppendText(t) => self.insert_text(parent, index, t),
        }
    }
}

/// An element's name, as html5ever asks for it. It owns a clone (atoms
/// are reference-counted), so no borrow of the arena outlives the call:
/// html5ever may change the tree while it holds a name.
pub(crate) struct Name<'a> {
    name: QualName,
    _sink: PhantomData<&'a ()>,
}

impl fmt::Debug for Name<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.name.fmt(f)
    }
}

impl ElemName for Name<'_> {
    fn ns(&self) -> &Namespace {
        &self.name.ns
    }
    fn local_name(&self) -> &LocalName {
        &self.name.local
    }
}

impl TreeSink for Sink {
    type Handle = NodeId;
    type Output = Tree;
    type ElemName<'a>
        = Name<'a>
    where
        Self: 'a;

    fn finish(self) -> Tree {
        Tree {
            nodes: self.nodes.into_inner(),
            units: self.units.get(),
        }
    }

    fn parse_error(&self, _msg: Cow<'static, str>) {}

    fn get_document(&self) -> NodeId {
        DOCUMENT
    }

    fn elem_name<'a>(&'a self, target: &'a NodeId) -> Name<'a> {
        let name = match self.nodes.borrow().get(*target).map(|n| &n.data) {
            Some(Data::Element { name, .. }) => name.clone(),
            _ => self.placeholder.clone(),
        };
        Name {
            name,
            _sink: PhantomData,
        }
    }

    fn create_element(&self, name: QualName, attrs: Vec<Attribute>, flags: ElementFlags) -> NodeId {
        let template = if flags.template && !self.over() {
            Some(self.alloc(Data::Other))
        } else {
            None
        };
        self.alloc(Data::Element {
            name,
            attrs,
            template,
            line: self.line.get(),
            html_point: flags.mathml_annotation_xml_integration_point,
        })
    }

    fn is_mathml_annotation_xml_integration_point(&self, handle: &NodeId) -> bool {
        matches!(
            self.nodes.borrow().get(*handle).map(|n| &n.data),
            Some(Data::Element {
                html_point: true,
                ..
            })
        )
    }

    fn create_comment(&self, _text: StrTendril) -> NodeId {
        self.alloc(Data::Other)
    }

    fn create_pi(&self, _target: StrTendril, _data: StrTendril) -> NodeId {
        self.alloc(Data::Other)
    }

    fn append(&self, parent: &NodeId, child: NodeOrText<NodeId>) {
        if *parent != OVERFLOW {
            self.insert(*parent, None, child);
        }
    }

    fn append_based_on_parent_node(
        &self,
        element: &NodeId,
        prev_element: &NodeId,
        child: NodeOrText<NodeId>,
    ) {
        let has_parent = self
            .nodes
            .borrow()
            .get(*element)
            .is_some_and(|n| n.parent.is_some());
        if has_parent {
            self.append_before_sibling(element, child);
        } else {
            self.append(prev_element, child);
        }
    }

    fn append_doctype_to_document(&self, _: StrTendril, _: StrTendril, _: StrTendril) {}

    fn get_template_contents(&self, target: &NodeId) -> NodeId {
        match self.nodes.borrow().get(*target).map(|n| &n.data) {
            Some(Data::Element {
                template: Some(t), ..
            }) => *t,
            _ => OVERFLOW,
        }
    }

    fn same_node(&self, x: &NodeId, y: &NodeId) -> bool {
        x == y
    }

    fn set_quirks_mode(&self, _mode: QuirksMode) {}

    fn append_before_sibling(&self, sibling: &NodeId, new_node: NodeOrText<NodeId>) {
        let place = {
            let nodes = self.nodes.borrow();
            nodes.get(*sibling).and_then(|s| {
                let parent = s.parent?;
                let i = nodes
                    .get(parent)?
                    .children
                    .iter()
                    .position(|c| c == sibling)?;
                Some((parent, i))
            })
        };
        let Some((parent, i)) = place else {
            return;
        };
        if let NodeOrText::AppendNode(n) = &new_node {
            // Moving a node from earlier under the same parent shifts the
            // sibling's index.
            let earlier = {
                let nodes = self.nodes.borrow();
                nodes.get(*n).and_then(|c| c.parent) == Some(parent)
                    && nodes
                        .get(parent)
                        .and_then(|p| p.children.get(..i))
                        .is_some_and(|before| before.contains(n))
            };
            if earlier {
                self.insert(parent, Some(i - 1), new_node);
                return;
            }
        }
        self.insert(parent, Some(i), new_node);
    }

    fn add_attrs_if_missing(&self, target: &NodeId, attrs: Vec<Attribute>) {
        if let Some(Data::Element { attrs: have, .. }) = self
            .nodes
            .borrow_mut()
            .get_mut(*target)
            .map(|n| &mut n.data)
        {
            for a in attrs {
                if !have.iter().any(|h| h.name == a.name) {
                    have.push(a);
                }
            }
        }
    }

    fn remove_from_parent(&self, target: &NodeId) {
        if *target != OVERFLOW && !self.over() {
            Self::detach(&mut self.nodes.borrow_mut(), *target);
        }
    }

    fn reparent_children(&self, node: &NodeId, new_parent: &NodeId) {
        if *node == OVERFLOW || *new_parent == OVERFLOW || node == new_parent || self.over() {
            return;
        }
        let moved = match self.nodes.borrow_mut().get_mut(*node) {
            Some(n) => std::mem::take(&mut n.children),
            None => return,
        };
        for child in moved {
            if let Some(c) = self.nodes.borrow_mut().get_mut(child) {
                c.parent = None;
            }
            self.insert_node(*new_parent, None, child);
        }
    }

    fn set_current_line(&self, line_number: u64) {
        self.line.set(line_number);
    }

    fn allow_declarative_shadow_roots(&self, _intended_parent: &NodeId) -> bool {
        // A page load would attach a shadow root; the sanitizer drops
        // `template` with its contents instead (phase 09 decision C).
        false
    }
}
