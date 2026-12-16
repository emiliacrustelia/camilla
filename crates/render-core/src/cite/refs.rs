//! The `references` part (spec §7.4; B1, B4) and the `refs` parameter of
//! the `content` host functions (01 §4.1; phase 10 plan D1): CSL-JSON items,
//! checked before Hayagriva sees them.
//!
//! - The part is TOML: each top-level table is one item, and its key is the
//!   item's CSL `id`. A `refs` value is a JSON array of CSL-JSON items, each
//!   with an `id`. Both map one for one to `citationberg::json::Item`
//!   (spike S14).
//! - E-REF-SYNTAX: TOML that doesn't parse; a key that isn't a `RefKey`; a
//!   value that isn't a table; a missing `type`, or one that isn't a CSL
//!   type; an `id` field that isn't the key; a field Hayagriva can't read.
//!   Dates are checked first, because Hayagriva and citationberg panic on
//!   some of them (DEC-16, plan D4): more than one `date-parts` entry (a
//!   range), a date with no part or more than three, a month outside 1–12
//!   or a day outside 1–31, and a `raw` date with a `/` (a range).
//! - E-REF-MISSING: a citation, or a capture's `ref` (spec §7.5), names a
//!   key that isn't defined. A key whose item is invalid
//!   counts as defined, so it isn't reported twice (the reference checker's
//!   `invalid` set).
//! - W-REF-UNUSED: a valid item that no citation and no capture uses.
//!
//! How a caller checks an entry's sources ([`crate::annotate`] does this):
//!
//! ```text
//! let (refs, mut diags) = References::from_toml(text);
//! let mut uses = Uses::default();
//! // each citation:  uses.add(key); refs.missing(key, …) → E-REF-MISSING
//! // each capture:   uses.add(ref); refs.missing(ref, …) → E-REF-MISSING
//! diags.extend(refs.unused(&uses));   // W-REF-UNUSED, last
//! ```

use std::collections::{BTreeMap, BTreeSet};
use std::str::FromStr;

use hayagriva::citationberg::json::Item;
use hayagriva::citationberg::taxonomy::Kind;
use model::{Diagnostic, Origin};
use serde_json::{Map, Value};

use crate::annotate::{E_BUDGET, MAX_SOURCE_BYTES};
use crate::diag::rc_error;

/// The `references` part or a `refs` value is invalid (spec §2).
pub const E_REF_SYNTAX: &str = "E-REF-SYNTAX";
/// A cited key, or an excerpt's `ref`, is not defined (spec §2).
pub const E_REF_MISSING: &str = "E-REF-MISSING";
/// An item is neither cited nor an excerpt's source (spec §2).
pub const W_REF_UNUSED: &str = "W-REF-UNUSED";

/// The part name diagnostics about the data carry.
const PART: &str = "references";

/// The most references one entry, `refs` value or bibliography may hold
/// (04 M9; phase 10 decision, the user, 2026-12-15). Hayagriva takes about
/// 3 ms a reference in render-core.wasm, so 250 take about 0.9 s on an
/// Apple M2 Max, which fits the 2 s default deadline on a machine twice as
/// slow (`crates/module-host/tests/cite_budget_wasm.rs`).
pub const MAX_REFERENCES: usize = 250;

/// At most this many bytes of a key or message detail in a diagnostic.
const SHOWN: usize = 64;

/// The CSL date variables (CSL 1.0.2 appendix IV). Every object-valued
/// field is checked as a date anyway; these name the ones a reader expects.
const DATE_VARIABLES: [&str; 6] = [
    "accessed",
    "available-date",
    "event-date",
    "issued",
    "original-date",
    "submitted",
];

/// An entry's references: the valid items by key, and the keys whose item
/// was refused (B1, B4).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct References {
    /// Valid items, by key (byte order).
    items: BTreeMap<String, Item>,
    /// Keys defined but refused with E-REF-SYNTAX.
    invalid: BTreeSet<String>,
}

/// The keys an entry uses: its citations' keys and its captures' `ref`s
/// (W-REF-UNUSED).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Uses(BTreeSet<String>);

impl Uses {
    /// Records that `key` is used.
    pub fn add(&mut self, key: &str) {
        if !self.0.contains(key) {
            self.0.insert(key.to_owned());
        }
    }

