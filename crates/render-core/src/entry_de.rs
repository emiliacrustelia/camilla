//! Hand-written `Deserialize` for the model's inline items and blocks
//! (04 M9; DEC-24). The JSON shapes are those of `docs/dev/entry-model.md`,
//! unchanged.
//!
//! serde's derived forms for these shapes (`untagged`, `tag = "type"`,
//! `flatten`) first copy each object, with everything nested in it, into a
//! generic buffer, so `serialize-entry` exhausted the 256 MiB budget on the
//! models of dense 1 MiB entries. Here one visitor reads any item, inline
//! or block: each key goes straight into a typed slot, in any order, and
//! the item is built when its object ends. Inline and block `type` names
//! don't overlap, and a key that both kinds use has the same JSON type in
//! both, so an item needs no buffering. A block's `content` holds inline
//! items or blocks depending on its `type`; when `content` comes first (as
//! when the model passed through a JSON value with sorted keys), its first
//! item says which, and the `type` is checked against it at the end.
//!
//! As with the derived forms: unknown keys are ignored, a missing or
//! repeated key is an error, and an object whose `type` isn't an atom's, or
//! whose atom fields are incomplete, is a text item if it has a `text`.
//! Stricter than they were, so that key order never matters: an object
//! whose `type` names a block is an error where an inline item belongs,
//! and so is a key that the item doesn't use but whose value has the wrong
//! JSON type.

use std::fmt;

use serde::Deserialize;
use serde::de::{self, DeserializeSeed, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};

use crate::entry::{
    Atom, Block, BlockKindJson, ColumnAlign, Common, Cover, Ids, Inline, Link, Mark, Text,
};

/// Fills a slot once; a second value for the key is an error.
fn put<'de, A: MapAccess<'de>, T: Deserialize<'de>>(
    map: &mut A,
    slot: &mut Option<T>,
    name: &'static str,
) -> Result<(), A::Error> {
    if slot.is_some() {
        return Err(de::Error::duplicate_field(name));
    }
    *slot = Some(map.next_value()?);
    Ok(())
}

/// A list read from a stream keeps a capacity of at least four; a dense
/// model has hundreds of thousands of one-item lists, so each is trimmed to
/// its length, as the derived forms left them (04 M9).
fn tight<T>(mut v: Vec<T>) -> Vec<T> {
    v.shrink_to_fit();
    v
}

/// Takes a required field.
fn need<T, E: de::Error>(slot: Option<T>, name: &'static str) -> Result<T, E> {
    slot.ok_or_else(|| de::Error::missing_field(name))
}

#[derive(Deserialize)]
#[serde(field_identifier, rename_all = "snake_case")]
enum Field {
    Type,
    // Inline items.
    Text,
    Tex,
    Display,
    Src,
    Alt,
    Title,
    Key,
    Locator,
    Raw,
    Marks,
    Link,
    Ann,
    Anchors,
    // Blocks.
    AnchorBlock,
    Content,
    Level,
    Tight,
    Items,
    Checked,
    Start,
    Align,
    Rows,
    Info,
    Entry,
    AnchorRef,
    Capture,
    #[serde(other)]
    Other,
}

/// Every `type` an item may have; anything else reads as no atom.
#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(field_identifier, rename_all = "snake_case")]
enum Type {
    Math,
    Code,
    Image,
    Citation,
    HardBreak,
    Html,
    Autolink,
    Paragraph,
    Heading,
    BulletList,
    OrderedList,
    Blockquote,
    Table,
    CodeBlock,
    DisplayMath,
    Picture,
    Rule,
    HtmlBlock,
    Transclusion,
    Excerpt,
    #[serde(other)]
    Other,
}

impl Type {
    fn is_block(self) -> bool {
        !matches!(
            self,
            Type::Math
                | Type::Code
                | Type::Image
                | Type::Citation
                | Type::HardBreak
                | Type::Html
                | Type::Autolink
                | Type::Other
        )
    }
}

