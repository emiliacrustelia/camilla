//! Site queries (WIT `site.find` and the `query` record; A2).
//!
//! Filters, all of which must hold:
//! - `modules`: the header's `module` id equals one of them exactly; the
//!   `@major` is ignored on both sides (`core.blog` matches `core.blog@1`);
//! - `path_prefix`: whole leading path segments (`blog` matches `blog` and
//!   `blog/x`, not `blogs/x`; an empty prefix matches everything);
//! - `tags_all`: the entry has every one of these tags;
//! - `series`: the header's `series` equals it;
//! - `where_eq`: the header value at the key (dotted keys reach namespace
//!   tables: `recipe.serves`) equals the JSON value; numbers compare by
//!   value; a value that isn't JSON matches nothing.
//!
//! Order: `order_by` header keys, ascending, or descending with a leading
//! `-`; a missing value sorts last in either direction; values compare as
//! JSON (by type, then value); ties, and an empty `order_by`, by path. Then
//! `limit`, and never more than [`MAX_QUERY_RESULTS`] (module-host input
//! cap, 04 M9). The result is deterministic.

use std::cmp::Ordering;

use serde_json::Value;

use crate::index::{IndexedEntry, SiteIndex};
use crate::json::{json_cmp, json_eq, lookup};
use crate::{EntrySummary, Query};

/// The most results one query returns (.claude/rules/module-host-wasm.md,
/// "Input caps").
pub const MAX_QUERY_RESULTS: usize = 5000;

fn module_id(m: &str) -> &str {
    m.split_once('@').map_or(m, |(id, _)| id)
}

fn path_matches(path: &str, prefix: &str) -> bool {
    let prefix = prefix.trim_matches('/');
    if prefix.is_empty() {
        return true;
    }
    let mut segs = path.split('/');
    prefix.split('/').all(|p| segs.next() == Some(p))
}

fn matches(e: &IndexedEntry, q: &Query, where_eq: &[(&str, Option<Value>)]) -> bool {
    let Some(h) = e.header.as_ref() else {
        return false;
    };
    if !q.modules.is_empty() {
        let Some(m) = h.module.as_deref() else {
            return false;
        };
        if !q.modules.iter().any(|want| module_id(want) == module_id(m)) {
            return false;
        }
    }
    if let Some(prefix) = &q.path_prefix
        && !path_matches(e.path.as_str(), prefix)
    {
        return false;
    }
    let tags = h.tags.as_deref().unwrap_or_default();
    if !q.tags_all.iter().all(|t| tags.contains(t)) {
        return false;
    }
    if let Some(series) = &q.series
        && h.series.as_ref() != Some(series)
    {
        return false;
    }
    let Some(obj) = e.header_json.as_ref() else {
        return false;
    };
    where_eq
        .iter()
        .all(|(key, want)| match (want, lookup(obj, key)) {
            (Some(w), Some(v)) => json_eq(v, w),
            _ => false,
        })
}

fn compare(a: &IndexedEntry, b: &IndexedEntry, order_by: &[String]) -> Ordering {
    for key in order_by {
        let (desc, key) = match key.strip_prefix('-') {
            Some(k) => (true, k),
            None => (false, key.as_str()),
        };
        let va = a.header_json.as_ref().and_then(|o| lookup(o, key));
        let vb = b.header_json.as_ref().and_then(|o| lookup(o, key));
        let o = match (va, vb) {
            (Some(x), Some(y)) => {
                let o = json_cmp(x, y);
                if desc { o.reverse() } else { o }
            }
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        };
        if o != Ordering::Equal {
            return o;
        }
    }
    a.path.as_str().cmp(b.path.as_str())
}

/// Runs a query against the index (in its profile's view); URLs are
/// relative to the page at logical path `page`.
pub(crate) fn find(index: &SiteIndex, q: &Query, page: &str) -> Vec<EntrySummary> {
    hits(index, q)
        .into_iter()
        .filter_map(|e| e.summary(page))
        .collect()
}

/// The entries a query selects, in its order, `limit` and the cap applied;
/// [`find`] keeps those with an ID.
pub(crate) fn hits<'i>(index: &'i SiteIndex, q: &Query) -> Vec<&'i IndexedEntry> {
    let where_eq: Vec<(&str, Option<Value>)> = q
        .where_eq
        .iter()
        .map(|(k, v)| (k.as_str(), serde_json::from_str::<Value>(v).ok()))
        .collect();
    let mut hits: Vec<&IndexedEntry> = index
        .queryable()
        .filter(|e| matches(e, q, &where_eq))
        .collect();
    hits.sort_by(|a, b| compare(a, b, &q.order_by));
    let limit = q
        .limit
        .map_or(MAX_QUERY_RESULTS, |l| {
            usize::try_from(l).unwrap_or(usize::MAX)
        })
        .min(MAX_QUERY_RESULTS);
    hits.truncate(limit);
    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a2_path_prefix_whole_segments() {
        assert!(path_matches("blog/x", "blog"));
        assert!(path_matches("blog", "blog"));
        assert!(path_matches("blog/x", "blog/"));
        assert!(!path_matches("blogs/x", "blog"));
        assert!(path_matches("anything", ""));
        assert!(!path_matches("", "blog"));
    }

    #[test]
    fn a2_module_id_ignores_major() {
        assert_eq!(module_id("core.blog@1"), "core.blog");
        assert_eq!(module_id("core.blog"), "core.blog");
    }
}
