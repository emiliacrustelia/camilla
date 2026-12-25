//! Entry header tests (A7, spec §1.3, §7.6; decisions D1, D7, D8): one test
//! per well-known field, case e46, agreement with the oracle's cases, module
//! key checks and the `parse(write(h)) == h` property.

// Tests may unwrap (.claude/rules/rust.md); helpers outside #[test] need this.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use model::header::{E_ENV, E_HEADER_TYPE, W_HEADER_NAMESPACE, W_HEADER_UNDECLARED};
use model::{
    Diagnostic, EntryId, Header, HeaderDate, HeaderDecls, HeaderKeyDecl, HeaderKeyType, Origin,
    PartNumber, Severity, check_module_keys,
};
use proptest::prelude::*;
use toml::value::{Date, Datetime, Offset, Time};
use toml::{Table, Value};

fn parse_ok(src: &str) -> (Header, Vec<Diagnostic>) {
    let parsed = Header::parse(src);
    assert!(parsed.is_ok(), "{src:?}: {parsed:?}");
    parsed.unwrap()
}

/// Parses `name = value` for every good and bad value text: good values
/// give no diagnostic and a set field; bad ones give exactly one
/// E-HEADER-TYPE on `name` and leave the field unset.
fn check_field(name: &str, set: fn(&Header) -> bool, good: &[&str], bad: &[&str]) {
    for v in good {
        let src = format!("{name} = {v}");
        let (h, diags) = parse_ok(&src);
        assert!(diags.is_empty(), "{src}: {diags:?}");
        assert!(set(&h), "{src}: field not set");
        assert!(h.free.is_empty() && h.namespaces.is_empty(), "{src}");
    }
    for v in bad {
        let src = format!("{name} = {v}");
        let (h, diags) = parse_ok(&src);
        assert_eq!(diags.len(), 1, "{src}: {diags:?}");
        let d = &diags[0];
        assert_eq!(d.code, E_HEADER_TYPE, "{src}");
        assert_eq!(d.severity, Severity::Error);
        assert_eq!(d.field.as_deref(), Some(name), "{src}");
        assert_eq!(d.origin, Origin::RenderCore);
        assert!(!set(&h), "{src}: a wrongly typed field was kept");
        assert!(h.free.is_empty() && h.namespaces.is_empty(), "{src}");
    }
}

const STRING_GOOD: &[&str] = &["\"x\"", "''", "\"\"\"multi\nline\"\"\""];
const STRING_BAD: &[&str] = &["1", "1.5", "true", "2026-12-11", "[\"x\"]", "{ a = 1 }"];

#[test]
fn a7_id() {
    check_field(
        "id",
        |h| h.id.is_some(),
        &["\"01jfz3k2q8m4v7x9b2c5d8e1f0\"", "\"a\"", "\"my-entry-1\""],
        &[
            "\"Upper\"",
            "\"-a\"",
            "\"a_b\"",
            "\"\"",
            "1",
            "true",
            "[\"a\"]",
        ],
    );
    let (h, _) = parse_ok("id = \"01jfz3k2q8m4v7x9b2c5d8e1f0\"");
    assert_eq!(
        h.id,
        Some(EntryId::parse("01jfz3k2q8m4v7x9b2c5d8e1f0").unwrap())
    );
}

#[test]
fn a7_module() {
    // Only "a string" at this layer: the grammar is the site layer's (D1),
    // and the oracle accepts module = "!!!".
    check_field(
        "module",
        |h| h.module.is_some(),
        &["\"core.blog@1\"", "\"!!!\""],
        STRING_BAD,
    );
}

#[test]
fn a7_format() {
    check_field("format", |h| h.format.is_some(), STRING_GOOD, STRING_BAD);
}

const DATE_GOOD: &[&str] = &[
    "2026-12-11",
    "2026-12-11T08:30:00",
    "2026-12-11 08:30:00.5",
    "2026-12-11T08:30:00Z",
    "2026-12-11T08:30:00+01:00",
    "2026-12-11T08:30:00.123-05:30",
];
const DATE_BAD: &[&str] = &[
    "08:30:00",
    "\"2026-12-11\"",
    "20261211",
    "true",
    "[2026-12-11]",
];

#[test]
fn a7_date() {
    check_field("date", |h| h.date.is_some(), DATE_GOOD, DATE_BAD);
    let (h, _) = parse_ok("date = 2026-12-11T08:30:00Z");
    let d = h.date.unwrap();
    assert_eq!(
        d.date(),
        Date {
            year: 2026,
            month: 12,
            day: 11
        }
    );
    assert_eq!(d.offset(), Some(Offset::Z));
    assert_eq!(d.time().map(|t| (t.hour, t.minute)), Some((8, 30)));
}