/// One item read without knowing yet whether its list holds inline items
/// or blocks (a block's `content` before its `type`).
enum Item {
    Inline(Inline),
    Block(Box<Block>),
}

impl<'de> Deserialize<'de> for Item {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_map(ItemVisitor)
    }
}

/// A block's `content`. An empty list read before the `type` is
/// `Inline(vec![])`, and serves as either.
enum Content {
    Inline(Vec<Inline>),
    Blocks(Vec<Block>),
}

/// Reads a block's `content` before its `type`, into the list its first
/// item calls for.
struct EarlyContent;

impl<'de> DeserializeSeed<'de> for EarlyContent {
    type Value = Content;

    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<Content, D::Error> {
        d.deserialize_seq(self)
    }
}

impl<'de> Visitor<'de> for EarlyContent {
    type Value = Content;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a list of inline items or of blocks")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Content, A::Error> {
        let mut inline = Vec::new();
        let mut blocks = Vec::new();
        while let Some(item) = seq.next_element::<Item>()? {
            match item {
                Item::Inline(x) if blocks.is_empty() => inline.push(x),
                Item::Block(b) if inline.is_empty() => blocks.push(*b),
                _ => {
                    return Err(de::Error::custom(
                        "a block's `content` mixes inline items and blocks",
                    ));
                }
            }
        }
        Ok(if blocks.is_empty() {
            Content::Inline(inline)
        } else {
            Content::Blocks(blocks)
        })
    }
}

/// An object's fields, each as its one JSON type.
#[derive(Default)]
struct Slots {
    kind: Option<Type>,
    text: Option<String>,
    tex: Option<String>,
    display: Option<bool>,
    src: Option<String>,
    alt: Option<String>,
    title: Option<String>,
    key: Option<String>,
    locator: Option<String>,
    raw: Option<String>,
    marks: Option<Vec<Mark>>,
    link: Option<Option<Box<Link>>>,
    ann: Option<Vec<String>>,
    anchors: Option<Vec<String>>,
    anchor_block: Option<Option<String>>,
    content: Option<Content>,
    level: Option<u8>,
    tight: Option<bool>,
    items: Option<Vec<Vec<Block>>>,
    checked: Option<Option<Vec<Option<bool>>>>,
    start: Option<u64>,
    align: Option<Vec<Option<ColumnAlign>>>,
    rows: Option<Vec<Vec<Vec<Inline>>>>,
    info: Option<String>,
    entry: Option<String>,
    anchor_ref: Option<String>,
    capture: Option<String>,
}

impl Slots {
    fn read<'de, A: MapAccess<'de>>(map: &mut A) -> Result<Slots, A::Error> {
        let mut s = Slots::default();
        while let Some(key) = map.next_key::<Field>()? {
            match key {
                Field::Type => put(map, &mut s.kind, "type")?,
                Field::Text => put(map, &mut s.text, "text")?,
                Field::Tex => put(map, &mut s.tex, "tex")?,
                Field::Display => put(map, &mut s.display, "display")?,
                Field::Src => put(map, &mut s.src, "src")?,
                Field::Alt => put(map, &mut s.alt, "alt")?,
                Field::Title => put(map, &mut s.title, "title")?,
                Field::Key => put(map, &mut s.key, "key")?,
                Field::Locator => put(map, &mut s.locator, "locator")?,
                Field::Raw => put(map, &mut s.raw, "raw")?,
                Field::Marks => put(map, &mut s.marks, "marks")?,
                Field::Link => put(map, &mut s.link, "link")?,
                Field::Ann => put(map, &mut s.ann, "ann")?,
                Field::Anchors => put(map, &mut s.anchors, "anchors")?,
                Field::AnchorBlock => put(map, &mut s.anchor_block, "anchor_block")?,
                Field::Content => {
                    if s.content.is_some() {
                        return Err(de::Error::duplicate_field("content"));
                    }
                    s.content = Some(match s.kind {
                        Some(Type::Blockquote) => Content::Blocks(map.next_value()?),
                        Some(_) => Content::Inline(map.next_value()?),
                        None => map.next_value_seed(EarlyContent)?,
                    });
                }
                Field::Level => put(map, &mut s.level, "level")?,
                Field::Tight => put(map, &mut s.tight, "tight")?,
                Field::Items => put(map, &mut s.items, "items")?,
                Field::Checked => put(map, &mut s.checked, "checked")?,
                Field::Start => put(map, &mut s.start, "start")?,
                Field::Align => put(map, &mut s.align, "align")?,
                Field::Rows => put(map, &mut s.rows, "rows")?,
                Field::Info => put(map, &mut s.info, "info")?,
                Field::Entry => put(map, &mut s.entry, "entry")?,
                Field::AnchorRef => put(map, &mut s.anchor_ref, "anchor_ref")?,
                Field::Capture => put(map, &mut s.capture, "capture")?,
                Field::Other => {
                    map.next_value::<IgnoredAny>()?;
                }
            }
        }
        Ok(s)
    }

