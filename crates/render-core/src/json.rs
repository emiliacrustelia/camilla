//! The header and the site config as JSON (WIT `site.header`, `site.config`;
//! A2, A7, spec §7.6; DEC-20 D7, D10), and JSON comparison for queries.
//!
//! - TOML dates become strings: the well-known `date` and `updated` in RFC
//!   3339 form (`2026-12-10`, `2026-12-10T07:32:00Z`; seconds always
//!   written; a local date-time has no offset); other dates in TOML's own
//!   rendering.
//! - Non-finite floats become the strings `"nan"`, `"inf"` and `"-inf"`
//!   (JSON has no such numbers; DEC-20 D7 accepts them in `part`).
//! - Object keys are sorted (serde_json's map is ordered), so the output is
//!   deterministic.

use std::cmp::Ordering;
use std::fmt;

use model::site_config::CitationStyle;
use model::{Header, HeaderDate, PartNumber, SiteConfig};
use serde::Deserialize;
use serde::de::{self, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Number, Value};

/// A JSON value built from any serde data source, keeping non-finite floats
/// as strings (serde_json's own `Value` turns them into `null`).
struct Json(Value);

fn float(f: f64) -> Value {
    if f.is_nan() {
        Value::String("nan".to_owned())
    } else if f.is_infinite() {
        Value::String(if f > 0.0 { "inf" } else { "-inf" }.to_owned())
    } else {
        Number::from_f64(f).map_or(Value::Null, Value::Number)
    }
}

impl<'de> Deserialize<'de> for Json {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_any(JsonVisitor)
    }
}

struct JsonVisitor;

impl<'de> Visitor<'de> for JsonVisitor {
    type Value = Json;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("any TOML value")
    }

    fn visit_bool<E: de::Error>(self, v: bool) -> Result<Json, E> {
        Ok(Json(Value::Bool(v)))
    }

    fn visit_i64<E: de::Error>(self, v: i64) -> Result<Json, E> {
        Ok(Json(Value::Number(v.into())))
    }

    fn visit_u64<E: de::Error>(self, v: u64) -> Result<Json, E> {
        Ok(Json(Value::Number(v.into())))
    }

    fn visit_f64<E: de::Error>(self, v: f64) -> Result<Json, E> {
        Ok(Json(float(v)))
    }

    fn visit_str<E: de::Error>(self, v: &str) -> Result<Json, E> {
        Ok(Json(Value::String(v.to_owned())))
    }

    fn visit_string<E: de::Error>(self, v: String) -> Result<Json, E> {
        Ok(Json(Value::String(v)))
    }

    fn visit_unit<E: de::Error>(self) -> Result<Json, E> {
        Ok(Json(Value::Null))
    }

    fn visit_none<E: de::Error>(self) -> Result<Json, E> {
        Ok(Json(Value::Null))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Json, A::Error> {
        let mut out = Vec::new();
        while let Some(Json(v)) = seq.next_element()? {
            out.push(v);
        }
        Ok(Json(Value::Array(out)))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Json, A::Error> {
        let mut out = Map::new();
        while let Some((k, Json(v))) = map.next_entry::<String, Json>()? {
            out.insert(k, v);
        }
        Ok(Json(Value::Object(out)))
    }
}

/// Converts a TOML value (any serde data source) to JSON; `null` if the
/// source refuses, which a TOML value never does.
fn to_json<'de, D: Deserializer<'de>>(d: D) -> Value {
    Json::deserialize(d).map_or(Value::Null, |j| j.0)
}

/// A header date in RFC 3339 form: `YYYY-MM-DD`, or with a time
/// `YYYY-MM-DDTHH:MM:SS[.fraction][offset]` (seconds always written).
pub fn rfc3339(d: &HeaderDate) -> String {
    let mut s = d.date().to_string();
    if let Some(t) = d.time() {
        s.push_str(&format!(
            "T{:02}:{:02}:{:02}",
            t.hour,
            t.minute,
            t.second.unwrap_or(0)
        ));
        if let Some(ns) = t.nanosecond {
            let frac = format!("{ns:09}");
            let frac = frac.trim_end_matches('0');
            if !frac.is_empty() {
                s.push('.');
                s.push_str(frac);
            }
        }
        if let Some(offset) = d.offset() {
            s.push_str(&offset.to_string());
        }
    }
    s
}

/// The `part` value as JSON.
pub fn part_json(part: PartNumber) -> Value {
    match part {
        PartNumber::Integer(i) => Value::Number(i.into()),
        PartNumber::Float(f) => float(f),
    }
}

/// The whole header as a JSON object (WIT `site.header`, A7): the
/// well-known fields that are set, the free-form keys and the module
/// namespaces.
pub fn header_json(h: &Header) -> Value {
    let mut m = Map::new();
    let mut put = |k: &str, v: Option<Value>| {
        if let Some(v) = v {
            m.insert(k.to_owned(), v);
        }
    };
    let s = |v: &Option<String>| v.clone().map(Value::String);
    put("id", h.id.as_ref().map(|id| Value::String(id.to_string())));
    put("module", s(&h.module));
    put("format", s(&h.format));
    put("date", h.date.as_ref().map(|d| Value::String(rfc3339(d))));
    put(
        "updated",
        h.updated.as_ref().map(|d| Value::String(rfc3339(d))),
    );
    put("draft", h.draft.map(Value::Bool));
    put(
        "tags",
        h.tags
            .as_ref()
            .map(|t| Value::Array(t.iter().cloned().map(Value::String).collect())),
    );
    put("series", s(&h.series));
    put("part", h.part.map(part_json));
    put("description", s(&h.description));
    put("image", s(&h.image));
    put("image_alt", s(&h.image_alt));
    put("lang", s(&h.lang));
    for (k, v) in &h.free {
        m.entry(k.clone()).or_insert_with(|| to_json(v.clone()));
    }
    for (ns, table) in &h.namespaces {
        let mut inner = Map::new();
        for (k, v) in table {
            inner.insert(k.clone(), to_json(v.clone()));
        }
        m.entry(ns.clone()).or_insert(Value::Object(inner));
    }
    Value::Object(m)
}

/// The site config as a JSON object (WIT `site.config`; 01 §5.1, DEC-20
/// D10), with the keys as written in `config.toml`.
pub fn config_json(c: &SiteConfig) -> Value {
    let mut m = Map::new();
    m.insert("url".to_owned(), Value::String(c.url.to_string()));
    m.insert("title".to_owned(), Value::String(c.title.clone()));
    m.insert("lang".to_owned(), Value::String(c.lang.to_string()));
    let style = match c.citation_style {
        CitationStyle::Apa => "apa",
        CitationStyle::Chicago => "chicago",
    };
    m.insert("citation-style".to_owned(), Value::String(style.to_owned()));
    if let Some(img) = &c.default_image {
        m.insert(
            "default-image".to_owned(),
            Value::String(img.as_str().to_owned()),
        );
    }
    let mut slots = Map::new();
    for (k, v) in &c.slots {
        slots.insert(k.clone(), to_json(v.clone()));
    }
    m.insert("slots".to_owned(), Value::Object(slots));
    Value::Object(m)
}

/// Looks up a dotted key (`recipe.serves`) in a header object. A key with a
/// dot that is itself a top-level key is found first.
pub fn lookup<'a>(obj: &'a Value, key: &str) -> Option<&'a Value> {
    if let Some(v) = obj.get(key) {
        return Some(v);
    }
    let mut cur = obj;
    for seg in key.split('.') {
        cur = cur.get(seg)?;
    }
    Some(cur)
}