#[test]
fn a7_updated() {
    check_field("updated", |h| h.updated.is_some(), DATE_GOOD, DATE_BAD);
}

#[test]
fn a7_draft() {
    check_field(
        "draft",
        |h| h.draft.is_some(),
        &["true", "false"],
        &["\"yes\"", "1", "0", "[true]"],
    );
    assert_eq!(parse_ok("draft = true").0.draft, Some(true));
}

#[test]
fn a7_tags() {
    check_field(
        "tags",
        |h| h.tags.is_some(),
        &["[]", "[\"wasm\", \"rust\"]", "['a']"],
        &[
            "\"wasm\"",
            "[1]",
            "[\"a\", 1]",
            "[[\"a\"]]",
            "{ a = \"b\" }",
            "true",
        ],
    );
    assert_eq!(
        parse_ok("tags = [\"wasm\", \"rust\"]").0.tags,
        Some(vec!["wasm".to_owned(), "rust".to_owned()])
    );
}

#[test]
fn a7_series() {
    check_field("series", |h| h.series.is_some(), STRING_GOOD, STRING_BAD);
}

#[test]
fn a7_part() {
    // Non-finite floats are accepted, as the oracle does (D7).
    check_field(
        "part",
        |h| h.part.is_some(),
        &["3", "-1", "0", "2.5", "1e3", "nan", "inf", "-inf"],
        &["true", "false", "\"two\"", "2026-12-11", "[1]"],
    );
    assert_eq!(parse_ok("part = 3").0.part, Some(PartNumber::Integer(3)));
    assert_eq!(parse_ok("part = 2.5").0.part, Some(PartNumber::Float(2.5)));
}

#[test]
fn a7_description() {
    check_field(
        "description",
        |h| h.description.is_some(),
        STRING_GOOD,
        STRING_BAD,
    );
}

#[test]
fn a7_image() {
    check_field("image", |h| h.image.is_some(), STRING_GOOD, STRING_BAD);
}

#[test]
fn a7_image_alt() {
    check_field(
        "image_alt",
        |h| h.image_alt.is_some(),
        STRING_GOOD,
        STRING_BAD,
    );
}

#[test]
fn a7_lang() {
    check_field("lang", |h| h.lang.is_some(), STRING_GOOD, STRING_BAD);
}

#[test]
fn a7_every_field_wrong_at_once() {
    let src = "id = 1\nmodule = 1\nformat = 1\ndate = 1\nupdated = 1\ndraft = 1\n\
               tags = 1\nseries = 1\npart = true\ndescription = 1\nimage = 1\n\
               image_alt = 1\nlang = 1\n";
    let (h, diags) = parse_ok(src);
    let fields: Vec<_> = diags.iter().filter_map(|d| d.field.as_deref()).collect();
    // Reported in spec §7.6 order, one each.
    assert_eq!(fields, model::fields::WELL_KNOWN_FIELDS);
    assert_eq!(h, Header::default());
}

#[test]
fn spec_1_3_invalid_toml_is_e_env() {
    for src in [
        "format = blog-entry/1",
        "a = 1\na = 2",
        "[x]\n[x]",
        "a = \"unclosed",
        "= 1",
    ] {
        let d = Header::parse(src).expect_err(src);
        assert_eq!(d.code, E_ENV, "{src}");
        assert_eq!(d.severity, Severity::Error);
        assert_eq!(d.origin, Origin::RenderCore);
        assert!(d.message.contains("line"), "{src}: {}", d.message);
    }
    assert_eq!(parse_ok(""), (Header::default(), vec![]));
}

#[test]
fn d7_well_known_name_as_table_is_type_error() {
    for src in [
        "[tags]\na = 1",
        "draft = { a = 1 }",
        "part.x = 1",
        "[id]",
        "[[series]]\na = 1",
    ] {
        let (h, diags) = parse_ok(src);
        let codes: Vec<_> = diags.iter().map(|d| d.code.as_str()).collect();
        assert_eq!(codes, [E_HEADER_TYPE], "{src}");
        assert!(h.namespaces.is_empty() && h.free.is_empty(), "{src}: {h:?}");
    }
}

