//! [`Header`]: a typed, all-optional view of an entry's TOML front matter
//! (A7, spec §1.3, §7.6; decisions D1, D7 and D8 of 2026-12-13).
//!
//! The entry's raw front matter stays the source of truth for editing (D7):
//! this view is for reading, and [`Header::to_toml_string`] is for new
//! entries and tests, not for rewriting an author's file.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use toml::value::{Date, Datetime, Offset, Time};
use toml::{Table, Value};

use crate::diagnostic::{Diagnostic, Origin};
use crate::entry::{EntryId, EntryPath};
use crate::fields::{WELL_KNOWN_FIELDS, is_site_field, is_well_known};
use crate::toml_util::{describe_error, push_key, push_key_value};

/// Invalid front-matter TOML (spec §1.3).
pub const E_ENV: &str = "E-ENV";
/// A header key with the wrong type, or a required module key missing
/// (spec §7.6, case e46; D8).
pub const E_HEADER_TYPE: &str = "E-HEADER-TYPE";
/// A key in a module namespace that the module doesn't declare (D8).
pub const W_HEADER_UNDECLARED: &str = "W-HEADER-UNDECLARED";
/// A top-level table that no module declares (D8).
pub const W_HEADER_NAMESPACE: &str = "W-HEADER-NAMESPACE";

/// A `date` or `updated` value (spec §7.6): a TOML date or date-time, local
/// or with an offset (D7). A time-only value is a type error, so the date
/// part is always there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeaderDate {
    date: Date,
    time: Option<Time>,
    offset: Option<Offset>,
}

impl HeaderDate {
    /// Accepts a TOML value with a date part (local date, local date-time or
    /// offset date-time); refuses a local time or an offset without a time.
    pub fn from_datetime(dt: Datetime) -> Option<Self> {
        let date = dt.date?;
        if dt.offset.is_some() && dt.time.is_none() {
            return None;
        }
        Some(Self {
            date,
            time: dt.time,
            offset: dt.offset,
        })
    }

    /// The date part.
    pub fn date(&self) -> Date {
        self.date
    }

    /// The time, for a date-time.
    pub fn time(&self) -> Option<Time> {
        self.time
    }

    /// The offset, for an offset date-time.
    pub fn offset(&self) -> Option<Offset> {
        self.offset
    }

    /// The TOML value.
    pub fn to_datetime(&self) -> Datetime {
        Datetime {
            date: Some(self.date),
            time: self.time,
            offset: self.offset,
        }
    }
}

/// A `part` value (spec §7.6): an integer or a float, never a boolean.
/// Non-finite floats (`nan`, `inf`) are accepted, as the oracle does (D7).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PartNumber {
    /// `part = 3`
    Integer(i64),
    /// `part = 2.5`
    Float(f64),
}

impl PartNumber {
    fn to_value(self) -> Value {
        match self {
            Self::Integer(i) => Value::Integer(i),
            Self::Float(f) => Value::Float(f),
        }
    }
}

/// The parsed entry header (A7, spec §7.6). Every well-known field is
/// optional and nullable at this layer (absent = null).
///
/// Invariants that [`Header::parse`] upholds and [`Header::to_toml_string`]
/// relies on: `free` and `namespaces` never hold a well-known name, share no
/// key, and `free` holds no table (a table is a namespace). The writer skips
/// keys that break the first two rules; a table in `free` is written inline
/// and so reads back as a namespace.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Header {
    /// `id`: the stable entry ID (A6a); optional in the model (D7).
    pub id: Option<EntryId>,
    /// `module`: `<id>@<major>`; only "a string" here, the site layer
    /// checks the grammar (D1).
    pub module: Option<String>,
    /// `format`, e.g. `blog-entry/1`.
    pub format: Option<String>,
    /// `date`: published.
    pub date: Option<HeaderDate>,
    /// `updated`: modified.
    pub updated: Option<HeaderDate>,
    /// `draft`: never leaves the machine when `true` (DEC-14 D9, R3).
    pub draft: Option<bool>,
    /// `tags`.
    pub tags: Option<Vec<String>>,
    /// `series`.
    pub series: Option<String>,
    /// `part`: position in the series.
    pub part: Option<PartNumber>,
    /// `description` (page head).
    pub description: Option<String>,
    /// `image` (page head).
    pub image: Option<String>,
    /// `image_alt` (page head).
    pub image_alt: Option<String>,
    /// `lang` (page head).
    pub lang: Option<String>,
    /// Free-form top-level keys of any non-table type, arrays of tables
    /// included (spec §7.6).
    pub free: BTreeMap<String, Value>,
    /// Module namespaces: every other top-level table, including inline
    /// tables and dotted keys (spec §7.6, D1).
    pub namespaces: BTreeMap<String, Table>,
}

