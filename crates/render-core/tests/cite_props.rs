//! Properties of the citation engine (B4; DEC-16; plan D4; never panic on
//! author input, rust.md): any `refs` value or `references` part, valid or
//! not, with any extra fields of any type, and any clusters of its keys
//! format in both styles without a panic, the same way twice (phase 10
//! security review: every field, and the TOML path).

use model::CitationStyle;
use proptest::prelude::*;
use render_core::cite::{Cite, References, engine};
use serde_json::{Value, json};

const TYPES: [&str; 12] = [
    "book",
    "article-journal",
    "webpage",
    "chapter",
    "thesis",
    "report",
    "paper-conference",
    "post-weblog",
    "motion_picture",
    "legal_case",
    "manuscript",
    "dataset",
];

/// Fields the item strategy doesn't set itself, given any value.
const EXTRA: [&str; 18] = [
    "volume",
    "issue",
    "edition",
    "number",
    "editor",
    "translator",
    "original-date",
    "event-date",
    "season",
    "language",
    "note",
    "publisher",
    "publisher-place",
    "collection-title",
    "number-of-pages",
    "chapter-number",
    "DOI",
    "ISBN",
];

fn text() -> impl Strategy<Value = String> {
    prop_oneof![
        "[A-Za-z .,&<>\"'-]{0,12}",
        any::<String>().prop_map(|s| s.chars().take(12).collect()),
    ]
}

fn name() -> impl Strategy<Value = Value> {
    prop_oneof![
        (text(), text()).prop_map(|(f, g)| json!({"family": f, "given": g})),
        text().prop_map(|l| json!({"literal": l})),
        Just(json!({})),
    ]
}

fn date() -> impl Strategy<Value = Value> {
    prop_oneof![
        prop::collection::vec(-3000i64..3000, 0..4).prop_map(|p| json!({"date-parts": [p]})),
        (1900i64..2100, 0i64..14, 0i64..33)
            .prop_map(|(y, m, d)| json!({"date-parts": [[y, m, d]]})),
        "[0-9~?/ a-zA-Z-]{0,12}".prop_map(|r| json!({"raw": r})),
        text().prop_map(|l| json!({"literal": l})),
        Just(json!({"date-parts": [[2020], [2021]]})),
        any::<bool>().prop_map(|c| json!({"date-parts": [[2020]], "circa": c})),
        text().prop_map(|c| json!({"date-parts": [[2020]], "circa": c})),
        (text(), -1i64..30).prop_map(|(t, n)| json!({"date-parts": [[2020]], "season": [t, n]})),
    ]
}

/// Any value, of any type the field may not expect.
fn any_value() -> impl Strategy<Value = Value> {
    prop_oneof![
        text().prop_map(Value::String),
        (-5i64..3000).prop_map(|n| json!(n)),
        any::<bool>().prop_map(Value::Bool),
        Just(Value::Null),
        prop::collection::vec(name(), 0..3).prop_map(Value::Array),
        date(),
        Just(json!([1, "x", {}])),
        Just(json!({"x": [[]]})),
    ]
}

fn item(n: usize) -> impl Strategy<Value = Value> {
    (
        prop::sample::select(TYPES.to_vec()),
        prop::option::of(text()),
        prop::collection::vec(name(), 0..4),
        prop::option::of(date()),
        prop::option::of(date()),
        prop::option::of(text()),
        prop::option::of(prop_oneof![
            text().prop_map(Value::String),
            (-5i64..100).prop_map(|n| json!(n)),
        ]),
        prop::option::of(text()),
        prop::collection::btree_map(prop::sample::select(EXTRA.to_vec()), any_value(), 0..4),
    )
        .prop_map(
            move |(ty, title, authors, issued, accessed, container, page, url, extra)| {
                let mut m = serde_json::Map::new();
                m.insert("id".into(), json!(format!("k{n}")));
                m.insert("type".into(), json!(ty));
                if let Some(t) = title {
                    m.insert("title".into(), json!(t));
                }
                if !authors.is_empty() {
                    m.insert("author".into(), Value::Array(authors));
                }
                if let Some(d) = issued {
                    m.insert("issued".into(), d);
                }
                if let Some(d) = accessed {
                    m.insert("accessed".into(), d);
                }
                if let Some(c) = container {
                    m.insert("container-title".into(), json!(c));
                }
                if let Some(p) = page {
                    m.insert("page".into(), p);
                }
                if let Some(u) = url {
                    m.insert("URL".into(), json!(u));
                }
                m.extend(extra.into_iter().map(|(k, v)| (k.to_owned(), v)));
                Value::Object(m)
            },
        )
}