#[test]
fn a7_namespaces_and_free_form() {
    let src = r#"
format = "blog-entry/1"
mood = "calm"
slug = "on-margins"
count = 3
inline = { a = 1 }
dotted.key = 2

[[gallery]]
src = "a.png"

[blog]
theme-note = "a namespaced module key"

[recipe]
serves = 4
"#;
    let (h, diags) = parse_ok(src);
    assert!(diags.is_empty(), "{diags:?}");
    assert_eq!(h.format.as_deref(), Some("blog-entry/1"));
    let free: Vec<_> = h.free.keys().map(String::as_str).collect();
    assert_eq!(free, ["count", "gallery", "mood", "slug"]);
    assert!(
        h.free["gallery"].is_array(),
        "arrays of tables are free-form"
    );
    let ns: Vec<_> = h.namespaces.keys().map(String::as_str).collect();
    assert_eq!(ns, ["blog", "dotted", "inline", "recipe"]);
    assert_eq!(h.namespaces["recipe"]["serves"].as_integer(), Some(4));
    assert_eq!(h.namespaces["dotted"]["key"].as_integer(), Some(2));
}

#[test]
fn d7_writer_order_spec_then_free_then_namespaces() {
    let src = "[zeta]\nk = 1\n[blog]\ntheme-note = \"x\"\n";
    let mut h = parse_ok(src).0;
    h.lang = Some("en".into());
    h.id = Some(EntryId::parse("e1").unwrap());
    h.part = Some(PartNumber::Integer(2));
    h.free.insert("mood".into(), Value::String("calm".into()));
    h.free.insert("odd key".into(), Value::Integer(1));
    let out = h.to_toml_string();
    assert_eq!(
        out,
        "id = \"e1\"\npart = 2\nlang = \"en\"\nmood = \"calm\"\n\"odd key\" = 1\n\
         \n[blog]\ntheme-note = \"x\"\n\n[zeta]\nk = 1\n"
    );
    assert_eq!(parse_ok(&out), (h, vec![]));
}

#[test]
fn d7_non_finite_part_round_trips() {
    for (src, check) in [
        ("part = nan", f64::is_nan as fn(f64) -> bool),
        ("part = inf", |f: f64| f == f64::INFINITY),
        ("part = -inf", |f: f64| f == f64::NEG_INFINITY),
    ] {
        let h = parse_ok(src).0;
        let back = parse_ok(&h.to_toml_string()).0;
        match back.part {
            Some(PartNumber::Float(f)) => assert!(check(f), "{src}: {f}"),
            other => panic!("{src}: {other:?}"),
        }
    }
}

#[test]
fn d7_writer_skips_keys_that_break_the_invariants() {
    let mut h = Header::default();
    h.free.insert("tags".into(), Value::Integer(1));
    h.free.insert("both".into(), Value::Integer(1));
    h.namespaces.insert("both".into(), Table::new());
    h.namespaces.insert("draft".into(), Table::new());
    let (back, diags) = parse_ok(&h.to_toml_string());
    assert!(diags.is_empty(), "{diags:?}");
    assert!(back.free.is_empty());
    assert_eq!(back.namespaces.keys().collect::<Vec<_>>(), ["both"]);
}

#[test]
fn a7_header_date_needs_a_date_part() {
    let time = Time {
        hour: 8,
        minute: 0,
        second: Some(0),
        nanosecond: None,
    };
    let date = Date {
        year: 2026,
        month: 1,
        day: 2,
    };
    let dt = |date, time, offset| Datetime { date, time, offset };
    assert!(HeaderDate::from_datetime(dt(None, Some(time), None)).is_none());
    assert!(HeaderDate::from_datetime(dt(Some(date), None, Some(Offset::Z))).is_none());
    for ok in [
        dt(Some(date), None, None),
        dt(Some(date), Some(time), None),
        dt(
            Some(date),
            Some(time),
            Some(Offset::Custom { minutes: -90 }),
        ),
    ] {
        assert_eq!(
            HeaderDate::from_datetime(ok).map(|d| d.to_datetime()),
            Some(ok)
        );
    }
}

// ---------------------------------------------------------------------------
// Module keys (D8)
// ---------------------------------------------------------------------------

fn decls(rows: &[(&str, &str, HeaderKeyType, bool)]) -> HeaderDecls {
    let mut out = HeaderDecls::new();
    for (ns, key, ty, nullable) in rows {
        out.entry((*ns).to_owned()).or_default().insert(
            (*key).to_owned(),
            HeaderKeyDecl {
                r#type: *ty,
                nullable: *nullable,
            },
        );
    }
    out
}