impl Header {
    /// Parses front matter (the text between the `+++` lines).
    ///
    /// Invalid TOML is `Err` with `E-ENV` (spec §1.3). Otherwise each
    /// well-known field with the wrong type gives one `E-HEADER-TYPE`
    /// diagnostic (field = the key) and is `None` in the view (spec §7.6).
    /// Well-known names are checked before the table rule, so `[tags]` is a
    /// type error, not a namespace (D7, as the oracle does).
    #[allow(
        clippy::result_large_err,
        reason = "called once per entry; the error is the diagnostic the caller reports"
    )]
    pub fn parse(src: &str) -> Result<(Self, Vec<Diagnostic>), Diagnostic> {
        let table: Table = toml::from_str(src).map_err(|e| {
            Diagnostic::error(
                E_ENV,
                format!(
                    "front matter is not valid TOML: {}",
                    describe_error(src, &e)
                ),
            )
            .with_origin(Origin::RenderCore)
        })?;
        let mut header = Self::default();
        let mut diags = Vec::new();
        for name in WELL_KNOWN_FIELDS {
            if let Some(value) = table.get(name)
                && !header.set_well_known(name, value)
            {
                diags.push(
                    Diagnostic::error(
                        E_HEADER_TYPE,
                        format!(
                            "header field '{name}' must be {}, not {}",
                            expected_type(name),
                            describe_value(value)
                        ),
                    )
                    .with_field(name)
                    .with_origin(Origin::RenderCore),
                );
            }
        }
        for (key, value) in table {
            if is_well_known(&key) {
                continue;
            }
            match value {
                Value::Table(t) => {
                    header.namespaces.insert(key, t);
                }
                other => {
                    header.free.insert(key, other);
                }
            }
        }
        Ok((header, diags))
    }

    /// Sets a well-known field if `value` has its type; false otherwise.
    fn set_well_known(&mut self, name: &str, value: &Value) -> bool {
        let string = || value.as_str().map(str::to_owned);
        let date = || {
            value
                .as_datetime()
                .copied()
                .and_then(HeaderDate::from_datetime)
        };
        match name {
            "id" => {
                self.id = value.as_str().and_then(|s| EntryId::parse(s).ok());
                self.id.is_some()
            }
            "module" => set(&mut self.module, string()),
            "format" => set(&mut self.format, string()),
            "date" => set(&mut self.date, date()),
            "updated" => set(&mut self.updated, date()),
            "draft" => set(&mut self.draft, value.as_bool()),
            "tags" => set(&mut self.tags, string_array(value)),
            "series" => set(&mut self.series, string()),
            "part" => set(
                &mut self.part,
                match value {
                    Value::Integer(i) => Some(PartNumber::Integer(*i)),
                    Value::Float(f) => Some(PartNumber::Float(*f)),
                    _ => None,
                },
            ),
            "description" => set(&mut self.description, string()),
            "image" => set(&mut self.image, string()),
            "image_alt" => set(&mut self.image_alt, string()),
            "lang" => set(&mut self.lang, string()),
            _ => false,
        }
    }

    /// The well-known fields that are set, in spec §7.6 order.
    fn well_known_values(&self) -> Vec<(&'static str, Value)> {
        let s = |v: &Option<String>| v.clone().map(Value::String);
        let d = |v: &Option<HeaderDate>| v.map(|d| Value::Datetime(d.to_datetime()));
        let fields = [
            (
                "id",
                self.id.as_ref().map(|id| Value::String(id.to_string())),
            ),
            ("module", s(&self.module)),
            ("format", s(&self.format)),
            ("date", d(&self.date)),
            ("updated", d(&self.updated)),
            ("draft", self.draft.map(Value::Boolean)),
            (
                "tags",
                self.tags
                    .as_ref()
                    .map(|t| Value::Array(t.iter().cloned().map(Value::String).collect())),
            ),
            ("series", s(&self.series)),
            ("part", self.part.map(PartNumber::to_value)),
            ("description", s(&self.description)),
            ("image", s(&self.image)),
            ("image_alt", s(&self.image_alt)),
            ("lang", s(&self.lang)),
        ];
        fields
            .into_iter()
            .filter_map(|(k, v)| v.map(|v| (k, v)))
            .collect()
    }

    /// Writes the header as TOML front matter (without the `+++` lines):
    /// well-known fields in spec order, then free-form keys, then one
    /// `[namespace]` table each (D7). Values are written inline. The output
    /// is deterministic, and `Header::parse` of it gives back an equal
    /// header (NaN `part` values aside, since NaN never equals itself).
    pub fn to_toml_string(&self) -> String {
        let mut out = String::new();
        for (key, value) in self.well_known_values() {
            push_key_value(&mut out, key, &value);
        }
        for (key, value) in &self.free {
            if is_well_known(key) || self.namespaces.contains_key(key) {
                continue;
            }
            push_key_value(&mut out, key, value);
        }
        for (ns, table) in &self.namespaces {
            if is_well_known(ns) {
                continue;
            }
            if !out.is_empty() {
                out.push('\n');
            }
            out.push('[');
            push_key(&mut out, ns);
            out.push_str("]\n");
            for (key, value) in table {
                push_key_value(&mut out, key, value);
            }
        }
        out
    }
}