fn refs_and_clusters() -> impl Strategy<Value = (Value, Vec<Vec<(usize, String)>>)> {
    (1usize..6).prop_flat_map(|n| {
        let items: Vec<_> = (0..n).map(item).collect();
        let locator = prop_oneof![
            Just(String::new()),
            "(p\\. |pp\\. |chap\\. |§ |l\\. |vol\\. )?[0-9a-z–-]{0,6}",
            text(),
        ];
        let clusters = prop::collection::vec(prop::collection::vec((0..n, locator), 1..4), 0..5);
        (items, clusters).prop_map(|(items, clusters)| (Value::Array(items), clusters))
    })
}

/// A JSON value as TOML (strings, numbers, booleans, arrays and inline
/// tables), or `None` for one TOML can't write (it holds a null).
fn toml_value(v: &Value) -> Option<String> {
    let quoted = |s: &str| {
        Value::String(s.to_owned())
            .to_string()
            .replace('\u{7f}', "\\u007F")
    };
    Some(match v {
        Value::Null => return None,
        Value::String(s) => quoted(s),
        Value::Bool(_) | Value::Number(_) => v.to_string(),
        Value::Array(a) => format!(
            "[{}]",
            a.iter()
                .map(toml_value)
                .collect::<Option<Vec<_>>>()?
                .join(", ")
        ),
        Value::Object(o) => format!(
            "{{{}}}",
            o.iter()
                .map(|(k, v)| Some(format!("{} = {}", quoted(k), toml_value(v)?)))
                .collect::<Option<Vec<_>>>()?
                .join(", ")
        ),
    })
}

/// The items as a `references` part: one table per item, keyed by its
/// `id`, fields TOML can't write left out.
fn references_part(items: &Value) -> String {
    let mut out = String::new();
    for item in items.as_array().into_iter().flatten() {
        let Some(m) = item.as_object() else { continue };
        let Some(id) = m.get("id").and_then(Value::as_str) else {
            continue;
        };
        out.push_str(&format!("[{id}]\n"));
        for (k, v) in m.iter().filter(|(k, _)| *k != "id") {
            if let Some(v) = toml_value(v) {
                out.push_str(&format!("{} = {v}\n", Value::String(k.clone())));
            }
        }
        out.push('\n');
    }
    out
}

/// Formats `clusters` (of the keys `refs` holds) in both styles: no panic,
/// the same output twice, one cluster per request, every item in the
/// bibliography, members that join to the cluster, no `style`.
fn formats(refs: &References, clusters: &[Vec<(usize, String)>]) -> Result<(), TestCaseError> {
    let keys: Vec<Vec<(String, String)>> = clusters
        .iter()
        .map(|c| {
            c.iter()
                .map(|(i, l)| (format!("k{i}"), l.clone()))
                .filter(|(k, _)| refs.get(k).is_some())
                .collect()
        })
        .filter(|c: &Vec<(String, String)>| !c.is_empty())
        .collect();
    let requests: Vec<Vec<Cite<'_>>> = keys
        .iter()
        .map(|c| c.iter().map(|(k, l)| Cite { key: k, locator: l }).collect())
        .collect();
    for style in [CitationStyle::Apa, CitationStyle::Chicago] {
        let a = engine().format(style, refs, &requests);
        let b = engine().format(style, refs, &requests);
        prop_assert_eq!(&a, &b);
        let out = a.map_err(|d| TestCaseError::fail(format!("{d:?}")))?;
        prop_assert_eq!(out.clusters.len(), requests.len());
        prop_assert_eq!(out.bibliography.len(), refs.len());
        for c in &out.clusters {
            let joined: String =
                c.pieces
                    .iter()
                    .map(|p| match p {
                        render_core::cite::Piece::Glue(s)
                        | render_core::cite::Piece::Member(_, s) => s.as_str(),
                    })
                    .collect();
            prop_assert_eq!(&joined, &c.html);
            prop_assert!(!c.html.contains("style="));
        }
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, ..ProptestConfig::default() })]

    /// B4, plan D4: no panic on any item, and the same output twice.
    #[test]
    fn b4_any_refs_format_without_panic((items, clusters) in refs_and_clusters()) {
        let (refs, _) = References::from_json(&items.to_string());
        formats(&refs, &clusters)?;
    }

    /// B1, B4: the same through a `references` part (TOML).
    #[test]
    fn b4_any_references_part_formats_without_panic((items, clusters) in refs_and_clusters()) {
        let part = references_part(&items);
        let (refs, _) = References::from_toml(&part);
        formats(&refs, &clusters)?;
    }
}