    fn common(&mut self) -> Common {
        Common {
            marks: tight(self.marks.take().unwrap_or_default()),
            link: self.link.take().flatten(),
            ann: Ids::from(self.ann.take().unwrap_or_default()),
            anchors: Ids::from(self.anchors.take().unwrap_or_default()),
        }
    }

    fn cover(&mut self) -> Cover {
        Cover {
            ann: Ids::from(self.ann.take().unwrap_or_default()),
            anchors: Ids::from(self.anchors.take().unwrap_or_default()),
        }
    }

    /// The atom, when `type` names one and its fields are all there.
    fn atom(&mut self) -> Option<Atom> {
        let kind = self.kind?;
        let ready = match kind {
            Type::Math => self.tex.is_some(),
            Type::Code => self.text.is_some(),
            Type::Image => self.src.is_some() && self.alt.is_some(),
            Type::Citation => self.key.is_some() && self.locator.is_some(),
            Type::HardBreak => true,
            Type::Html | Type::Autolink => self.raw.is_some(),
            _ => false,
        };
        if !ready {
            return None;
        }
        let common = self.common();
        let take = |s: &mut Option<String>| s.take().unwrap_or_default();
        Some(match kind {
            Type::Math => Atom::Math {
                tex: take(&mut self.tex),
                display: self.display.unwrap_or(false),
                common,
            },
            Type::Code => Atom::Code {
                text: take(&mut self.text),
                common,
            },
            Type::Image => Atom::Image {
                src: take(&mut self.src),
                alt: take(&mut self.alt),
                title: take(&mut self.title),
                common,
            },
            Type::Citation => Atom::Citation {
                key: take(&mut self.key),
                locator: take(&mut self.locator),
                common,
            },
            Type::Html => Atom::Html {
                raw: take(&mut self.raw),
                common,
            },
            Type::Autolink => Atom::Autolink {
                raw: take(&mut self.raw),
                common,
            },
            _ => Atom::HardBreak { common },
        })
    }

    /// The inline item: an atom, or else text.
    fn inline<E: de::Error>(mut self) -> Result<Inline, E> {
        if self.kind.is_some_and(Type::is_block) {
            return Err(E::custom("a block where an inline item belongs"));
        }
        if let Some(atom) = self.atom() {
            return Ok(Inline::Atom(Box::new(atom)));
        }
        let Some(text) = self.text.take() else {
            return Err(E::custom(
                "an inline item needs a `text`, or a `type` naming an atom with its fields",
            ));
        };
        Ok(Inline::Text(Text {
            text,
            common: self.common(),
        }))
    }

    fn inline_content<E: de::Error>(&mut self) -> Result<Vec<Inline>, E> {
        match need(self.content.take(), "content")? {
            Content::Inline(v) => Ok(tight(v)),
            Content::Blocks(_) => Err(E::custom("a paragraph or heading holds inline items")),
        }
    }