/// The header fields that the site layer checks (DEC-35, spec §7.6; 01
/// §5.1), read by [`Header::site_fields`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SiteFields {
    /// `aliases`: the addresses the entry had while it was live, oldest
    /// first, each once.
    pub aliases: Vec<EntryPath>,
    /// `moved_post`: the entry that moved away from this entry's address.
    pub moved_post: Option<EntryId>,
}

impl Header {
    /// `aliases` and `moved_post`, with one `E-HEADER-TYPE` for each
    /// field that is wrong (DEC-35, spec §7.6; 04 M8: an address is parsed as an
    /// entry path before anything is written there). The home page's
    /// address (the empty path) is refused: no entry leaves it. A wrong
    /// value is left out of the result.
    pub fn site_fields(&self) -> (SiteFields, Vec<Diagnostic>) {
        let mut out = SiteFields::default();
        let mut diags = Vec::new();
        let mut wrong = |field: &str, message: String| {
            diags.push(
                Diagnostic::error(E_HEADER_TYPE, message)
                    .with_field(field)
                    .with_origin(Origin::RenderCore),
            );
        };
        let table = |name: &str| self.namespaces.contains_key(name).then_some("a table");
        match self.free.get("aliases") {
            Some(Value::Array(list)) => {
                // One report for the field, as for the well-known ones, and
                // a set for the duplicates: a header can hold many (04 M9).
                let mut seen = BTreeSet::new();
                let mut first_wrong = None;
                for value in list {
                    let parsed = match value.as_str() {
                        None => Err(format!(
                            "header field 'aliases' must be an array of strings, but it holds {}",
                            describe_value(value)
                        )),
                        Some("") => Err("header field 'aliases' holds an empty address".to_owned()),
                        Some(s) => EntryPath::parse(s).map_err(|e| {
                            format!(
                                "header field 'aliases' holds {s:?}, which isn't an address: {e}"
                            )
                        }),
                    };
                    match parsed {
                        Ok(p) if seen.insert(p.clone()) => out.aliases.push(p),
                        Ok(_) => {}
                        Err(message) => first_wrong = first_wrong.or(Some(message)),
                    }
                }
                if let Some(message) = first_wrong {
                    wrong("aliases", message);
                }
            }
            other => {
                if let Some(found) = other.map(describe_value).or(table("aliases")) {
                    wrong(
                        "aliases",
                        format!("header field 'aliases' must be an array of strings, not {found}"),
                    );
                }
            }
        }
        let moved = self.free.get("moved_post");
        out.moved_post = moved
            .and_then(Value::as_str)
            .and_then(|s| EntryId::parse(s).ok());
        if out.moved_post.is_none()
            && let Some(found) = moved.map(describe_value).or(table("moved_post"))
        {
            wrong(
                "moved_post",
                format!(
                    "header field 'moved_post' must be {}, not {found}",
                    expected_type("id")
                ),
            );
        }
        (out, diags)
    }
}

fn set<T>(slot: &mut Option<T>, value: Option<T>) -> bool {
    *slot = value;
    slot.is_some()
}

fn string_array(value: &Value) -> Option<Vec<String>> {
    value
        .as_array()?
        .iter()
        .map(|v| v.as_str().map(str::to_owned))
        .collect()
}

fn expected_type(name: &str) -> &'static str {
    match name {
        "id" => "an entry ID ([a-z0-9][a-z0-9-]{0,63})",
        "date" | "updated" => "a TOML date or date-time",
        "draft" => "a boolean",
        "tags" => "an array of strings",
        "part" => "an integer or a float",
        _ => "a string",
    }
}

