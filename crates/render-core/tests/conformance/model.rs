//! Reading the entry model JSON (`docs/dev/entry-model.md`; spec §1.7,
//! §4.6, §7.1): the atoms of each part with their annotation and anchor
//! IDs, as the oracle's `atom_text` prints them, and, for model cases
//! (spec §5.4), annotation coverage written into a model.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value, json};

/// The parts that hold spans, in number order (AN3, N-ORDER).
pub const SPAN_PARTS: [&str; 3] = ["title", "subtitle", "body"];

/// The block separator of the oracle's views.
pub const PILCROW: &str = " \u{b6} ";

/// One content atom (spec §1.7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Atom {
    /// `atom_text`: characters as text, `$tex$`, `` `code` ``, `![alt]`, …
    pub text: String,
    /// The innermost block holding it, numbered within its part.
    pub block: usize,
    /// Annotation IDs covering it.
    pub ann: Vec<String>,
    /// Range anchor IDs covering it.
    pub anchors: Vec<String>,
}

/// One citation in the body (B5), in document order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cite {
    /// The reference key.
    pub key: String,
    /// Its index in the body's atoms.
    pub atom: usize,
}

/// What the HTML views need from the model: things the markup doesn't
/// carry (spec §3.2 writes no info string, and Chicago citations carry only
/// their b-number).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModelInfo {
    /// The info strings of the body's code blocks, in document order.
    pub code_infos: Vec<String>,
    /// The body's citations, in document order.
    pub cites: Vec<Cite>,
    /// The body's atom texts, for the text of a citation group.
    pub body_texts: Vec<String>,
}

impl ModelInfo {
    /// The text of citations `first ..= last` and every atom between them,
    /// as the oracle prints a citation-group segment (DEC-15).
    pub fn cite_run(&self, first: usize, last: usize) -> Option<String> {
        let a = self.cites.get(first)?.atom;
        let b = self.cites.get(last)?.atom;
        Some(self.body_texts.get(a..=b)?.concat())
    }
}

/// A model, read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Flat {
    /// The atoms of the title, subtitle and body.
    pub parts: BTreeMap<String, Vec<Atom>>,
    /// Block anchors: ID to part and atom range.
    pub block_anchors: BTreeMap<String, (String, usize, usize)>,
    /// `anchors`: ID to kind.
    pub anchor_kinds: BTreeMap<String, String>,
    /// `numbers`.
    pub numbers: Value,
    /// The HTML views' side information.
    pub info: ModelInfo,
    /// The derived `citations`, as written (read by [`super::cites`]).
    pub citations: Option<Value>,
}

impl Flat {
    /// A part's atoms (none for a part that isn't there).
    pub fn atoms(&self, part: &str) -> &[Atom] {
        self.parts.get(part).map_or(&[], Vec::as_slice)
    }

    /// The annotation IDs (`numbers` keys).
    pub fn ann_ids(&self) -> Vec<String> {
        self.numbers
            .as_object()
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default()
    }

    /// The `anchors` view (spec §5.2, `derived_views`): kind, part and the
    /// covered text with ` ¶ ` between blocks.
    pub fn anchors_view(&self) -> Value {
        let mut out = Map::new();
        for (id, kind) in &self.anchor_kinds {
            let (part, text) = if kind == "block" {
                match self.block_anchors.get(id) {
                    Some((part, a, b)) => (
                        part.clone(),
                        join(self.atoms(part).get(*a..*b).unwrap_or_default().iter()),
                    ),
                    None => (String::new(), String::new()),
                }
            } else {
                SPAN_PARTS
                    .iter()
                    .find_map(|p| {
                        let atoms: Vec<&Atom> = self
                            .atoms(p)
                            .iter()
                            .filter(|a| a.anchors.contains(id))
                            .collect();
                        (!atoms.is_empty()).then(|| ((*p).to_owned(), join(atoms.into_iter())))
                    })
                    .unwrap_or_default()
            };
            out.insert(
                id.clone(),
                json!({"kind": kind, "part": part, "text": text}),
            );
        }
        Value::Object(out)
    }
}