    /// Whether `key` is used.
    pub fn contains(&self, key: &str) -> bool {
        self.0.contains(key)
    }
}

/// Whether `s` is a `RefKey` (spec §1.10): `[A-Za-z0-9][A-Za-z0-9_-]*`, at
/// most 64 bytes.
pub fn is_ref_key(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty()
        && b.len() <= 64
        && b.first().is_some_and(u8::is_ascii_alphanumeric)
        && b.iter()
            .all(|c| c.is_ascii_alphanumeric() || *c == b'_' || *c == b'-')
}

/// At most [`SHOWN`] bytes of `s`, on a character boundary.
fn shown(s: &str) -> &str {
    let mut end = s.len().min(SHOWN);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s.get(..end).unwrap_or_default()
}

fn syntax(message: String) -> Diagnostic {
    rc_error(E_REF_SYNTAX, message).with_part(PART)
}

/// E-BUDGET for `n` references, over [`MAX_REFERENCES`] (04 M9).
fn too_many(n: usize) -> Diagnostic {
    rc_error(
        E_BUDGET,
        format!("there are {n} references; an entry may have at most {MAX_REFERENCES}"),
    )
}

impl References {
    /// Reads the `references` part (spec §7.4). An absent or blank part has
    /// no items. Returns the items and every E-REF-SYNTAX found.
    pub fn from_toml(text: &str) -> (Self, Vec<Diagnostic>) {
        let mut refs = Self::default();
        let mut diags = Vec::new();
        if text.trim().is_empty() {
            return (refs, diags);
        }
        let table: toml::Table = match toml::from_str(text) {
            Ok(t) => t,
            Err(e) => {
                diags.push(syntax(format!(
                    "the references part is not valid TOML: {}",
                    e.message()
                )));
                return (refs, diags);
            }
        };
        // Counted before any item is checked (04 M9).
        if table.len() > MAX_REFERENCES {
            diags.push(too_many(table.len()).with_part(PART));
            return (refs, diags);
        }
        for (key, value) in table {
            let item = match value {
                toml::Value::Table(t) => serde_json::to_value(t)
                    .map_err(|e| format!("its fields can't be read: {e}"))
                    .and_then(|v| match v {
                        Value::Object(m) => Ok(m),
                        _ => Err("it is not a table".to_owned()),
                    }),
                _ => Err("it is not a table".to_owned()),
            }
            .and_then(|m| check_item(&key, m, false));
            refs.add(key, item, &mut diags);
        }
        (refs, diags)
    }

    /// Reads a `refs` value (01 §4.1; plan D1): a JSON array of CSL-JSON
    /// items, each with a `RefKey` `id`, checked as [`Self::from_toml`]
    /// checks the part. A key given twice is E-REF-SYNTAX.
    /// The diagnostics name no part: `refs` comes from the caller.
    pub fn from_json(json: &str) -> (Self, Vec<Diagnostic>) {
        let (refs, mut diags) = Self::read_json(json);
        for d in &mut diags {
            d.part = None;
        }
        (refs, diags)
    }

    fn read_json(json: &str) -> (Self, Vec<Diagnostic>) {
        let mut refs = Self::default();
        let mut diags = Vec::new();
        // A module's `refs` gets the entry source's cap, and its items are
        // counted before any is checked (04 M9).
        if json.len() > MAX_SOURCE_BYTES {
            diags.push(rc_error(
                E_BUDGET,
                format!(
                    "refs is {} bytes; it may be at most {MAX_SOURCE_BYTES}",
                    json.len()
                ),
            ));
            return (refs, diags);
        }
        let items = match serde_json::from_str::<Value>(json) {
            Ok(Value::Array(items)) => items,
            Ok(_) => {
                diags.push(syntax(
                    "refs must be a JSON array of CSL-JSON items".to_owned(),
                ));
                return (refs, diags);
            }
            Err(e) => {
                diags.push(syntax(format!("refs is not valid JSON: {e}")));
                return (refs, diags);
            }
        };
        if items.len() > MAX_REFERENCES {
            diags.push(too_many(items.len()));
            return (refs, diags);
        }
        for (n, value) in items.into_iter().enumerate() {
            let Value::Object(m) = value else {
                diags.push(syntax(format!("refs item {n} is not an object")));
                continue;
            };
            let Some(key) = m.get("id").and_then(Value::as_str).map(str::to_owned) else {
                diags.push(syntax(format!("refs item {n} has no string `id`")));
                continue;
            };
            if refs.defines(&key) {
                diags.push(syntax(format!(
                    "reference '{}' is given twice",
                    shown(&key)
                )));
                continue;
            }
            let item = check_item(&key, m, true);
            refs.add(key, item, &mut diags);
        }
        (refs, diags)
    }