fn describe_value(value: &Value) -> &'static str {
    match value {
        Value::String(_) => "a string",
        Value::Integer(_) => "an integer",
        Value::Float(_) => "a float",
        Value::Boolean(_) => "a boolean",
        Value::Datetime(dt) if dt.date.is_none() => "a time",
        Value::Datetime(_) => "a date",
        Value::Array(_) => "an array",
        Value::Table(_) => "a table",
    }
}

/// The type of a module header key, declared in the manifest's `[header]`
/// table (A7, 01 §2.1; types approved by the user, 2026-12-13).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HeaderKeyType {
    /// A TOML string.
    String,
    /// A TOML integer.
    Integer,
    /// A TOML integer or float.
    Number,
    /// A TOML boolean.
    Boolean,
    /// A TOML date or date-time (not a time alone), as for `date`.
    Date,
    /// An array of strings, as for `tags`.
    Strings,
}

impl HeaderKeyType {
    /// Whether `value` has this type.
    pub fn matches(self, value: &Value) -> bool {
        match self {
            Self::String => value.is_str(),
            Self::Integer => value.is_integer(),
            Self::Number => value.is_integer() || value.is_float(),
            Self::Boolean => value.is_bool(),
            Self::Date => value
                .as_datetime()
                .is_some_and(|dt| HeaderDate::from_datetime(*dt).is_some()),
            Self::Strings => string_array(value).is_some(),
        }
    }

    /// The name used in the manifest.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::String => "string",
            Self::Integer => "integer",
            Self::Number => "number",
            Self::Boolean => "boolean",
            Self::Date => "date",
            Self::Strings => "strings",
        }
    }
}

/// One `[header]` declaration, e.g. `"recipe.serves" = { type = "integer",
/// nullable = true }` (01 §2.1). `nullable` defaults to true; since TOML has
/// no null, `nullable = false` means the key is required (D8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct HeaderKeyDecl {
    /// The key's type.
    pub r#type: HeaderKeyType,
    /// Whether the key may be absent.
    #[serde(default = "default_true")]
    pub nullable: bool,
}

fn default_true() -> bool {
    true
}

/// Module header declarations by namespace, then key (D1, D8).
pub type HeaderDecls = BTreeMap<String, BTreeMap<String, HeaderKeyDecl>>;

/// Checks the header's module namespaces against the declarations that
/// apply to the entry (D8; the caller decides which modules count, normally
/// the entry's module chain).
///
/// - a declared key with the wrong type, or a `nullable = false` key that is
///   absent: `E-HEADER-TYPE`, field `<ns>.<key>`;
/// - a key in a declared namespace that isn't declared:
///   `W-HEADER-UNDECLARED`, field `<ns>.<key>`;
/// - a namespace no declaration covers: `W-HEADER-NAMESPACE`, field `<ns>`.
pub fn check_module_keys(header: &Header, decls: &HeaderDecls) -> Vec<Diagnostic> {
    let mut diags = Vec::new();
    let diag = |d: Diagnostic| d.with_origin(Origin::RenderCore);
    for (ns, keys) in decls {
        let table = header.namespaces.get(ns);
        for (key, decl) in keys {
            let field = format!("{ns}.{key}");
            match table.and_then(|t| t.get(key)) {
                Some(value) if !decl.r#type.matches(value) => diags.push(diag(
                    Diagnostic::error(
                        E_HEADER_TYPE,
                        format!(
                            "header key '{field}' must be {}, not {}",
                            decl.r#type.as_str(),
                            describe_value(value)
                        ),
                    )
                    .with_field(field),
                )),
                None if !decl.nullable => diags.push(diag(
                    Diagnostic::error(
                        E_HEADER_TYPE,
                        format!("header key '{field}' is required (it isn't nullable)"),
                    )
                    .with_field(field),
                )),
                _ => {}
            }
        }
        for key in table.into_iter().flat_map(Table::keys) {
            if !keys.contains_key(key) {
                diags.push(diag(
                    Diagnostic::warning(
                        W_HEADER_UNDECLARED,
                        format!("no module declares the header key '{ns}.{key}'"),
                    )
                    .with_field(format!("{ns}.{key}")),
                ));
            }
        }
    }
    for ns in header.namespaces.keys() {
        // `[aliases]` is `Header::site_fields`' type error, not a namespace.
        if !decls.contains_key(ns) && !is_site_field(ns) {
            diags.push(diag(
                Diagnostic::warning(
                    W_HEADER_NAMESPACE,
                    format!("no module declares the header namespace [{ns}]"),
                )
                .with_field(ns.clone()),
            ));
        }
    }
    diags
}