const ENTRY_REFS: &str = "[smith2020]\ntype = \"book\"\ntitle = \"Margins\"\n\
                          author = [{family = \"Smith\", given = \"Jane\"}]\n\
                          issued = {date-parts = [[2020]]}\n\n\
                          [doe2021]\ntype = \"article-journal\"\ntitle = \"Notes\"\n\
                          author = [{family = \"Doe\", given = \"John\"}]\n\
                          issued = {date-parts = [[2021]]}\n\n\
                          [essay2025]\ntype = \"webpage\"\ntitle = \"Thinking\"\n\
                          author = [{family = \"Rivera\", given = \"Ana\"}]\n\
                          issued = {date-parts = [[2025]]}\n";

const TOKENS: [&str; 9] = [
    "![](cite:smith2020)",
    "![p. 4](cite:doe2021)",
    "![](cite:essay2025)",
    " ",
    "\n",
    ", ",
    "word",
    "*em ![](cite:doe2021)*",
    "\n\n",
];

/// The `ann-seg` spans' attributes, in order: the segments and their
/// focus sets as the page shows them.
fn segment_attrs(html: &str) -> Vec<&str> {
    html.match_indices("<span class=\"ann-seg\"")
        .filter_map(|(i, _)| {
            let rest = html.get(i..)?;
            rest.find('>').and_then(|end| rest.get(..end))
        })
        .collect()
}

fn entry(tokens: &[usize], a: (usize, usize), b: (usize, usize)) -> String {
    let mut body = String::from("Start ");
    for (k, &t) in tokens.iter().enumerate() {
        for (id, (s, e)) in [("a", a), ("b", b)] {
            if k == e {
                body.push_str(&format!("[]{{ann-end={id}}}"));
            }
            if k == s {
                body.push_str(&format!("[]{{ann-start={id}}}"));
            }
        }
        body.push_str(TOKENS.get(t).copied().unwrap_or(" "));
    }
    for (id, (_, e)) in [("a", a), ("b", b)] {
        if e == tokens.len() {
            body.push_str(&format!("[]{{ann-end={id}}}"));
        }
    }
    body.push_str(".\n");
    format!(
        "+++\nformat = \"blog-entry/1\"\n+++\n::: title\nT\n:::\n::: body\n{body}:::\n\
         ::: notes\n[^a]: A.\n[^b]: B.\n:::\n::: references\n{ENTRY_REFS}:::\n"
    )
}

fn span(n: usize) -> impl Strategy<Value = (usize, usize)> {
    (0..n).prop_flat_map(move |s| (Just(s), s + 1..=n))
}

fn body() -> impl Strategy<Value = (Vec<usize>, (usize, usize), (usize, usize))> {
    prop::collection::vec(0..TOKENS.len(), 2..10).prop_flat_map(|t| {
        let n = t.len();
        (Just(t), span(n), span(n))
    })
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, ..ProptestConfig::default() })]

    /// N-CITE-GROUP, DEC-15: segments and focus sets are the same in APA
    /// and Chicago; only the markup inside a group differs.
    #[test]
    fn n_cite_group_segments_same_in_both_styles((tokens, a, b) in body()) {
        let src = entry(&tokens, a, b);
        let apa = render_core::editor::preview(&src, CitationStyle::Apa);
        let chicago = render_core::editor::preview(&src, CitationStyle::Chicago);
        match (apa, chicago) {
            (Ok(apa), Ok(chicago)) => {
                let apa = apa.page.map(|p| p.main).unwrap_or_default();
                let chicago = chicago.page.map(|p| p.main).unwrap_or_default();
                prop_assert!(!segment_attrs(&apa).is_empty());
                prop_assert_eq!(segment_attrs(&apa), segment_attrs(&chicago), "{}", src);
                prop_assert_eq!(
                    apa.matches("class=\"cite\"").count(),
                    chicago.matches("class=\"cite\"").count()
                );
            }
            (Err(x), Err(y)) => {
                let codes = |d: &[model::Diagnostic]| d.iter().map(|d| d.code.clone()).collect::<Vec<_>>();
                prop_assert_eq!(codes(&x), codes(&y));
            }
            (x, y) => prop_assert!(false, "{}: {:?} vs {:?}", src, x.err(), y.err()),
        }
    }
}