    /// Records one checked item.
    fn add(&mut self, key: String, item: Result<Item, String>, diags: &mut Vec<Diagnostic>) {
        match item {
            Ok(item) => {
                self.items.insert(key, item);
            }
            Err(why) => {
                diags.push(syntax(format!("reference '{}': {why}", shown(&key))));
                self.invalid.insert(key);
            }
        }
    }

    /// Adds `other`'s items (`content.annotated`'s `refs` joining the
    /// entry's part; plan D1). A key defined in both is E-REF-SYNTAX, and
    /// the part's item is kept.
    pub fn merge(&mut self, other: References) -> Vec<Diagnostic> {
        let mut diags = Vec::new();
        for (key, item) in other.items {
            if self.defines(&key) {
                diags.push(syntax(format!(
                    "reference '{}' is in both the references part and refs",
                    shown(&key)
                )));
                continue;
            }
            self.items.insert(key, item);
        }
        for key in other.invalid {
            if self.defines(&key) {
                diags.push(syntax(format!(
                    "reference '{}' is in both the references part and refs",
                    shown(&key)
                )));
                continue;
            }
            self.invalid.insert(key);
        }
        diags
    }

    /// Whether `key` is defined, validly or not (E-REF-MISSING doesn't
    /// apply to it).
    pub fn defines(&self, key: &str) -> bool {
        self.items.contains_key(key) || self.invalid.contains(key)
    }

    /// The valid item with this key.
    pub fn get(&self, key: &str) -> Option<&Item> {
        self.items.get(key)
    }

    /// The valid items, by key.
    pub fn items(&self) -> impl Iterator<Item = (&str, &Item)> {
        self.items.iter().map(|(k, v)| (k.as_str(), v))
    }

    /// E-BUDGET when more than [`MAX_REFERENCES`] references are defined,
    /// valid or not (04 M9). Check it before formatting: past the cap, the
    /// CSL engine must not run.
    pub fn over_budget(&self) -> Option<Diagnostic> {
        let n = self.items.len() + self.invalid.len();
        (n > MAX_REFERENCES).then(|| too_many(n))
    }

    /// The number of valid items.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Whether there is no valid item.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// E-REF-MISSING if `key` isn't defined; `what` names the user, as
    /// "citation of 'x'" or "excerpt 'q1'".
    pub fn missing(&self, key: &str, what: &str) -> Option<Diagnostic> {
        (!self.defines(key)).then(|| {
            rc_error(
                E_REF_MISSING,
                format!(
                    "{what} names reference '{}', which isn't in the references part",
                    shown(key)
                ),
            )
        })
    }

    /// W-REF-UNUSED for each valid item that `uses` doesn't hold, by key.
    /// Run it after every use is recorded.
    pub fn unused(&self, uses: &Uses) -> Vec<Diagnostic> {
        self.items
            .keys()
            .filter(|k| !uses.contains(k))
            .map(|k| {
                Diagnostic::warning(
                    W_REF_UNUSED,
                    format!("reference '{k}' is neither cited nor an excerpt's source"),
                )
                .with_origin(Origin::RenderCore)
                .with_part(PART)
            })
            .collect()
    }
}