    fn block_content<E: de::Error>(&mut self) -> Result<Vec<Block>, E> {
        match need(self.content.take(), "content")? {
            Content::Blocks(v) => Ok(tight(v)),
            Content::Inline(v) if v.is_empty() => Ok(Vec::new()),
            Content::Inline(_) => Err(E::custom("a block quote holds blocks")),
        }
    }

    /// The block; `type` must name one.
    fn block<E: de::Error>(mut self) -> Result<Block, E> {
        let kind = match need(self.kind, "type")? {
            Type::Paragraph => BlockKindJson::Paragraph {
                content: self.inline_content()?,
            },
            Type::Heading => BlockKindJson::Heading {
                level: need(self.level, "level")?,
                content: self.inline_content()?,
            },
            Type::BulletList => BlockKindJson::BulletList {
                tight: need(self.tight, "tight")?,
                items: need(self.items.take(), "items")?
                    .into_iter()
                    .map(tight)
                    .collect(),
                checked: self.checked.take().flatten(),
            },
            Type::OrderedList => BlockKindJson::OrderedList {
                start: need(self.start, "start")?,
                tight: need(self.tight, "tight")?,
                items: need(self.items.take(), "items")?
                    .into_iter()
                    .map(tight)
                    .collect(),
                checked: self.checked.take().flatten(),
            },
            Type::Blockquote => BlockKindJson::Blockquote {
                content: self.block_content()?,
            },
            Type::Table => BlockKindJson::Table {
                align: need(self.align.take(), "align")?,
                rows: need(self.rows.take(), "rows")?
                    .into_iter()
                    .map(|row| row.into_iter().map(tight).collect())
                    .collect(),
            },
            Type::CodeBlock => BlockKindJson::CodeBlock {
                info: need(self.info.take(), "info")?,
                text: need(self.text.take(), "text")?,
                cover: self.cover(),
            },
            Type::DisplayMath => BlockKindJson::DisplayMath {
                tex: need(self.tex.take(), "tex")?,
                cover: self.cover(),
            },
            Type::Picture => BlockKindJson::Picture {
                src: need(self.src.take(), "src")?,
                alt: need(self.alt.take(), "alt")?,
                title: self.title.take().unwrap_or_default(),
                cover: self.cover(),
            },
            Type::Rule => BlockKindJson::Rule {
                cover: self.cover(),
            },
            Type::HtmlBlock => BlockKindJson::HtmlBlock {
                raw: need(self.raw.take(), "raw")?,
                cover: self.cover(),
            },
            Type::Transclusion => BlockKindJson::Transclusion {
                entry: need(self.entry.take(), "entry")?,
                anchor_ref: need(self.anchor_ref.take(), "anchor_ref")?,
                cover: self.cover(),
            },
            Type::Excerpt => BlockKindJson::Excerpt {
                capture: need(self.capture.take(), "capture")?,
                cover: self.cover(),
            },
            _ => return Err(E::custom("a block's `type` must name a kind of block")),
        };
        Ok(Block {
            kind,
            anchor_block: self.anchor_block.flatten(),
        })
    }
}

struct ItemVisitor;

impl<'de> Visitor<'de> for ItemVisitor {
    type Value = Item;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("an inline item or a block")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Item, A::Error> {
        let s = Slots::read(&mut map)?;
        if s.kind.is_some_and(Type::is_block) {
            Ok(Item::Block(Box::new(s.block()?)))
        } else {
            Ok(Item::Inline(s.inline()?))
        }
    }
}

struct InlineVisitor;

impl<'de> Visitor<'de> for InlineVisitor {
    type Value = Inline;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("an inline item: a text item or an inline atom")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Inline, A::Error> {
        Slots::read(&mut map)?.inline()
    }
}

impl<'de> Deserialize<'de> for Inline {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_map(InlineVisitor)
    }
}