/// Atom texts joined, with ` ¶ ` wherever the block changes
/// (`marker_string`, `derived_views`).
pub fn join<'a>(atoms: impl Iterator<Item = &'a Atom>) -> String {
    let mut out = String::new();
    let mut prev = None;
    for a in atoms {
        if prev.is_some_and(|b| b != a.block) {
            out.push_str(PILCROW);
        }
        prev = Some(a.block);
        out.push_str(&a.text);
    }
    out
}

fn str_of<'a>(v: &'a Value, key: &str) -> Result<&'a str, String> {
    v.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("model item without a string {key:?}: {v}"))
}

fn ids(v: &Value, key: &str) -> Result<Vec<String>, String> {
    match v.get(key) {
        None => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|x| {
                x.as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| format!("{key:?} holds a non-string: {v}"))
            })
            .collect(),
        Some(other) => Err(format!("{key:?} is not a list: {other}")),
    }
}

fn items<'a>(v: &'a Value, key: &str) -> Result<&'a [Value], String> {
    v.get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .ok_or_else(|| format!("model value without a list {key:?}: {v}"))
}

/// The text of one atom-like item (`atom_text`).
fn atom_item_text(item: &Value) -> Result<Vec<String>, String> {
    let kind = str_of(item, "type")?;
    Ok(match kind {
        "math" | "display_math" => {
            let tex = str_of(item, "tex")?;
            let display = kind == "display_math"
                || item.get("display").and_then(Value::as_bool) == Some(true);
            // The model keeps display TeX as written, line feeds included,
            // so the canonical writer can reproduce it; the oracle's
            // `atom_text` prints it stripped (annref.py `parse_inline`).
            vec![if display {
                format!("$${}$$", tex.trim())
            } else {
                format!("${tex}$")
            }]
        }
        "code" => vec![format!("`{}`", str_of(item, "text")?)],
        "image" | "picture" => vec![format!("![{}]", str_of(item, "alt")?)],
        "citation" => {
            let loc = item.get("locator").and_then(Value::as_str).unwrap_or("");
            let key = str_of(item, "key")?;
            vec![if loc.is_empty() {
                format!("[@{key}]")
            } else {
                format!("[@{key}, {loc}]")
            }]
        }
        // `\` then a line feed: two atoms, as the oracle reads them.
        "hard_break" => vec!["\\".to_owned(), "\n".to_owned()],
        "html" | "html_block" => vec![str_of(item, "raw")?.to_owned()],
        "autolink" => vec![format!("<{}>", str_of(item, "raw")?)],
        "code_block" => vec![format!(
            "```{}\n{}```",
            str_of(item, "info")?,
            str_of(item, "text")?
        )],
        "rule" => vec!["---".to_owned()],
        "transclusion" => vec![format!(
            "[tx:{}#{}]",
            str_of(item, "entry")?,
            str_of(item, "anchor_ref")?
        )],
        "excerpt" => vec![format!("[ex:{}]", str_of(item, "capture")?)],
        other => return Err(format!("unknown model item type {other:?}")),
    })
}

/// Walks one part, collecting atoms and side information.
struct Walk<'a> {
    part: &'a str,
    atoms: Vec<Atom>,
    next_block: usize,
    block_anchors: BTreeMap<String, (String, usize, usize)>,
    info: ModelInfo,
}