/// Checks one item's fields and maps them to a CSL-JSON item. `json`: the
/// item came from `refs`, where `id` is the key's source.
fn check_item(key: &str, mut m: Map<String, Value>, json: bool) -> Result<Item, String> {
    if !is_ref_key(key) {
        return Err(
            "needs a key like 'smith2020': letters, digits, '-' and '_', at most 64 \
                    bytes, starting with a letter or digit"
                .to_owned(),
        );
    }
    match m.get("type") {
        None => return Err("needs a CSL 'type'".to_owned()),
        Some(Value::String(t)) if Kind::from_str(t).is_ok() => {}
        Some(Value::String(t)) => {
            return Err(format!("'{}' is not a CSL type", shown(t)));
        }
        Some(_) => return Err("its 'type' must be a string".to_owned()),
    }
    if !json {
        match m.get("id") {
            None => {}
            Some(Value::String(id)) if id == key => {}
            Some(_) => return Err("its 'id' field differs from its key".to_owned()),
        }
    }
    for (field, value) in &m {
        if let Value::Object(date) = value {
            check_date(date).map_err(|why| format!("'{}': {why}", shown(field)))?;
        }
    }
    m.insert("id".to_owned(), Value::String(key.to_owned()));
    serde_json::from_value::<Item>(Value::Object(m)).map_err(|e| {
        let detail = e.to_string();
        format!("a field can't be read as CSL-JSON: {}", shown(&detail))
    })
}

/// A date's checks (DEC-16, plan D4): one date, one to three parts, a
/// month in 1–12 and a day in 1–31, and no range in `raw`. Hayagriva
/// panics on a range, citationberg on a date without parts and (in debug
/// builds) on a zero month or day in `raw`.
fn check_date(date: &Map<String, Value>) -> Result<(), String> {
    if let Some(parts) = date.get("date-parts") {
        let Value::Array(dates) = parts else {
            return Err("'date-parts' must be a list of dates".to_owned());
        };
        match dates.len() {
            0 => return Err("'date-parts' holds no date".to_owned()),
            1 => {}
            _ => {
                return Err(
                    "date ranges (more than one 'date-parts' entry) aren't supported \
                            (DEC-16)"
                        .to_owned(),
                );
            }
        }
        let Some(Value::Array(date)) = dates.first() else {
            return Err("a date in 'date-parts' must be a list of numbers".to_owned());
        };
        let mut nums = Vec::new();
        for p in date {
            let n = match p {
                Value::Number(n) => n.as_i64(),
                Value::String(s) if s.is_empty() => continue,
                Value::String(s) => s.parse::<i64>().ok(),
                _ => None,
            };
            nums.push(n.ok_or("a date part must be a whole number")?);
        }
        check_ymd(&nums)?;
    }
    if let Some(raw) = date.get("raw") {
        let Value::String(raw) = raw else {
            return Err("'raw' must be a string".to_owned());
        };
        if raw.contains('/') {
            return Err("date ranges in 'raw' aren't supported (DEC-16)".to_owned());
        }
        let head: &str = raw
            .split(|c: char| !(c.is_ascii_digit() || c == '-'))
            .next()
            .unwrap_or_default();
        let mut nums = Vec::new();
        for p in head.split('-') {
            nums.push(
                p.parse::<i64>()
                    .map_err(|_| format!("'raw' date '{}' isn't YYYY-MM-DD", shown(raw)))?,
            );
        }
        check_ymd(&nums)?;
    }
    Ok(())
}

/// Year, month and day: one to three parts, the year in `i16`, the month
/// 1–12, the day 1–31.
fn check_ymd(nums: &[i64]) -> Result<(), String> {
    match nums {
        [] => Err("a date needs at least a year".to_owned()),
        [y, rest @ ..] if rest.len() <= 2 => {
            if i16::try_from(*y).is_err() {
                return Err(format!("the year {y} is out of range"));
            }
            if let Some(m) = rest.first()
                && !(1..=12).contains(m)
            {
                return Err(format!("the month {m} isn't 1 to 12"));
            }
            if let Some(d) = rest.get(1)
                && !(1..=31).contains(d)
            {
                return Err(format!("the day {d} isn't 1 to 31"));
            }
            Ok(())
        }
        _ => Err("a date has at most a year, a month and a day".to_owned()),
    }
}