fn module_codes(src: &str, decls: &HeaderDecls) -> Vec<(String, String)> {
    let (h, diags) = parse_ok(src);
    assert!(diags.is_empty(), "{diags:?}");
    check_module_keys(&h, decls)
        .into_iter()
        .map(|d| {
            assert!(d.severity_matches_code(), "{d:?}");
            assert_eq!(d.origin, Origin::RenderCore);
            (d.code, d.field.unwrap_or_default())
        })
        .collect()
}

fn pairs(rows: &[(&str, &str)]) -> Vec<(String, String)> {
    rows.iter()
        .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
        .collect()
}

#[test]
fn a7_module_key_types() {
    use HeaderKeyType as T;
    let cases: [(T, &[&str], &[&str]); 6] = [
        (T::String, &["\"x\""], &["1", "true"]),
        (T::Integer, &["4", "-1"], &["4.0", "\"4\"", "true"]),
        (T::Number, &["4", "4.5", "nan"], &["\"4\"", "true"]),
        (T::Boolean, &["true"], &["1", "\"true\""]),
        (
            T::Date,
            &["2026-12-11", "2026-12-11T08:00:00Z"],
            &["08:00:00", "\"2026-12-11\""],
        ),
        (T::Strings, &["[]", "[\"a\"]"], &["\"a\"", "[1]"]),
    ];
    for (ty, good, bad) in cases {
        let d = decls(&[("recipe", "k", ty, true)]);
        for v in good {
            assert_eq!(
                module_codes(&format!("[recipe]\nk = {v}"), &d),
                vec![],
                "{ty:?} {v}"
            );
        }
        for v in bad {
            assert_eq!(
                module_codes(&format!("[recipe]\nk = {v}"), &d),
                pairs(&[(E_HEADER_TYPE, "recipe.k")]),
                "{ty:?} {v}"
            );
        }
    }
}

#[test]
fn d8_module_key_not_nullable_is_required() {
    let d = decls(&[
        ("recipe", "serves", HeaderKeyType::Integer, false),
        ("recipe", "note", HeaderKeyType::String, true),
    ]);
    // Absent = null (TOML has no null), with or without the table.
    assert_eq!(
        module_codes("[recipe]\nnote = \"x\"", &d),
        pairs(&[(E_HEADER_TYPE, "recipe.serves")])
    );
    assert_eq!(
        module_codes("", &d),
        pairs(&[(E_HEADER_TYPE, "recipe.serves")])
    );
    assert_eq!(module_codes("[recipe]\nserves = 2", &d), vec![]);
}

#[test]
fn d8_undeclared_module_key_warns() {
    let d = decls(&[("blog", "theme-note", HeaderKeyType::String, true)]);
    assert_eq!(
        module_codes("[blog]\ntheme-note = \"x\"\nextra = 1\n", &d),
        pairs(&[(W_HEADER_UNDECLARED, "blog.extra")])
    );
}

#[test]
fn d8_undeclared_namespace_warns() {
    let d = decls(&[("blog", "theme-note", HeaderKeyType::String, true)]);
    assert_eq!(
        module_codes("mood = 1\n[minibook]\nchapter = \"c1\"\n[blog]\n", &d),
        pairs(&[(W_HEADER_NAMESPACE, "minibook")])
    );
}

// ---------------------------------------------------------------------------
// The oracle's cases (read-only: planning/design/annotation_ref/cases)
// ---------------------------------------------------------------------------

fn cases_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../planning/design/annotation_ref/cases")
}

struct Case {
    name: String,
    source: String,
    valid: bool,
    errors: BTreeSet<String>,
}

/// Reads a case as annref.py's `read_case` does: header lines, then
/// `----- <name>` sections; `source-file` replaces the source section.
fn read_case(path: &Path) -> Case {
    let raw = fs::read_to_string(path).unwrap();
    let mut head = BTreeMap::new();
    let mut sections: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    let mut current: Option<String> = None;
    for line in raw.split('\n') {
        let section = line
            .strip_prefix("----- ")
            .filter(|n| !n.is_empty() && n.chars().all(|c| c.is_alphanumeric() || c == '_'));
        if let Some(name) = section {
            current = Some(name.to_owned());
            sections.insert(name.to_owned(), Vec::new());
        } else if let Some(name) = &current {
            sections.get_mut(name).unwrap().push(line);
        } else if let Some((k, v)) = line.split_once(':') {
            head.insert(k.trim().to_owned(), v.trim().to_owned());
        }
    }
    let joined = |name: &str| {
        let mut lines = sections.get(name).cloned().unwrap_or_default();
        while lines.last() == Some(&"") {
            lines.pop();
        }
        lines.join("\n") + "\n"
    };
    let source = match head.get("source-file") {
        Some(file) => fs::read_to_string(path.parent().unwrap().join(file)).unwrap(),
        None => joined("source"),
    };
    let expect = joined("expect");
    Case {
        name: head.get("name").cloned().unwrap_or_default(),
        source,
        valid: json_bool(&expect, "valid"),
        errors: json_strings(&expect, "errors"),
    }
}

