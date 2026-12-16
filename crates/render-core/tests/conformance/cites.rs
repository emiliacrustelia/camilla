//! The citation views (spec §5.2 `derived_views`, §5.8; B4–B6, N-CITE,
//! N-CITE-GROUP): `cites`, `citation_list`, `bibliography` and
//! `cite_groups`, compared structurally (keys, locators, b-numbers, note
//! forms, order), never as CSL strings: the reference checker formats
//! citations with stand-ins for Hayagriva's output.
//!
//! - `cites`, `citation_list` and `cite_groups` come from the model's
//!   derived `citations` (`docs/dev/entry-model.md`), since APA markup
//!   carries no b-numbers and a Chicago group shows no segment without
//!   annotations. Each is cross-checked against the article where the
//!   markup shows it: `cite-ref-N` in body order with its b-number or key,
//!   the Chicago list's items and back links, the groups the HTML views
//!   find.
//! - `bibliography` comes from the article: the keys of `li#ref-KEY`, in
//!   order.

use serde_json::{Map, Value, json};

use super::compare;
use super::model::Flat;
use super::views::Views;

/// The model's derived citations, read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModelCites {
    /// Each citation's b-number, in body order.
    pub cites: Vec<String>,
    /// Each b-number: b, key, locator, form.
    pub list: Vec<[String; 4]>,
    /// Groups: first and last citation index.
    pub groups: Vec<(usize, usize)>,
}

fn string(v: &Value, key: &str) -> Result<String, String> {
    v.get(key)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| format!("citations: no string {key:?} in {v}"))
}

/// Reads the model's `citations` (absent: none).
pub fn read(model_citations: Option<&Value>) -> Result<ModelCites, String> {
    let Some(c) = model_citations else {
        return Ok(ModelCites::default());
    };
    let list = |key: &str| {
        c.get(key)
            .and_then(Value::as_array)
            .cloned()
            .ok_or_else(|| format!("citations: no list {key:?} in {c}"))
    };
    let cites = list("cites")?
        .iter()
        .map(|b| {
            b.as_str()
                .map(str::to_owned)
                .ok_or("citations: a b-number isn't a string")
        })
        .collect::<Result<_, _>>()?;
    let notes = list("list")?
        .iter()
        .map(|n| {
            Ok([
                string(n, "b")?,
                string(n, "key")?,
                string(n, "locator")?,
                string(n, "form")?,
            ])
        })
        .collect::<Result<_, String>>()?;
    let groups = list("groups")?
        .iter()
        .map(|g| {
            let n = |i: usize| {
                g.get(i)
                    .and_then(Value::as_u64)
                    .and_then(|x| usize::try_from(x).ok())
            };
            n(0).zip(n(1))
                .ok_or_else(|| format!("citations: bad group {g}"))
        })
        .collect::<Result<_, String>>()?;
    Ok(ModelCites {
        cites,
        list: notes,
        groups,
    })
}

/// The value of attribute `name` in the tag text `tag`.
fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let pat = format!(" {name}=\"");
    let start = tag.find(&pat)? + pat.len();
    let rest = tag.get(start..)?;
    rest.find('"').and_then(|end| rest.get(..end))
}

/// The opening tags in `html` that start with `prefix`, in order.
fn tags<'a>(html: &'a str, prefix: &str) -> Vec<&'a str> {
    html.match_indices(prefix)
        .filter_map(|(i, _)| {
            let rest = html.get(i..)?;
            rest.find('>').and_then(|end| rest.get(..end))
        })
        .collect()
}

/// The citation markers, `(N, data-cite, data-cite-ref)`, sorted by N.
fn markers(html: &str) -> Result<Vec<(usize, String, String)>, String> {
    let mut out = Vec::new();
    for tag in tags(html, "<a class=\"cite\"") {
        let n = attr(tag, "id")
            .and_then(|id| id.strip_prefix("cite-ref-"))
            .and_then(|n| n.parse::<usize>().ok())
            .ok_or_else(|| format!("a citation marker without cite-ref-N: {tag}"))?;
        out.push((
            n,
            attr(tag, "data-cite").unwrap_or_default().to_owned(),
            attr(tag, "data-cite-ref").unwrap_or_default().to_owned(),
        ));
    }
    out.sort();
    Ok(out)
}