/// The date variables, for docs and tests.
pub fn date_variables() -> &'static [&'static str] {
    &DATE_VARIABLES
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codes(ds: &[Diagnostic]) -> Vec<&str> {
        ds.iter().map(|d| d.code.as_str()).collect()
    }

    /// 04 M9 (phase 10 decision): more than [`MAX_REFERENCES`] references,
    /// valid or not, are E-BUDGET; exactly that many are not.
    #[test]
    fn m9_more_than_max_references_is_e_budget() {
        let part = |n: usize| {
            (0..n)
                .map(|i| format!("[k{i}]\ntype = \"book\"\ntitle = \"T\"\n"))
                .collect::<String>()
        };
        let (at, ds) = References::from_toml(&part(MAX_REFERENCES));
        assert!(ds.is_empty(), "{ds:?}");
        assert!(at.over_budget().is_none());
        // Over the cap, nothing is checked: one E-BUDGET, no items
        // (phase 10 security review).
        let (over, ds) = References::from_toml(&part(MAX_REFERENCES + 1));
        assert_eq!(codes(&ds), [E_BUDGET], "{ds:?}");
        assert!(over.is_empty());
        // Invalid items count too.
        let mut bad = part(MAX_REFERENCES);
        bad.push_str("[no_type]\ntitle = \"T\"\n");
        let (_, ds) = References::from_toml(&bad);
        assert_eq!(codes(&ds), [E_BUDGET]);
        // So do a `refs` value's items, junk included, and its bytes.
        let junk = format!("[{}1]", "1,".repeat(MAX_REFERENCES));
        let (_, ds) = References::from_json(&junk);
        assert_eq!(codes(&ds), [E_BUDGET]);
        let big = format!("[\"{}\"]", "x".repeat(MAX_SOURCE_BYTES));
        let (_, ds) = References::from_json(&big);
        assert_eq!(codes(&ds), [E_BUDGET]);
        // The part and `refs` together are checked after the merge.
        let (mut both, _) = References::from_toml(&part(MAX_REFERENCES));
        let json = r#"[{"id": "extra", "type": "book", "title": "T"}]"#;
        let (given, ds) = References::from_json(json);
        assert!(ds.is_empty(), "{ds:?}");
        assert!(both.merge(given).is_empty());
        assert!(both.over_budget().is_some());
    }

    const SMITH: &str = "[smith2020]\ntype = \"book\"\ntitle = \"Margins and Meaning\"\n\
                         author = [{family = \"Smith\", given = \"Jane\"}]\n\
                         issued = {date-parts = [[2020]]}\n";

    /// Spec §7.4, S14: the TOML maps one for one, with `id` = the key.
    #[test]
    fn b1_toml_maps_to_csl_json() {
        let (refs, ds) = References::from_toml(SMITH);
        assert!(ds.is_empty(), "{ds:?}");
        let item = refs.get("smith2020").unwrap();
        assert_eq!(item.id().as_deref(), Some("smith2020"));
        assert_eq!(item.type_().as_deref(), Some("book"));
        assert!(refs.defines("smith2020") && !refs.defines("doe2021"));
    }

    /// E-REF-SYNTAX: invalid TOML, a bad key, a non-table, no type, an
    /// unknown type (e39 and spec §2).
    #[test]
    fn e_ref_syntax_cases() {
        for (src, bad) in [
            ("[smith2020\n", None),
            ("[\"Smith!\"]\ntype = \"book\"\n", Some("Smith!")),
            ("x = 1\n", Some("x")),
            ("[smith2020]\ntitle = \"No type\"\n", Some("smith2020")),
            ("[smith2020]\ntype = \"novel\"\n", Some("smith2020")),
            ("[smith2020]\ntype = 3\n", Some("smith2020")),
            (
                "[smith2020]\ntype = \"book\"\nid = \"other\"\n",
                Some("smith2020"),
            ),
            (
                "[smith2020]\ntype = \"book\"\nissued = 2.5\n",
                Some("smith2020"),
            ),
        ] {
            let (refs, ds) = References::from_toml(src);
            assert_eq!(codes(&ds), [E_REF_SYNTAX], "{src:?}: {ds:?}");
            assert!(refs.is_empty(), "{src:?}");
            if let Some(k) = bad {
                assert!(
                    refs.defines(k),
                    "{src:?}: an invalid item still counts as defined"
                );
            }
        }
    }

    /// DEC-16, plan D4: date ranges and other dates Hayagriva or
    /// citationberg panic on are E-REF-SYNTAX before Hayagriva sees them.
    #[test]
    fn e_ref_syntax_date_range() {
        for issued in [
            "{date-parts = [[2020], [2021]]}",
            "{date-parts = [[2020, 5, 1], [2021]]}",
            "{date-parts = []}",
            "{date-parts = [[]]}",
            "{date-parts = [[\"\"]]}",
            "{date-parts = [[2020, 0]]}",
            "{date-parts = [[2020, 13]]}",
            "{date-parts = [[2020, 5, 0]]}",
            "{date-parts = [[2020, 5, 32]]}",
            "{date-parts = [[2020, 5, 1, 1]]}",
            "{date-parts = [[40000]]}",
            "{date-parts = [[2020.5]]}",
            "{date-parts = 2020}",
            "{raw = \"2020/2021\"}",
            "{raw = \"2020-00\"}",
            "{raw = \"2020-05-00\"}",
            "{raw = 2020}",
            "{literal = \"circa 2000\"}",
        ] {
            for var in date_variables() {
                let src = format!("[k]\ntype = \"book\"\n{var} = {issued}\n");
                let (refs, ds) = References::from_toml(&src);
                assert_eq!(codes(&ds), [E_REF_SYNTAX], "{src:?}: {ds:?}");
                assert!(refs.is_empty());
            }
        }
        for ok in [
            "{date-parts = [[2020]]}",
            "{date-parts = [[2020, 5]]}",
            "{date-parts = [[\"2020\", \"5\", \"1\"]]}",
            "{date-parts = [[2020, 12, 31]], circa = true}",
            "{raw = \"2020-05-01\"}",
            "{raw = \"2020~\"}",
        ] {
            let src = format!("[k]\ntype = \"book\"\nissued = {ok}\n");
            let (refs, ds) = References::from_toml(&src);
            assert!(ds.is_empty(), "{src:?}: {ds:?}");
            assert_eq!(refs.len(), 1);
        }
    }

    /// Plan D1: `refs` is a JSON array of items with a RefKey `id`, checked
    /// like the part; a key given twice, or in both, is E-REF-SYNTAX.
    #[test]
    fn d1_refs_json_checked_like_the_part() {
        let (refs, ds) = References::from_json(
            r#"[{"id": "doe2021", "type": "article-journal", "title": "Notes on Notes"}]"#,
        );
        assert!(ds.is_empty(), "{ds:?}");
        assert!(refs.get("doe2021").is_some());
        for bad in [
            "{}",
            "not json",
            "[1]",
            r#"[{"type": "book"}]"#,
            r#"[{"id": "Bad key", "type": "book"}]"#,
            r#"[{"id": "k", "type": "book"}, {"id": "k", "type": "book"}]"#,
            r#"[{"id": "k", "type": "book", "issued": {"date-parts": [[2020], [2021]]}}]"#,
        ] {
            let (_, ds) = References::from_json(bad);
            assert_eq!(codes(&ds), [E_REF_SYNTAX], "{bad}: {ds:?}");
        }
        let (mut part, _) = References::from_toml(SMITH);
        let (extra, _) = References::from_json(r#"[{"id": "smith2020", "type": "book"}]"#);
        assert_eq!(codes(&part.merge(extra)), [E_REF_SYNTAX]);
    }

    /// W-REF-UNUSED: valid items that nothing uses, by key; E-REF-MISSING
    /// for an undefined key only.
    #[test]
    fn w_ref_unused_and_e_ref_missing() {
        let src = format!("{SMITH}\n[doe2021]\ntype = \"book\"\n\n[bad]\ntitle = \"x\"\n");
        let (refs, ds) = References::from_toml(&src);
        assert_eq!(codes(&ds), [E_REF_SYNTAX]);
        let mut uses = Uses::default();
        uses.add("smith2020");
        let unused = refs.unused(&uses);
        assert_eq!(codes(&unused), [W_REF_UNUSED]);
        assert!(unused[0].message.contains("doe2021"));
        assert!(refs.missing("bad", "citation").is_none());
        assert_eq!(
            refs.missing("nobody2000", "citation").map(|d| d.code),
            Some(E_REF_MISSING.to_owned())
        );
    }
}
