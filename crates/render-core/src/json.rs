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

use model::site_config::{CitationStyle, ContributionRef, SlotOverrides};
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
    m.insert("slots".to_owned(), slots_json(&c.slots));
    Value::Object(m)
}

/// `[slots]` as written in `config.toml` (A5; phase 12 decision F): `hide`,
/// `move` and `order`, each only when it has something, contributions as
/// `<module-id>/<name>`. Lists keep the author's order; map keys are sorted
/// (serde_json's map is ordered).
fn slots_json(o: &SlotOverrides) -> Value {
    let refs = |list: &[ContributionRef]| {
        Value::Array(list.iter().map(|r| Value::String(r.to_string())).collect())
    };
    let mut slots = Map::new();
    if !o.hide.is_empty() {
        slots.insert("hide".to_owned(), refs(&o.hide));
    }
    if !o.moves.is_empty() {
        let moves = o
            .moves
            .iter()
            .map(|(r, to)| (r.to_string(), Value::String(to.clone())))
            .collect();
        slots.insert("move".to_owned(), Value::Object(moves));
    }
    if !o.order.is_empty() {
        let order = o
            .order
            .iter()
            .map(|(slot, list)| (slot.clone(), refs(list)))
            .collect();
        slots.insert("order".to_owned(), Value::Object(order));
    }
    Value::Object(slots)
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
    match (exact(x), exact(y)) {
        (Exact::Int(p), Exact::Int(q)) => p.cmp(&q),
        (Exact::Int(p), Exact::Float(q)) => int_float_cmp(p, q),
        (Exact::Float(p), Exact::Int(q)) => int_float_cmp(q, p).reverse(),
        (Exact::Float(p), Exact::Float(q)) => p.partial_cmp(&q).unwrap_or_else(|| p.total_cmp(&q)),
    }
}

/// A JSON number in a form that compares exactly: every `i64` and `u64`
/// fits an `i128`.
enum Exact {
    Int(i128),
    Float(f64),
}

fn exact(x: &Number) -> Exact {
    if let Some(i) = x.as_i64() {
        Exact::Int(i128::from(i))
    } else if let Some(u) = x.as_u64() {
        Exact::Int(i128::from(u))
    } else {
        Exact::Float(x.as_f64().unwrap_or(f64::NAN))
    }
}