/// `"key": true|false` in the case's expect JSON.
fn json_bool(json: &str, key: &str) -> bool {
    let at = json.find(&format!("\"{key}\"")).expect(key);
    let rest = json[at + key.len() + 2..].trim_start();
    let rest = rest.strip_prefix(':').unwrap().trim_start();
    rest.starts_with("true")
}

/// The strings of `"key": [...]` in the case's expect JSON (empty when the
/// key is absent). The cases have at most one `"errors"` key, at the top.
fn json_strings(json: &str, key: &str) -> BTreeSet<String> {
    let Some(at) = json.find(&format!("\"{key}\"")) else {
        return BTreeSet::new();
    };
    let rest = &json[at..];
    let open = rest.find('[').unwrap();
    let close = rest.find(']').unwrap();
    rest[open + 1..close]
        .split(',')
        .map(|s| s.trim().trim_matches('"').to_owned())
        .filter(|s| !s.is_empty())
        .collect()
}

/// The front matter as the oracle's envelope reads it (spec §1.3): drop a
/// BOM, CRLF → LF, then the lines between a first-line `+++` and the next
/// `+++`. `None` when the front matter isn't closed (an envelope E-ENV).
fn front_matter(source: &str) -> Option<String> {
    let src = source.replace("\r\n", "\n");
    let src = src.strip_prefix('\u{feff}').unwrap_or(&src);
    let lines: Vec<&str> = src.split('\n').collect();
    if lines.first() != Some(&"+++") {
        return Some(String::new());
    }
    let close = lines.iter().skip(1).position(|l| *l == "+++")? + 1;
    Some(lines[1..close].join("\n"))
}

fn header_codes(front: &str) -> BTreeSet<String> {
    match Header::parse(front) {
        Err(d) => BTreeSet::from([d.code]),
        Ok((_, diags)) => diags.into_iter().map(|d| d.code).collect(),
    }
}

#[test]
fn case_e46_header_wrong_type() {
    let case = read_case(&cases_dir().join("e46_header_wrong_type.case"));
    assert_eq!(case.name, "e46_header_wrong_type");
    let front = front_matter(&case.source).unwrap();
    assert!(front.contains("part = \"two\""), "{front}");
    let (_, diags) = parse_ok(&front);
    let fields: BTreeSet<_> = diags.iter().filter_map(|d| d.field.clone()).collect();
    assert_eq!(fields, BTreeSet::from(["draft".into(), "part".into()]));
    assert_eq!(header_codes(&front), case.errors);
    assert_eq!(case.errors, BTreeSet::from([E_HEADER_TYPE.to_owned()]));
}

#[test]
fn oracle_cases_agree_on_header_codes() {
    let mut paths: Vec<PathBuf> = fs::read_dir(cases_dir())
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "case"))
        .collect();
    paths.sort();
    assert!(paths.len() >= 90, "only {} cases", paths.len());
    let (mut checked, mut with_header_type) = (0, 0);
    for path in &paths {
        let case = read_case(path);
        assert!(case.valid == case.errors.is_empty(), "{}", case.name);
        let Some(front) = front_matter(&case.source) else {
            assert!(case.errors.contains(E_ENV), "{}", case.name);
            continue;
        };
        let ours = header_codes(&front);
        for code in &ours {
            assert!(
                case.errors.contains(code),
                "{}: we report {code}, the oracle expects {:?}",
                case.name,
                case.errors
            );
        }
        if case.errors.contains(E_HEADER_TYPE) {
            with_header_type += 1;
            assert!(
                ours.contains(E_HEADER_TYPE),
                "{}: missed E-HEADER-TYPE",
                case.name
            );
        }
        checked += 1;
    }
    assert!(
        checked >= 90 && with_header_type >= 1,
        "{checked} {with_header_type}"
    );
}

// ---------------------------------------------------------------------------
// parse(write(h)) == h (D7)
// ---------------------------------------------------------------------------