/// JSON equality for `where_eq`: numbers compare by value (`3` equals
/// `3.0`), everything else structurally.
pub fn json_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => number_cmp(x, y) == Ordering::Equal,
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| json_eq(p, q))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| y.get(k).is_some_and(|w| json_eq(v, w)))
        }
        _ => a == b,
    }
}

fn number_cmp(x: &Number, y: &Number) -> Ordering {
    match (x.as_i64(), y.as_i64()) {
        (Some(p), Some(q)) => p.cmp(&q),
        _ => match (x.as_u64(), y.as_u64()) {
            (Some(p), Some(q)) => p.cmp(&q),
            _ => {
                let p = x.as_f64().unwrap_or(f64::NAN);
                let q = y.as_f64().unwrap_or(f64::NAN);
                p.total_cmp(&q)
            }
        },
    }
}

fn type_rank(v: &Value) -> u8 {
    match v {
        Value::Null => 0,
        Value::Bool(_) => 1,
        Value::Number(_) => 2,
        Value::String(_) => 3,
        Value::Array(_) => 4,
        Value::Object(_) => 5,
    }
}

/// A total order on JSON values for `order_by`: by type (null, booleans,
/// numbers, strings, arrays, objects), then by value; strings by bytes, so
/// RFC 3339 dates in one form sort by time.
pub fn json_cmp(a: &Value, b: &Value) -> Ordering {
    match (a, b) {
        (Value::Bool(x), Value::Bool(y)) => x.cmp(y),
        (Value::Number(x), Value::Number(y)) => number_cmp(x, y),
        (Value::String(x), Value::String(y)) => x.cmp(y),
        (Value::Array(x), Value::Array(y)) => {
            for (p, q) in x.iter().zip(y) {
                let o = json_cmp(p, q);
                if o != Ordering::Equal {
                    return o;
                }
            }
            x.len().cmp(&y.len())
        }
        (Value::Object(x), Value::Object(y)) => {
            for ((kp, vp), (kq, vq)) in x.iter().zip(y) {
                let o = kp.cmp(kq).then_with(|| json_cmp(vp, vq));
                if o != Ordering::Equal {
                    return o;
                }
            }
            x.len().cmp(&y.len())
        }
        _ => type_rank(a).cmp(&type_rank(b)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a7_header_json_types() {
        let src = "id = \"e1\"\ndate = 2026-12-10\nupdated = 2026-12-11T07:32Z\n\
                   part = nan\ntags = [\"a\"]\nx = inf\nwhen = 1979-05-27\n\
                   [recipe]\nserves = 4\nratio = -inf\n";
        let (h, d) = Header::parse(src).unwrap();
        assert!(d.is_empty());
        let j = header_json(&h);
        assert_eq!(j["id"], "e1");
        assert_eq!(j["date"], "2026-12-10");
        assert_eq!(j["updated"], "2026-12-11T07:32:00Z");
        assert_eq!(j["part"], "nan");
        assert_eq!(j["x"], "inf");
        assert_eq!(j["when"], "1979-05-27");
        assert_eq!(j["recipe"]["serves"], 4);
        assert_eq!(j["recipe"]["ratio"], "-inf");
        assert_eq!(j["tags"][0], "a");
    }

    #[test]
    fn a2_where_eq_numbers_by_value() {
        let a: Value = serde_json::from_str("3").unwrap();
        let b: Value = serde_json::from_str("3.0").unwrap();
        assert!(json_eq(&a, &b));
        assert_eq!(json_cmp(&a, &b), Ordering::Equal);
    }
}