/// Compares an integer with a float exactly, so the order stays transitive
/// when integers and floats mix beyond 2^53 (`sort_by` may panic on an
/// order that isn't total; security review, 04 M9). JSON numbers are
/// finite; a NaN (unreachable) sorts after every integer.
fn int_float_cmp(n: i128, f: f64) -> Ordering {
    /// 2^127: every float below it in magnitude truncates to an `i128` exactly.
    const LIMIT: f64 = 170_141_183_460_469_231_731_687_303_715_884_105_728.0;
    if f.is_nan() || f >= LIMIT {
        return Ordering::Less;
    }
    if f < -LIMIT {
        return Ordering::Greater;
    }
    let t = f.trunc();
    // |t| <= 2^127 and t is integral, so the cast is exact.
    let ti = t as i128;
    n.cmp(&ti).then(if f > t {
        Ordering::Less
    } else if f < t {
        Ordering::Greater
    } else {
        Ordering::Equal
    })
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
    use std::cmp::Ordering;

    fn n(s: &str) -> Value {
        serde_json::from_str(s).unwrap()
    }

    /// Security review finding 2 (04 M9): integers and floats near 2^53.
    #[test]
    fn m9_number_order_is_exact_beyond_2_pow_53() {
        let big = n("9007199254740993");
        let less = n("9007199254740992");
        let float = n("9007199254740992.0");
        assert_eq!(json_cmp(&big, &less), Ordering::Greater);
        assert_eq!(json_cmp(&less, &float), Ordering::Equal);
        assert_eq!(json_cmp(&big, &float), Ordering::Greater);
        assert_eq!(json_cmp(&float, &big), Ordering::Less);
        assert_eq!(json_cmp(&n("0"), &n("-0.0")), Ordering::Equal);
        assert_eq!(json_cmp(&n("-0.0"), &n("0.0")), Ordering::Equal);
        assert_eq!(json_cmp(&n("2"), &n("2.5")), Ordering::Less);
        assert_eq!(json_cmp(&n("-2"), &n("-2.5")), Ordering::Greater);
        assert_eq!(
            json_cmp(&n("18446744073709551615"), &n("1e300")),
            Ordering::Less
        );
        assert_eq!(
            json_cmp(&n("-9223372036854775808"), &n("-1e300")),
            Ordering::Greater
        );
    }

    fn number_strategy() -> impl proptest::strategy::Strategy<Value = Value> {
        use proptest::prelude::*;
        let near = 9_007_199_254_740_992_i64;
        prop_oneof![
            (near - 4..near + 4).prop_map(|i| n(&i.to_string())),
            (-near - 4..-near + 4).prop_map(|i| n(&i.to_string())),
            (near - 4..near + 4).prop_map(|i| n(&format!("{i}.0"))),
            any::<i64>().prop_map(|i| n(&i.to_string())),
            any::<u64>().prop_map(|u| n(&u.to_string())),
            (-1e20f64..1e20f64).prop_map(|f| n(&format!("{f:?}"))),
            (-4i64..4).prop_map(|i| n(&format!("{i}.5"))),
        ]
    }

    proptest::proptest! {
        /// Security review finding 2: the order is total, so `sort_by`
        /// can't panic on mixed numbers (04 M9).
        #[test]
        fn m9_number_order_is_total(
            a in number_strategy(), b in number_strategy(), c in number_strategy()
        ) {
            use Ordering::*;
            proptest::prop_assert_eq!(json_cmp(&a, &b), json_cmp(&b, &a).reverse());
            let le = |x: &Value, y: &Value| json_cmp(x, y) != Greater;
            if le(&a, &b) && le(&b, &c) {
                proptest::prop_assert!(le(&a, &c));
            }
            if json_cmp(&a, &b) == Equal && json_cmp(&b, &c) == Equal {
                proptest::prop_assert_eq!(json_cmp(&a, &c), Equal);
            }
        }
    }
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

    /// A5 (phase 12 decision F): `site.config` gives the typed `[slots]`
    /// as written, lists in the author's order and keys sorted; an empty
    /// table is `{}`.
    #[test]
    fn a5_slots_override_config_json() {
        let base = "url = \"https://example.org/\"\ntitle = \"T\"\nlang = \"en\"\n\
                    citation-style = \"apa\"\n";
        let c = SiteConfig::parse(&format!(
            "{base}[slots]\nhide = [\"t.z/b\", \"t.a/c\"]\n\
             move = {{ \"t.z/b\" = \"footer\", \"t.a/c\" = \"header\" }}\n\
             order = {{ header = [\"t.z/x\", \"t.a/y\"], aside = [\"t.a/y\"] }}\n"
        ))
        .unwrap();
        assert_eq!(
            config_json(&c)["slots"].to_string(),
            "{\"hide\":[\"t.z/b\",\"t.a/c\"],\
             \"move\":{\"t.a/c\":\"header\",\"t.z/b\":\"footer\"},\
             \"order\":{\"aside\":[\"t.a/y\"],\"header\":[\"t.z/x\",\"t.a/y\"]}}"
        );
        let empty = SiteConfig::parse(&format!("{base}[slots]\n")).unwrap();
        assert_eq!(config_json(&empty)["slots"].to_string(), "{}");
    }

    #[test]
    fn a2_where_eq_numbers_by_value() {
        let a: Value = serde_json::from_str("3").unwrap();
        let b: Value = serde_json::from_str("3.0").unwrap();
        assert!(json_eq(&a, &b));
        assert_eq!(json_cmp(&a, &b), Ordering::Equal);
    }
}