fn finite() -> impl Strategy<Value = f64> {
    use proptest::num::f64::{NEGATIVE, NORMAL, POSITIVE, SUBNORMAL, ZERO};
    POSITIVE | NEGATIVE | NORMAL | SUBNORMAL | ZERO
}

fn date() -> impl Strategy<Value = Date> {
    (0u16..=9999, 1u8..=12, 1u8..=28).prop_map(|(year, month, day)| Date { year, month, day })
}

fn time() -> impl Strategy<Value = Time> {
    (
        0u8..24,
        0u8..60,
        0u8..60,
        prop::option::of(1u32..1_000_000_000),
    )
        .prop_map(|(hour, minute, second, nanosecond)| Time {
            hour,
            minute,
            second: Some(second),
            nanosecond,
        })
}

fn offset() -> impl Strategy<Value = Offset> {
    prop_oneof![
        Just(Offset::Z),
        (-1439i16..=1439).prop_map(|minutes| Offset::Custom { minutes }),
    ]
}

fn dated() -> impl Strategy<Value = Datetime> {
    (
        date(),
        prop::option::of((time(), prop::option::of(offset()))),
    )
        .prop_map(|(d, t)| Datetime {
            date: Some(d),
            time: t.map(|(t, _)| t),
            offset: t.and_then(|(_, o)| o),
        })
}

fn any_datetime() -> impl Strategy<Value = Datetime> {
    prop_oneof![
        dated(),
        time().prop_map(|t| Datetime {
            date: None,
            time: Some(t),
            offset: None
        }),
    ]
}

fn key() -> impl Strategy<Value = String> {
    prop_oneof!["[a-z][a-z0-9_-]{0,8}", any::<String>()]
}

fn value() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        any::<String>().prop_map(Value::String),
        any::<i64>().prop_map(Value::Integer),
        finite().prop_map(Value::Float),
        any::<bool>().prop_map(Value::Boolean),
        any_datetime().prop_map(Value::Datetime),
    ];
    leaf.prop_recursive(3, 24, 4, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..4).prop_map(Value::Array),
            prop::collection::btree_map(key(), inner, 0..4)
                .prop_map(|m| Value::Table(m.into_iter().collect())),
        ]
    })
}

fn opt_string() -> impl Strategy<Value = Option<String>> {
    prop::option::of(any::<String>())
}

fn header() -> impl Strategy<Value = Header> {
    let first = (
        prop::option::of("[a-z0-9][a-z0-9-]{0,40}"),
        opt_string(),
        opt_string(),
        prop::option::of(dated()),
        prop::option::of(dated()),
        prop::option::of(any::<bool>()),
        prop::option::of(prop::collection::vec(any::<String>(), 0..4)),
    );
    let second = (
        opt_string(),
        prop::option::of(prop_oneof![
            any::<i64>().prop_map(PartNumber::Integer),
            finite().prop_map(PartNumber::Float),
        ]),
        opt_string(),
        opt_string(),
        opt_string(),
        opt_string(),
    );
    let rest = (
        prop::collection::btree_map(
            key(),
            value().prop_filter("a table is a namespace", |v| !v.is_table()),
            0..4,
        ),
        prop::collection::btree_map(
            key(),
            prop::collection::btree_map(key(), value(), 0..4),
            0..3,
        ),
    );
    (first, second, rest).prop_map(
        |(
            (id, module, format, date, updated, draft, tags),
            (series, part, description, image, image_alt, lang),
            (mut free, namespaces),
        )| {
            let namespaces: BTreeMap<String, Table> = namespaces
                .into_iter()
                .filter(|(k, _)| !model::fields::is_well_known(k))
                .map(|(k, t)| (k, t.into_iter().collect()))
                .collect();
            free.retain(|k, _| !model::fields::is_well_known(k) && !namespaces.contains_key(k));
            Header {
                id: id.map(|s| EntryId::parse(&s).unwrap()),
                module,
                format,
                date: date.and_then(HeaderDate::from_datetime),
                updated: updated.and_then(HeaderDate::from_datetime),
                draft,
                tags,
                series,
                part,
                description,
                image,
                image_alt,
                lang,
                free,
                namespaces,
            }
        },
    )
}

proptest! {
    #[test]
    fn d7_header_toml_round_trip(h in header()) {
        let text = h.to_toml_string();
        let (back, diags) = Header::parse(&text).map_err(|d| TestCaseError::fail(format!("{d}\n{text}")))?;
        prop_assert!(diags.is_empty(), "{diags:?}\n{text}");
        prop_assert_eq!(&back, &h, "{}", text);
        prop_assert_eq!(back.to_toml_string(), text);
    }
}