struct BlockVisitor;

impl<'de> Visitor<'de> for BlockVisitor {
    type Value = Block;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a block")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Block, A::Error> {
        Slots::read(&mut map)?.block()
    }
}

impl<'de> Deserialize<'de> for Block {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_map(BlockVisitor)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use crate::entry::{Atom, Block, BlockKindJson, Inline, Model};

    /// Every inline item and block, as `serialize-entry` receives them.
    fn every_shape() -> Value {
        json!({
            "front_matter": null,
            "title": [{"text": "T"}],
            "subtitle": [],
            "body": [
                {"type": "paragraph", "content": [
                    {"text": "a", "marks": ["bold"], "ann": ["n1"]},
                    {"type": "math", "tex": "x", "display": true, "ann": ["n1"]},
                    {"type": "code", "text": "c"},
                    {"type": "image", "src": "i.png", "alt": "A", "title": "t"},
                    {"type": "citation", "key": "k", "locator": "p. 1"},
                    {"type": "hard_break"},
                    {"type": "html", "raw": "<b>"},
                    {"type": "autolink", "raw": "https://example.org", "marks": ["link"],
                     "link": {"href": "https://example.org", "title": "e"}, "anchors": ["r1"]}
                ], "anchor_block": "b1"},
                {"type": "heading", "level": 2, "content": [{"text": "h"}]},
                {"type": "bullet_list", "tight": true, "checked": [true],
                 "items": [[{"type": "paragraph", "content": [{"text": "i"}]}]]},
                {"type": "ordered_list", "start": 3, "tight": false,
                 "items": [[{"type": "paragraph", "content": [{"text": "o"}]}], []]},
                {"type": "blockquote", "content": [
                    {"type": "paragraph", "content": [{"text": "q"}]}]},
                {"type": "blockquote", "content": []},
                {"type": "table", "align": [null, "left"],
                 "rows": [[[{"text": "a"}], []]]},
                {"type": "code_block", "info": "rust", "text": "x\n", "ann": []},
                {"type": "display_math", "tex": "y", "ann": ["n1"]},
                {"type": "picture", "src": "p.png", "alt": "P", "ann": [], "anchors": ["r1"]},
                {"type": "rule", "ann": []},
                {"type": "html_block", "raw": "<div></div>\n", "ann": []},
                {"type": "transclusion", "entry": "e1", "anchor_ref": "a1", "ann": []},
                {"type": "excerpt", "capture": "c1", "ann": []}
            ],
            "notes": {"n1": [{"text": "note"}]},
            "numbers": {"n1": 1},
            "anchors": {"b1": {"kind": "block"}, "r1": {"kind": "range"}},
            "references": null,
            "excerpts": null
        })
    }

    fn inline(s: &str) -> Result<Inline, serde_json::Error> {
        serde_json::from_str(s)
    }

    fn block(s: &str) -> Result<Block, serde_json::Error> {
        serde_json::from_str(s)
    }

    /// The format is unchanged: every shape reads back to the JSON it came
    /// from, whatever the key order (04 M9, DEC-24).
    #[test]
    fn m9_every_shape_reads_in_any_key_order() {
        let value = every_shape();
        // As written: `type` first in every object.
        let written: Model = serde_json::from_str(&value.to_string()).unwrap();
        // Through a JSON value: keys sorted, so `content` comes before `type`.
        let sorted: Model = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(written, sorted);
        assert_eq!(serde_json::to_value(&written).unwrap(), value);
        assert_eq!(written.body.len(), 14);
        let BlockKindJson::Paragraph { content } = &written.body[0].kind else {
            panic!("a paragraph first");
        };
        assert!(matches!(content[0], Inline::Text(_)));
        assert!(content[1..].iter().all(|i| matches!(i, Inline::Atom(_))));
    }