impl Walk<'_> {
    fn inline(&mut self, content: &[Value], block: usize) -> Result<(), String> {
        for item in content {
            let ann = ids(item, "ann")?;
            let anchors = ids(item, "anchors")?;
            if item.get("type").is_none() {
                for ch in str_of(item, "text")?.chars() {
                    self.atoms.push(Atom {
                        text: ch.to_string(),
                        block,
                        ann: ann.clone(),
                        anchors: anchors.clone(),
                    });
                }
                continue;
            }
            if str_of(item, "type")? == "citation" && self.part == "body" {
                self.info.cites.push(Cite {
                    key: str_of(item, "key")?.to_owned(),
                    atom: self.atoms.len(),
                });
            }
            for text in atom_item_text(item)? {
                self.atoms.push(Atom {
                    text,
                    block,
                    ann: ann.clone(),
                    anchors: anchors.clone(),
                });
            }
        }
        Ok(())
    }

    fn fresh(&mut self) -> usize {
        self.next_block += 1;
        self.next_block - 1
    }

    fn blocks(&mut self, blocks: &[Value]) -> Result<(), String> {
        for b in blocks {
            self.block(b)?;
        }
        Ok(())
    }

    fn block(&mut self, b: &Value) -> Result<(), String> {
        let start = self.atoms.len();
        match str_of(b, "type")? {
            "paragraph" | "heading" => {
                let block = self.fresh();
                self.inline(items(b, "content")?, block)?;
            }
            "bullet_list" | "ordered_list" => {
                for item in items(b, "items")? {
                    let blocks = item
                        .as_array()
                        .ok_or_else(|| format!("a list item is not a list of blocks: {item}"))?;
                    self.blocks(blocks)?;
                }
            }
            "blockquote" => self.blocks(items(b, "content")?)?,
            "table" => {
                for row in items(b, "rows")? {
                    let cells = row
                        .as_array()
                        .ok_or_else(|| format!("a table row is not a list: {row}"))?;
                    for cell in cells {
                        let content = cell
                            .as_array()
                            .ok_or_else(|| format!("a table cell is not a list: {cell}"))?;
                        let block = self.fresh();
                        self.inline(content, block)?;
                    }
                }
            }
            kind => {
                if kind == "code_block" {
                    self.info.code_infos.push(str_of(b, "info")?.to_owned());
                }
                let block = self.fresh();
                let ann = ids(b, "ann")?;
                let anchors = ids(b, "anchors")?;
                for text in atom_item_text(b)? {
                    self.atoms.push(Atom {
                        text,
                        block,
                        ann: ann.clone(),
                        anchors: anchors.clone(),
                    });
                }
            }
        }
        if let Some(id) = b.get("anchor_block").and_then(Value::as_str) {
            self.block_anchors.insert(
                id.to_owned(),
                (self.part.to_owned(), start, self.atoms.len()),
            );
        }
        Ok(())
    }
}

/// Reads a model (the `model` member of `parse-entry`'s result).
pub fn flatten(model: &Value) -> Result<Flat, String> {
    let mut flat = Flat {
        numbers: model.get("numbers").cloned().unwrap_or(Value::Null),
        citations: model.get("citations").cloned(),
        ..Flat::default()
    };
    if let Some(anchors) = model.get("anchors").and_then(Value::as_object) {
        for (id, a) in anchors {
            let kind = a
                .get("kind")
                .and_then(Value::as_str)
                .ok_or_else(|| format!("anchor {id:?} without a kind: {a}"))?;
            flat.anchor_kinds.insert(id.clone(), kind.to_owned());
        }
    }
    for part in SPAN_PARTS {
        let mut walk = Walk {
            part,
            atoms: Vec::new(),
            next_block: 0,
            block_anchors: BTreeMap::new(),
            info: ModelInfo::default(),
        };
        let value = model.get(part).unwrap_or(&Value::Null);
        let list = match value {
            Value::Array(list) => list.as_slice(),
            Value::Null if part == "subtitle" => &[],
            other => return Err(format!("model part {part:?} is not a list: {other}")),
        };
        if part == "body" {
            walk.blocks(list)?;
            walk.info.body_texts = walk.atoms.iter().map(|a| a.text.clone()).collect();
            flat.info = walk.info;
        } else {
            walk.inline(list, 0)?;
        }
        flat.block_anchors.append(&mut walk.block_anchors);
        flat.parts.insert(part.to_owned(), walk.atoms);
    }
    Ok(flat)
}

// --- Model cases (spec §5.4) -------------------------------------------------