fn site_fields(src: &str) -> (model::SiteFields, Vec<Diagnostic>) {
    let (h, diags) = Header::parse(src).unwrap();
    assert!(
        diags.is_empty(),
        "the annotation layer reads both as free keys"
    );
    h.site_fields()
}

/// DEC-35, spec §7.6: `aliases` and `moved_post` as the site layer reads
/// them.
#[test]
fn dec35_aliases_and_moved_post_read() {
    let (f, diags) =
        site_fields("aliases = [\"posts/old\", \"older\", \"posts/old\"]\nmoved_post = \"e-1\"\n");
    assert!(diags.is_empty(), "{diags:?}");
    let aliases: Vec<&str> = f.aliases.iter().map(model::EntryPath::as_str).collect();
    assert_eq!(aliases, ["posts/old", "older"]);
    assert_eq!(f.moved_post.unwrap().as_str(), "e-1");
    let (f, diags) = site_fields("id = \"a\"\n");
    assert_eq!((f, diags), (model::SiteFields::default(), Vec::new()));
}

/// DEC-35, spec §7.6, 04 M8: a wrong type, or an alias that isn't an entry
/// path, is one E-HEADER-TYPE for the field, and never reaches the result.
#[test]
fn dec35_aliases_are_entry_paths() {
    for (src, field) in [
        ("aliases = \"posts/old\"", "aliases"),
        ("aliases = 1", "aliases"),
        ("aliases = [1]", "aliases"),
        ("aliases = [\"../x\"]", "aliases"),
        ("aliases = [\"/x\"]", "aliases"),
        ("aliases = [\"_drafts/a\"]", "aliases"),
        ("aliases = [\"_site/config\"]", "aliases"),
        ("aliases = [\"Posts/Old\"]", "aliases"),
        ("aliases = [\"shared\", \"index\"]", "aliases"),
        ("aliases = [\"\"]", "aliases"),
        ("[aliases]\na = 1", "aliases"),
        ("moved_post = 1", "moved_post"),
        ("moved_post = \"Not an ID\"", "moved_post"),
        ("[moved_post]\na = 1", "moved_post"),
    ] {
        let (f, diags) = site_fields(src);
        assert_eq!(f, model::SiteFields::default(), "{src}");
        assert_eq!(diags.len(), 1, "{src}: {diags:?}");
        assert_eq!(diags[0].code, "E-HEADER-TYPE", "{src}");
        assert_eq!(diags[0].field.as_deref(), Some(field), "{src}");
    }
    let (f, diags) = site_fields("aliases = [\"ok\", \"../x\", 3]");
    assert_eq!(f.aliases.len(), 1);
    assert_eq!(diags.len(), 1);
}

/// DEC-35: `[aliases]` is a type error, not an undeclared namespace too.
#[test]
fn dec35_aliases_table_isnt_a_namespace() {
    let (h, _) = Header::parse("[aliases]\na = 1\n[other]\nb = 1\n").unwrap();
    let diags = check_module_keys(&h, &HeaderDecls::new());
    let fields: Vec<_> = diags.iter().map(|d| d.field.as_deref()).collect();
    assert_eq!(fields, [Some("other")]);
}

mod edit {
    use model::EntryPath;
    use std::collections::BTreeMap;

    use model::header_edit::{HeaderEditError, file_names, rename_files, set_aliases, set_draft};
    use proptest::prelude::*;

    fn paths(list: &[&str]) -> Vec<EntryPath> {
        list.iter().map(|p| EntryPath::parse(p).unwrap()).collect()
    }

    /// DEC-35, D7: a move, Unpublish and Restore change one key and leave
    /// the author's comments, order and spacing alone.
    #[test]
    fn dec35_header_edit_keeps_other_bytes() {
        let src =
            "# mine\nid  =  \"a\" # the id\ntags = [\n  \"x\", # one\n]\n\n[blog]\nk = 1 # k\n";
        let with = set_draft(src, true).unwrap();
        assert_eq!(
            with,
            src.replace("]\n\n[blog]", "]\ndraft = true\n\n[blog]")
        );
        assert_eq!(set_draft(&with, true).unwrap(), with);
        assert_eq!(set_draft(&with, false).unwrap(), src);
        assert_eq!(set_draft(src, false).unwrap(), src);

        let a = set_aliases(src, &paths(&["posts/old"])).unwrap();
        assert!(a.contains("\naliases = [\"posts/old\"]\n\n[blog]"), "{a}");
        let b = set_aliases(&a, &paths(&["posts/old", "new"])).unwrap();
        assert!(b.contains("aliases = [\"posts/old\", \"new\"]\n"), "{b}");
        assert_eq!(set_aliases(&b, &[]).unwrap(), src);
    }