/// `cites`: the model's b-numbers; the markers count `cite-ref-1…N` in
/// body order, with the b-number (Chicago) or key (APA) of that citation.
fn cites(html: &str, flat: &Flat, mc: &ModelCites, apa: bool) -> Result<Value, String> {
    let keys: Vec<&str> = flat.info.cites.iter().map(|c| c.key.as_str()).collect();
    if keys.len() != mc.cites.len() {
        return Err(format!(
            "the model has {} citations but {} b-numbers",
            keys.len(),
            mc.cites.len()
        ));
    }
    let got = markers(html)?;
    let ns: Vec<usize> = got.iter().map(|m| m.0).collect();
    if ns != (1..=mc.cites.len()).collect::<Vec<_>>() {
        return Err(format!("the markers' cite-ref numbers are {ns:?}"));
    }
    for (k, (_, b, key)) in got.iter().enumerate() {
        let ok = if apa {
            keys.get(k) == Some(&key.as_str()) && b.is_empty()
        } else {
            mc.cites.get(k) == Some(b) && key.is_empty()
        };
        if !ok {
            return Err(format!(
                "marker cite-ref-{} has data-cite {b:?}, data-cite-ref {key:?}",
                k + 1
            ));
        }
    }
    Ok(json!(mc.cites))
}

/// `citation_list`: the model's list; in Chicago the article lists each
/// b-number in order, linking back to its first citation; APA has no list.
fn citation_list(html: &str, mc: &ModelCites, apa: bool) -> Result<Value, String> {
    let items = tags(html, "<li id=\"cite-b");
    let backs = tags(html, "<a class=\"cite-back\"");
    if apa {
        if !items.is_empty() || html.contains("class=\"cite-list\"") {
            return Err("APA has no citation list".to_owned());
        }
    } else {
        let ids: Vec<&str> = items.iter().filter_map(|t| attr(t, "data-cite")).collect();
        let want: Vec<&str> = mc.list.iter().map(|n| n[0].as_str()).collect();
        if ids != want {
            return Err(format!(
                "the citation list holds {ids:?}, the model {want:?}"
            ));
        }
        for (note, back) in mc.list.iter().zip(&backs) {
            let first = mc.cites.iter().position(|b| *b == note[0]).map(|k| k + 1);
            let href = attr(back, "href");
            if href != first.map(|n| format!("#cite-ref-{n}")).as_deref() {
                return Err(format!("{}'s back link is {href:?}", note[0]));
            }
        }
        if backs.len() != mc.list.len() {
            return Err(format!(
                "{} back links for {} b-numbers",
                backs.len(),
                mc.list.len()
            ));
        }
    }
    let mut out = Map::new();
    for [b, key, locator, form] in &mc.list {
        out.insert(b.clone(), json!([key, locator, form]));
    }
    Ok(Value::Object(out))
}

/// `bibliography`: the keys of the article's bibliography, in order; each
/// entry's text has the id `reftext-KEY` (DEC-23).
fn bibliography(html: &str) -> Result<Value, String> {
    let mut keys = Vec::new();
    for tag in tags(html, "<li id=\"ref-") {
        let key = attr(tag, "id")
            .and_then(|id| id.strip_prefix("ref-"))
            .ok_or_else(|| format!("a bibliography item without ref-KEY: {tag}"))?;
        if !html.contains(&format!("{tag}><span id=\"reftext-{key}\">")) {
            return Err(format!("{key}'s text isn't span#reftext-{key}"));
        }
        keys.push(key);
    }
    Ok(json!(keys))
}

/// `cite_groups`: the model's groups as keys; the HTML views must find the
/// same groups where the markup shows them (APA groups always, Chicago
/// groups as annotated segments).
fn cite_groups(views: &Views, flat: &Flat, mc: &ModelCites, apa: bool) -> Result<Value, String> {
    let groups: Vec<Vec<String>> = mc
        .groups
        .iter()
        .map(|&(first, last)| {
            flat.info
                .cites
                .get(first..=last)
                .map(|cs| cs.iter().map(|c| c.key.clone()).collect())
                .unwrap_or_default()
        })
        .collect();
    let visible = apa || !flat.ann_ids().is_empty();
    let want_seen: &[Vec<String>] = if visible { &groups } else { &[] };
    if views.cite_groups != want_seen {
        return Err(format!(
            "the HTML shows the groups {:?}, the model {groups:?}",
            views.cite_groups
        ));
    }
    Ok(json!(groups))
}

/// The citation checks for the keys the case has.
pub fn check(
    html: &str,
    views: &Views,
    flat: &Flat,
    model_citations: Option<&Value>,
    style: &str,
    exp: &Map<String, Value>,
) -> Vec<(&'static str, Result<(), String>)> {
    let apa = style == "apa";
    let mc = read(model_citations);
    let mut out = Vec::new();
    let mut push = |key: &'static str, got: Result<Value, String>| {
        if let Some(want) = exp.get(key) {
            out.push((key, got.and_then(|g| compare(&g, want))));
        }
    };
    let with = |f: &dyn Fn(&ModelCites) -> Result<Value, String>| mc.clone().and_then(|m| f(&m));
    push("cites", with(&|m| cites(html, flat, m, apa)));
    push("citation_list", with(&|m| citation_list(html, m, apa)));
    push("bibliography", bibliography(html));
    push("cite_groups", with(&|m| cite_groups(views, flat, m, apa)));
    out
}