/// Characters that are Markdown or annotation syntax somewhere; a note put
/// into a model as one plain text item must hold none of them.
pub const SYNTAX_CHARS: &str = "\\`*_[]()!<>&$~#|{}";

/// Coverage `{"ID": [[part, gs, ge], ...]}` (atom ranges, as `from_model`
/// reads them).
pub type Coverage = BTreeMap<String, Vec<(String, usize, usize)>>;

/// Reads the `coverage` section.
pub fn parse_coverage(text: &str) -> Result<Coverage, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("coverage: {e}"))?;
    let obj = v.as_object().ok_or("coverage is not an object")?;
    let mut out = Coverage::new();
    for (id, ranges) in obj {
        let mut list = Vec::new();
        for r in ranges.as_array().ok_or("coverage ranges are not a list")? {
            let bad = || format!("bad coverage range {r}");
            let r = r.as_array().ok_or_else(bad)?;
            let part = r.first().and_then(Value::as_str).ok_or_else(bad)?;
            let gs = r.get(1).and_then(Value::as_u64).ok_or_else(bad)?;
            let ge = r.get(2).and_then(Value::as_u64).ok_or_else(bad)?;
            let gs = usize::try_from(gs).map_err(|_| bad())?;
            let ge = usize::try_from(ge).map_err(|_| bad())?;
            list.push((part.to_owned(), gs, ge));
        }
        out.insert(id.clone(), list);
    }
    Ok(out)
}

/// The IDs in number order (AN3, AN17: part, start, end, ID), so each
/// item's `ann` lists them in that order, as the model contract asks.
fn number_order(cov: &Coverage) -> Vec<String> {
    let rank = |p: &str| SPAN_PARTS.iter().position(|x| *x == p).unwrap_or(9);
    let mut keyed: Vec<((usize, usize, usize), &String)> = cov
        .iter()
        .map(|(id, ranges)| {
            let part = ranges.iter().map(|r| rank(&r.0)).min().unwrap_or(9);
            let gs = ranges.iter().map(|r| r.1).min().unwrap_or(0);
            let ge = ranges.iter().map(|r| r.2).max().unwrap_or(0);
            ((part, gs, ge), id)
        })
        .collect();
    keyed.sort();
    keyed.into_iter().map(|(_, id)| id.clone()).collect()
}

/// Writes coverage into one part's items.
struct Cover<'a> {
    part: &'a str,
    order: &'a [String],
    cov: &'a Coverage,
    next: usize,
}

