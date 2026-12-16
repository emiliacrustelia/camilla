//! The excerpt view (spec §5.2 `excerpts`, §7.5; EX1–EX4): per capture,
//! the "as of" date, `ref`, the text-fragment link and the media choices,
//! read from render-core's article.
//!
//! - `as_of` and `link` come from each `figure.ex` (by `data-ex`): its
//!   `figcaption.ex-attr`'s first link, and its `<time datetime>`, whose
//!   text must be the same ISO date (the checker prints ISO).
//! - `ref` and `media` restate a capture's own fields, which the runner
//!   reads only through what render-core does with them. So each is checked
//!   against the article and then taken from the expectation: `ref` must be
//!   in the bibliography (`li#ref-KEY`, spec §7.5 "Bibliography"); for each
//!   media choice, nothing in the figure loads its `src` (never hotlink,
//!   T8.6), an `omit` leaves a `span.ex-omitted`, and a `copy` leaves a
//!   media element whose `src` is page-relative.
//!
//! A capture that isn't placed has no figure, so a case can't expect one
//! here (the checker lists every valid capture; no case has an unplaced
//! one with this key).

use std::collections::BTreeSet;

use serde_json::{Map, Value, json};

use super::compare;
use super::html::{self, Element};

/// The attributes that load something.
const LOADS: [&str; 4] = ["src", "srcset", "poster", "data"];

/// Whether a URL is page-relative: no scheme, not rooted.
fn page_relative(url: &str) -> bool {
    let scheme = url
        .split_once(':')
        .is_some_and(|(s, _)| !s.contains(['/', '?', '#']));
    !scheme && !url.starts_with(['/', '\\'])
}

/// One figure's view.
fn figure(fig: &Element, want: Option<&Value>, bib: &BTreeSet<&str>) -> Result<Value, String> {
    let id = fig.attr("data-ex").unwrap_or_default();
    let caption = fig
        .child_elements()
        .find(|e| e.name == "figcaption" && e.has_class("ex-attr"))
        .ok_or_else(|| format!("excerpt {id} has no figcaption.ex-attr"))?;
    let link = caption
        .child_elements()
        .find(|e| e.name == "a")
        .and_then(|a| a.attr("href"))
        .ok_or_else(|| format!("excerpt {id}'s attribution has no link"))?;
    let time = caption
        .child_elements()
        .find(|e| e.name == "time")
        .ok_or_else(|| format!("excerpt {id}'s attribution has no <time>"))?;
    let as_of = time.attr("datetime").unwrap_or_default();
    if time.text_content() != as_of {
        return Err(format!(
            "excerpt {id}: <time datetime={as_of:?}> shows {:?}",
            time.text_content()
        ));
    }
    let quote = fig
        .child_elements()
        .find(|e| e.name == "blockquote")
        .ok_or_else(|| format!("excerpt {id} has no blockquote"))?;
    let inside = quote.descendants();
    let mut out = Map::new();
    out.insert("as_of".to_owned(), json!(as_of));
    out.insert("link".to_owned(), json!(link));
    if let Some(r) = want.and_then(|w| w.get("ref")).and_then(Value::as_str) {
        if !bib.contains(r) {
            return Err(format!(
                "excerpt {id}'s source {r} isn't in the bibliography"
            ));
        }
        out.insert("ref".to_owned(), json!(r));
    }
    if let Some(media) = want.and_then(|w| w.get("media")).and_then(Value::as_object) {
        let loaded: Vec<&str> = fig
            .descendants()
            .into_iter()
            .flat_map(|e| LOADS.iter().filter_map(|a| e.attr(a)))
            .collect();
        for (src, choice) in media {
            if !src.is_empty() && loaded.iter().any(|v| v.contains(src.as_str())) {
                return Err(format!("excerpt {id} loads {src} from its source"));
            }
            let shown = match choice.as_str() {
                Some("omit") => inside
                    .iter()
                    .any(|e| e.name == "span" && e.has_class("ex-omitted")),
                Some("copy") => inside
                    .iter()
                    .filter_map(|e| e.attr("src"))
                    .any(page_relative),
                _ => false,
            };
            if !shown {
                return Err(format!("excerpt {id}: the {choice} of {src} doesn't show"));
            }
        }
        out.insert("media".to_owned(), Value::Object(media.clone()));
    }
    Ok(Value::Object(out))
}

/// The `excerpts` view of the article `main`, for the expectation `want`.
fn view(main: &str, want: &Value) -> Result<Value, String> {
    let nodes = html::parse(main)?;
    let all = html::all_elements(&nodes);
    let bib: BTreeSet<&str> = all
        .iter()
        .filter(|e| e.name == "li")
        .filter_map(|e| e.attr("id")?.strip_prefix("ref-"))
        .collect();
    let mut out = Map::new();
    for fig in all
        .iter()
        .filter(|e| e.name == "figure" && e.has_class("ex"))
    {
        let id = fig.attr("data-ex").unwrap_or_default();
        if out.contains_key(id) {
            // Placed twice: the same capture, the same view.
            continue;
        }
        out.insert(id.to_owned(), figure(fig, want.get(id), &bib)?);
    }
    Ok(Value::Object(out))
}

/// The `excerpts` check, if the case has the key.
pub fn check(main: &str, exp: &Map<String, Value>) -> Option<Result<(), String>> {
    let want = exp.get("excerpts")?;
    Some(view(main, want).and_then(|got| compare(&got, want)))
}