    /// The forms a hand-written header can have.
    #[test]
    fn dec35_header_edit_forms() {
        // No key before the first table, none at all, and no final line end.
        assert_eq!(
            set_draft("[blog]\nk = 1\n", true).unwrap(),
            "draft = true\n[blog]\nk = 1\n"
        );
        assert_eq!(set_draft("", true).unwrap(), "draft = true\n");
        assert_eq!(
            set_draft("id = \"a\"", true).unwrap(),
            "id = \"a\"\ndraft = true"
        );
        // CRLF, a quoted key, a trailing comment, a value over lines.
        assert_eq!(
            set_draft("id = \"a\"\r\n[x]\r\n", true).unwrap(),
            "id = \"a\"\r\ndraft = true\r\n[x]\r\n"
        );
        assert_eq!(
            set_draft("\"draft\" = false # no\nid = \"a\"\n", true).unwrap(),
            "\"draft\" = true # no\nid = \"a\"\n"
        );
        assert_eq!(
            set_aliases(
                "aliases = [\n \"a\", # c\n \"b\",\n] # end\nid = \"a\"\n",
                &[]
            )
            .unwrap(),
            "id = \"a\"\n"
        );
        // `draft` in a table isn't the top-level key.
        assert_eq!(
            set_draft("[x]\ndraft = false\n", true).unwrap(),
            "draft = true\n[x]\ndraft = false\n"
        );
    }

    /// R6, DEC-35: files are named by `image` and by a module's own keys, at
    /// any depth; a file with a new name changes there and nowhere else.
    #[test]
    fn r6_header_files_are_found_and_renamed() {
        let src = "id = \"a.png\"\naliases = [\"a.png\"]\nimage = 'a.png' # cover\n\
                   cover = \"b.png\"\n[hero]\nn = nan\n\
                   slides = [{ src = \"a.png\", alt = \"a.png b\" }, [\"c.png\"]]\n";
        assert_eq!(
            file_names(src).unwrap(),
            ["b.png", "a.png b", "a.png", "c.png", "a.png"]
        );
        let names = BTreeMap::from([("a.png".to_owned(), "a \"2\".png".to_owned())]);
        let want = src
            .replace("'a.png' # cover", "\"a \\\"2\\\".png\" # cover")
            .replace("src = \"a.png\"", "src = \"a \\\"2\\\".png\"");
        assert_eq!(rename_files(src, &names).unwrap(), want);
        assert_eq!(rename_files(src, &BTreeMap::new()).unwrap(), src);
        assert!(file_names("id = ").is_err());
    }

    #[test]
    fn dec35_header_edit_refuses_what_it_cant_keep() {
        assert!(matches!(
            set_draft("id = ", true),
            Err(HeaderEditError::Toml(_))
        ));
        for table in [
            "[aliases]\na = 1\n",
            "aliases.a = 1\n",
            "aliases = { a = 1 }\n",
        ] {
            assert!(
                matches!(set_aliases(table, &[]), Err(HeaderEditError::Table(_))),
                "{table}"
            );
        }
    }

    proptest! {
        /// Whatever the header, an edit changes the one key only, and
        /// undoing it gives the same text back.
        #[test]
        fn dec35_header_edit_round_trips(h in super::header(), aliases in prop::collection::vec("[a-z]{1,8}", 1..4)) {
            let mut h = h;
            for k in ["aliases", "moved_post"] {
                h.free.remove(k);
                h.namespaces.remove(k);
            }
            h.draft = None;
            let src = h.to_toml_string();
            let drafted = set_draft(&src, true).unwrap();
            let list: Vec<EntryPath> = aliases.iter().filter_map(|a| EntryPath::parse(a).ok()).collect();
            let both = set_aliases(&drafted, &list).unwrap();
            let (back, diags) = model::Header::parse(&both).unwrap();
            prop_assert!(diags.is_empty());
            prop_assert_eq!(back.draft, Some(true));
            let fields = back.site_fields().0;
            prop_assert_eq!(fields.aliases.is_empty(), list.is_empty());
            prop_assert_eq!(set_draft(&set_aliases(&both, &[]).unwrap(), false).unwrap(), src);
        }
    }
}
