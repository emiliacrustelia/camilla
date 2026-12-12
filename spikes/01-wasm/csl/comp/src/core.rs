//! S14 core: spec §7.4 `references` TOML -> CSL-JSON items -> Hayagriva, shared by the
//! native bench and the wasm32 component. Throwaway spike code (no I/O, no clock).

use hayagriva::archive::{locales, ArchivedStyle};
use hayagriva::citationberg::json::Item;
use hayagriva::citationberg::taxonomy::Locator;
use hayagriva::citationberg::{IndependentStyle, Style};
use hayagriva::{
    BibliographyDriver, BibliographyRequest, BufWriteFormat, CitationItem, CitationRequest,
    ElemChild, ElemChildren, ElemMeta, LocatorPayload, SpecificLocator,
};
use std::collections::BTreeMap;

/// Map the `references` part to CSL-JSON items (spec §7.4): each top-level table is one
/// item, its key becomes `id`, fields deserialize one for one into `citationberg::json::Item`.
pub fn parse_refs(text: &str) -> Result<Vec<Item>, String> {
    let table: toml::Table = toml::from_str(text).map_err(|e| format!("E-REF-SYNTAX: {e}"))?;
    let mut items = Vec::new();
    for (key, value) in table {
        let toml::Value::Table(mut t) = value else {
            return Err(format!("E-REF-SYNTAX: [{key}] is not a table"));
        };
        if !t.contains_key("type") {
            return Err(format!("E-REF-SYNTAX: [{key}] has no type"));
        }
        t.insert("id".into(), toml::Value::String(key.clone()));
        let item: Item = toml::Value::Table(t).try_into().map_err(|e| format!("E-REF-SYNTAX: [{key}]: {e}"))?;
        items.push(item);
    }
    Ok(items)
}

/// Spec §7.3 locators are plain text ("p. 45", "pp. 33–35", "chap. 2"). CSL wants a
/// locator type plus a value; this prototype maps common labels (PROPOSAL in S14).
pub fn locator(text: &str) -> Option<SpecificLocator<'_>> {
    if text.is_empty() {
        return None;
    }
    const LABELS: &[(&str, Locator)] = &[
        ("pp. ", Locator::Page), ("p. ", Locator::Page), ("chap. ", Locator::Chapter),
        ("sec. ", Locator::Section), ("§ ", Locator::Section), ("para. ", Locator::Paragraph),
        ("fig. ", Locator::Figure), ("vol. ", Locator::Volume), ("ll. ", Locator::Line),
        ("l. ", Locator::Line),
    ];
    for (label, loc) in LABELS {
        if let Some(rest) = text.strip_prefix(label) {
            return Some(SpecificLocator(*loc, LocatorPayload::Str(rest)));
        }
    }
    Some(SpecificLocator(Locator::Page, LocatorPayload::Str(text)))
}

pub fn style(name: &str) -> Result<IndependentStyle, String> {
    // `fixed-styles`: name the two site styles (B4) as constants, so the linker can drop
    // the other ~90 archived styles. Default: look any archived style up by name.
    #[cfg(feature = "fixed-styles")]
    let archived = match name {
        "apa" => ArchivedStyle::AmericanPsychologicalAssociation,
        "chicago-notes" => ArchivedStyle::ChicagoNotes,
        _ => return Err(format!("style {name} not built in")),
    };
    #[cfg(not(feature = "fixed-styles"))]
    let archived = ArchivedStyle::by_name(name).ok_or(format!("no archived style {name}"))?;
    match archived.get() {
        Style::Independent(s) => Ok(s),
        Style::Dependent(_) => Err(format!("{name} is a dependent style")),
    }
}

/// One rendered citation cluster.
#[derive(Debug)]
pub struct Cluster {
    /// The whole cluster as HTML, as CSL formats it.
    pub html: String,
    /// The same output with each member's own part split out: (input index, HTML), in
    /// rendered order, found through `ElemMeta::Entry(i)`. Text outside the members
    /// (parentheses, delimiters) is in `glue`.
    pub members: Vec<(usize, String)>,
    pub glue: Vec<String>,
}

#[derive(Debug)]
pub struct Output {
    pub clusters: Vec<Cluster>,
    pub bibliography: Vec<(String, String)>,
}

fn html(c: &ElemChildren) -> String {
    let mut s = String::new();
    // Writing to a String can't fail.
    let _ = c.write_buf(&mut s, BufWriteFormat::Html);
    s
}

fn split(children: &[ElemChild], members: &mut Vec<(usize, String)>, glue: &mut Vec<String>) {
    for ch in children {
        match ch {
            ElemChild::Elem(e) if matches!(e.meta, Some(ElemMeta::Entry(_))) => {
                let Some(ElemMeta::Entry(i)) = e.meta else { continue };
                members.push((i, html(&e.children)));
            }
            ElemChild::Elem(e) => split(&e.children.0, members, glue),
            other => glue.push(html(&ElemChildren(vec![other.clone()]))),
        }
    }
}

/// Render clusters (each a list of (key, locator)) and the bibliography.
/// `notes`: give cluster k note number k+1 (Chicago notes, spec §7.3 b-numbers).
pub fn render(style_name: &str, refs: &[Item], clusters: &[Vec<(&str, &str)>], notes: bool)
    -> Result<Output, String> {
    let st = style(style_name)?;
    let locs = locales();
    let by_key: BTreeMap<String, &Item> = refs.iter()
        .filter_map(|i| i.id().map(|k| (k.into_owned(), i))).collect();
    let mut driver = BibliographyDriver::new();
    for (n, cl) in clusters.iter().enumerate() {
        let mut items = Vec::new();
        for (key, loc) in cl {
            let entry = by_key.get(*key).ok_or(format!("E-REF-MISSING: {key}"))?;
            items.push(CitationItem::with_locator(*entry, locator(loc)));
        }
        driver.citation(CitationRequest::new(items, &st, None, &locs, notes.then_some(n + 1)));
    }
    // Every item appears in the bibliography (spec §7.4): cite the uncited ones hidden.
    let hidden: Vec<_> = refs.iter().map(|e| CitationItem::new(e, None, None, true, None)).collect();
    driver.citation(CitationRequest::new(hidden, &st, None, &locs, None));
    let rendered = driver.finish(BibliographyRequest::new(&st, None, &locs));
    let mut out = Output { clusters: vec![], bibliography: vec![] };
    for c in rendered.citations.iter().take(clusters.len()) {
        let (mut members, mut glue) = (vec![], vec![]);
        split(&c.citation.0, &mut members, &mut glue);
        out.clusters.push(Cluster { html: html(&c.citation), members, glue });
    }
    if let Some(b) = rendered.bibliography {
        for item in b.items {
            let mut s = String::new();
            if let Some(f) = &item.first_field {
                s.push_str(&html(&ElemChildren(vec![f.clone()])));
                s.push(' ');
            }
            s.push_str(&html(&item.content));
            out.bibliography.push((item.key, s));
        }
    }
    Ok(out)
}