impl Cover<'_> {
    /// The IDs covering atom `k` of this part, in number order.
    fn at(&self, k: usize) -> Vec<String> {
        self.order
            .iter()
            .filter(|id| {
                self.cov.get(*id).is_some_and(|ranges| {
                    ranges
                        .iter()
                        .any(|(p, gs, ge)| p == self.part && *gs <= k && k < *ge)
                })
            })
            .cloned()
            .collect()
    }

    fn set_ann(item: &mut Map<String, Value>, ann: Vec<String>, keep_empty: bool) {
        if ann.is_empty() && !keep_empty {
            item.remove("ann");
        } else {
            item.insert("ann".to_owned(), json!(ann));
        }
    }

    fn inline(&mut self, content: &mut Vec<Value>) -> Result<(), String> {
        let mut out = Vec::new();
        for item in content.drain(..) {
            let Value::Object(mut obj) = item else {
                return Err(format!("inline item is not an object: {item}"));
            };
            if obj.contains_key("type") {
                let n = atom_item_text(&Value::Object(obj.clone()))?.len();
                let first = self.at(self.next);
                for k in 1..n {
                    if self.at(self.next + k) != first {
                        return Err("coverage splits an indivisible item".to_owned());
                    }
                }
                self.next += n;
                Self::set_ann(&mut obj, first, true);
                out.push(Value::Object(obj));
                continue;
            }
            let text = obj
                .get("text")
                .and_then(Value::as_str)
                .ok_or("text item without text")?
                .to_owned();
            let mut piece = String::new();
            let mut cover: Option<Vec<String>> = None;
            for ch in text.chars() {
                let here = self.at(self.next);
                self.next += 1;
                if cover.as_ref().is_some_and(|c| *c != here) {
                    let mut p = obj.clone();
                    p.insert("text".to_owned(), json!(std::mem::take(&mut piece)));
                    Self::set_ann(&mut p, cover.take().unwrap_or_default(), false);
                    out.push(Value::Object(p));
                }
                cover = Some(here);
                piece.push(ch);
            }
            obj.insert("text".to_owned(), json!(piece));
            Self::set_ann(&mut obj, cover.unwrap_or_default(), false);
            out.push(Value::Object(obj));
        }
        *content = out;
        Ok(())
    }

    fn list<'v>(v: &'v mut Value, key: &str) -> Result<&'v mut Vec<Value>, String> {
        v.get_mut(key)
            .and_then(Value::as_array_mut)
            .ok_or_else(|| format!("model value without a list {key:?}"))
    }

    fn blocks(&mut self, blocks: &mut [Value]) -> Result<(), String> {
        for b in blocks {
            let kind = str_of(b, "type")?.to_owned();
            match kind.as_str() {
                "paragraph" | "heading" => self.inline(Self::list(b, "content")?)?,
                "bullet_list" | "ordered_list" => {
                    for item in Self::list(b, "items")?.iter_mut() {
                        let blocks = item.as_array_mut().ok_or("bad list item")?;
                        self.blocks(blocks)?;
                    }
                }
                "blockquote" => self.blocks(Self::list(b, "content")?)?,
                "table" => {
                    for row in Self::list(b, "rows")?.iter_mut() {
                        for cell in row.as_array_mut().ok_or("bad table row")?.iter_mut() {
                            let Value::Array(content) = cell else {
                                return Err("bad table cell".to_owned());
                            };
                            self.inline(content)?;
                        }
                    }
                }
                _ => {
                    let ann = self.at(self.next);
                    self.next += 1;
                    let obj = b.as_object_mut().ok_or("block is not an object")?;
                    Self::set_ann(obj, ann, true);
                }
            }
        }
        Ok(())
    }
}

/// Writes `cov` into `model` (spec §5.4: the editor hands `serialize` each
/// ID's covered atoms) by splitting text items at atom boundaries
/// (`docs/dev/entry-model.md` atom counts) and adding the IDs to `ann`.
pub fn apply_coverage(model: &mut Value, cov: &Coverage) -> Result<(), String> {
    let order = number_order(cov);
    let known: BTreeSet<&str> = SPAN_PARTS.into_iter().collect();
    for ranges in cov.values() {
        for (part, _, _) in ranges {
            if !known.contains(part.as_str()) {
                return Err(format!("coverage names an unknown part {part:?}"));
            }
        }
    }
    for part in SPAN_PARTS {
        let mut cover = Cover {
            part,
            order: &order,
            cov,
            next: 0,
        };
        let Some(value) = model.get_mut(part) else {
            continue;
        };
        let Value::Array(list) = value else {
            continue;
        };
        if part == "body" {
            cover.blocks(list)?;
        } else {
            cover.inline(list)?;
        }
        let total = cover.next;
        for ranges in cov.values() {
            for (p, _, ge) in ranges {
                if p == part && *ge > total {
                    return Err(format!(
                        "coverage reaches atom {ge} of {part}, which has {total}"
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Puts notes into a model as one plain text item each (spec §5.4; the
/// m-cases' notes are plain text).
pub fn put_notes(model: &mut Value, notes: &[(String, String)]) -> Result<(), String> {
    let mut map = Map::new();
    for (id, text) in notes {
        if let Some(c) = text.chars().find(|c| SYNTAX_CHARS.contains(*c)) {
            return Err(format!(
                "note {id:?} holds {c:?}; the runner only writes plain-text notes"
            ));
        }
        map.insert(id.clone(), json!([{ "text": text }]));
    }
    let obj = model.as_object_mut().ok_or("the model is not an object")?;
    obj.insert("notes".to_owned(), Value::Object(map));
    Ok(())
}