    #[test]
    fn m9_unknown_keys_are_ignored() {
        assert!(matches!(
            inline(r#"{"text":"a","x":[1,{"y":2}]}"#),
            Ok(Inline::Text(_))
        ));
        assert!(block(r#"{"type":"rule","ann":[],"x":null}"#).is_ok());
    }

    /// As with serde's untagged form: an object that isn't a whole atom is
    /// text, when it has a `text`.
    #[test]
    fn m9_an_incomplete_atom_with_text_is_text() {
        for s in [
            r#"{"type":"zzz","text":"a"}"#,
            r#"{"type":"math","text":"a"}"#,
            r#"{"type":"image","src":"i","text":"a"}"#,
        ] {
            assert!(
                matches!(inline(s), Ok(Inline::Text(t)) if t.text == "a"),
                "{s}"
            );
        }
        let Ok(Inline::Atom(atom)) = inline(r#"{"type":"code","text":"a"}"#) else {
            panic!("a code span");
        };
        assert!(matches!(*atom, Atom::Code { .. }));
    }

    #[test]
    fn m9_malformed_items_are_errors() {
        for s in [
            r#"{"text":"a","text":"b"}"#,
            r#"{"marks":[]}"#,
            r#"{"type":"paragraph","content":[],"text":"a"}"#,
            r#"{"text":"a","level":"one"}"#,
            r#"{"text":"a","marks":["underline"]}"#,
            r#"[]"#,
        ] {
            assert!(inline(s).is_err(), "{s}");
        }
        for s in [
            r#"{"content":[]}"#,
            r#"{"type":"math","tex":"x"}"#,
            r#"{"type":"heading","content":[]}"#,
            r#"{"type":"paragraph"}"#,
            r#"{"type":"paragraph","content":[],"content":[]}"#,
            r#"{"type":"paragraph","content":[{"type":"rule","ann":[]}]}"#,
            r#"{"content":[{"type":"rule","ann":[]}],"type":"paragraph"}"#,
            r#"{"type":"blockquote","content":[{"text":"a"}]}"#,
            r#"{"content":[{"text":"a"}],"type":"blockquote"}"#,
            r#"{"content":[{"text":"a"},{"type":"rule","ann":[]}],"type":"blockquote"}"#,
        ] {
            assert!(block(s).is_err(), "{s}");
        }
    }

    /// Lists read from a stream are trimmed to their length, as the derived
    /// forms left them, in either key order (04 M9).
    #[test]
    fn m9_lists_are_trimmed() {
        for s in [
            r#"{"type":"paragraph","content":[{"text":"a"}]}"#,
            r#"{"content":[{"text":"a"}],"type":"paragraph"}"#,
        ] {
            let Ok(Block {
                kind: BlockKindJson::Paragraph { content },
                ..
            }) = block(s)
            else {
                panic!("a paragraph");
            };
            assert_eq!(content.capacity(), 1, "{s}");
        }
        let quote = block(r#"{"content":[{"type":"rule","ann":[]}],"type":"blockquote"}"#);
        let Ok(Block {
            kind: BlockKindJson::Blockquote { content },
            ..
        }) = quote
        else {
            panic!("a block quote");
        };
        assert_eq!(content.capacity(), 1);
        // And an item's own lists (security review of DEC-24, second pass).
        // `ann` and `anchors` are `Ids`, slices that hold exactly their IDs
        // (no spare room to trim): their lengths are checked instead.
        let item = inline(r#"{"text":"a","marks":["bold"],"ann":["n1"],"anchors":["r1"]}"#);
        let Ok(Inline::Text(t)) = item else {
            panic!("a text item");
        };
        let c = &t.common;
        let caps = (c.marks.capacity(), c.ann.len(), c.anchors.len());
        assert_eq!(caps, (1, 1, 1));
        let Ok(Block {
            kind: BlockKindJson::Rule { cover },
            ..
        }) = block(r#"{"type":"rule","ann":["n1"]}"#)
        else {
            panic!("a rule");
        };
        assert_eq!(cover.ann.len(), 1);
    }
}
