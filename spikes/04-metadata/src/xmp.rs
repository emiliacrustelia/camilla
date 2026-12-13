//! XMP packet scanner and same-length blanker (S12).
//!
//! Sensitive properties are matched by namespace URI and local name, so the
//! prefix a writer chose does not matter. Removal overwrites the property
//! (element or attribute) with spaces: the packet keeps its length, which is
//! what XMP packet padding is for, and stays well-formed XML. That keeps
//! every container offset valid, HEIC `iloc` included.
//!
//! This is a small hand-written tokenizer, enough for XMP as written by
//! exiftool, Adobe and Apple. A real implementation should use a proper XML
//! parser (quick-xml is already in the tree through little_exif).

use std::collections::BTreeMap;
use std::ops::Range;

use crate::{Finding, Kind, Policy};

pub const NS_EXIF: &str = "http://ns.adobe.com/exif/1.0/";
pub const NS_EXIF_EX: &str = "http://cipa.jp/exif/1.0/";
pub const NS_AUX: &str = "http://ns.adobe.com/exif/1.0/aux/";
pub const NS_PHOTOSHOP: &str = "http://ns.adobe.com/photoshop/1.0/";
pub const NS_IPTC_CORE: &str = "http://iptc.org/std/Iptc4xmpCore/1.0/xmlns/";
pub const NS_IPTC_EXT: &str = "http://iptc.org/std/Iptc4xmpExt/2008-02-29/";
pub const NS_DC: &str = "http://purl.org/dc/elements/1.1/";
pub const NS_TIFF: &str = "http://ns.adobe.com/tiff/1.0/";

/// Classifies a property by namespace URI and local name.
pub fn classify(ns: &str, local: &str) -> Option<Kind> {
    let kind = match (ns, local) {
        (NS_EXIF, l) if l.starts_with("GPS") => Kind::Gps,
        (NS_EXIF_EX, "BodySerialNumber" | "LensSerialNumber") => Kind::Serial,
        (NS_EXIF_EX, "CameraOwnerName") => Kind::Owner,
        (NS_AUX, "SerialNumber" | "LensSerialNumber") => Kind::Serial,
        (NS_AUX, "OwnerName") => Kind::Owner,
        (NS_PHOTOSHOP, "City" | "State" | "Country") => Kind::Location,
        (NS_IPTC_CORE, "Location" | "CountryCode") => Kind::Location,
        (NS_IPTC_EXT, "LocationCreated" | "LocationShown") => Kind::Location,
        (NS_IPTC_CORE, "CreatorContactInfo") => Kind::Author,
        (NS_DC, "creator" | "rights") => Kind::Author,
        (NS_TIFF, "Artist" | "Copyright") => Kind::Author,
        // Heuristic for vendor namespaces (drones, phone makers): any
        // latitude or longitude property is treated as location.
        (_, l) if is_coordinate_name(l) => Kind::Gps,
        _ => return None,
    };
    Some(kind)
}

fn is_coordinate_name(local: &str) -> bool {
    let l = local.to_ascii_lowercase();
    l.contains("latitude") || l.contains("longitude")
}

fn prefix_label(ns: &str) -> &'static str {
    match ns {
        NS_EXIF => "XMP-exif",
        NS_EXIF_EX => "XMP-exifEX",
        NS_AUX => "XMP-aux",
        NS_PHOTOSHOP => "XMP-photoshop",
        NS_IPTC_CORE => "XMP-iptcCore",
        NS_IPTC_EXT => "XMP-iptcExt",
        NS_DC => "XMP-dc",
        NS_TIFF => "XMP-tiff",
        _ => "XMP-other",
    }
}

/// An open element: (qname, start, Some((kind, field)) if sensitive).
type Open = (String, usize, Option<(Kind, String)>);

#[derive(Debug)]
struct Hit {
    kind: Kind,
    field: String,
    range: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum XmpError {
    NotUtf8,
    Malformed(&'static str),
}

impl std::fmt::Display for XmpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            XmpError::NotUtf8 => write!(f, "XMP is not UTF-8"),
            XmpError::Malformed(w) => write!(f, "malformed XMP: {w}"),
        }
    }
}

fn namespaces(s: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let mut rest = s;
    while let Some(i) = rest.find("xmlns:") {
        rest = &rest[i + 6..];
        let Some(eq) = rest.find('=') else { break };
        let prefix = rest[..eq].trim().to_string();
        let after = rest[eq + 1..].trim_start();
        let Some(q) = after.chars().next() else { break };
        if q != '"' && q != '\'' {
            continue;
        }
        let Some(end) = after[1..].find(q) else { break };
        map.insert(prefix, after[1..1 + end].to_string());
    }
    map
}

fn split_qname(q: &str) -> (&str, &str) {
    match q.split_once(':') {
        Some((p, l)) => (p, l),
        None => ("", q),
    }
}

fn is_name_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b':' | b'_' | b'-' | b'.') || c >= 0x80
}

/// Walks the packet and records every sensitive element or attribute, with
/// the byte range that removes it.
fn hits(b: &[u8]) -> Result<Vec<Hit>, XmpError> {
    let s = std::str::from_utf8(b).map_err(|_| XmpError::NotUtf8)?;
    let ns = namespaces(s);
    let resolve = |q: &str| -> Option<(Kind, String)> {
        let (p, l) = split_qname(q);
        let uri = ns.get(p)?;
        let kind = classify(uri, l)?;
        Some((kind, format!("{}:{}", prefix_label(uri), l)))
    };

    let mut out = Vec::new();
    // Stack of open elements: (qname, start, Some((kind, field)) if sensitive).
    let mut stack: Vec<Open> = Vec::new();
    let mut i = 0;
    while let Some(off) = s[i..].find('<') {
        let start = i + off;
        let rest = &s[start..];
        if rest.starts_with("<?") {
            i = start + rest.find("?>").ok_or(XmpError::Malformed("PI"))? + 2;
            continue;
        }
        if rest.starts_with("<!--") {
            i = start + rest.find("-->").ok_or(XmpError::Malformed("comment"))? + 3;
            continue;
        }
        if rest.starts_with("<![CDATA[") {
            i = start + rest.find("]]>").ok_or(XmpError::Malformed("CDATA"))? + 3;
            continue;
        }
        if rest.starts_with("<!") {
            i = start + rest.find('>').ok_or(XmpError::Malformed("decl"))? + 1;
            continue;
        }
        let close = rest.starts_with("</");
        let name_start = start + if close { 2 } else { 1 };
        let mut j = name_start;
        while j < b.len() && is_name_byte(b[j]) {
            j += 1;
        }
        let qname = &s[name_start..j];
        if close {
            let end = start + rest.find('>').ok_or(XmpError::Malformed("end tag"))? + 1;
            let (open_q, open_start, sens) =
                stack.pop().ok_or(XmpError::Malformed("unbalanced"))?;
            if open_q != qname {
                return Err(XmpError::Malformed("mismatched end tag"));
            }
            if let Some((kind, field)) = sens {
                out.push(Hit {
                    kind,
                    field,
                    range: open_start..end,
                });
            }
            i = end;
            continue;
        }
        // Start tag: scan attributes up to '>' or '/>'.
        let mut k = j;
        let self_closing;
        loop {
            while k < b.len() && b[k].is_ascii_whitespace() {
                k += 1;
            }
            match b.get(k) {
                Some(b'>') => {
                    self_closing = false;
                    k += 1;
                    break;
                }
                Some(b'/') if b.get(k + 1) == Some(&b'>') => {
                    self_closing = true;
                    k += 2;
                    break;
                }
                Some(_) => {}
                None => return Err(XmpError::Malformed("start tag")),
            }
            // attribute: name = "value"
            let attr_start = k;
            while k < b.len() && is_name_byte(b[k]) {
                k += 1;
            }
            let aname = &s[attr_start..k];
            if aname.is_empty() {
                return Err(XmpError::Malformed("attribute name"));
            }
            while k < b.len() && b[k].is_ascii_whitespace() {
                k += 1;
            }
            if b.get(k) != Some(&b'=') {
                return Err(XmpError::Malformed("attribute ="));
            }
            k += 1;
            while k < b.len() && b[k].is_ascii_whitespace() {
                k += 1;
            }
            let q = *b.get(k).ok_or(XmpError::Malformed("attribute value"))?;
            if q != b'"' && q != b'\'' {
                return Err(XmpError::Malformed("attribute quote"));
            }
            let vend = s[k + 1..]
                .find(q as char)
                .ok_or(XmpError::Malformed("attribute value end"))?;
            k = k + 1 + vend + 1;
            if aname.starts_with("xmlns") {
                continue;
            }
            if let Some((kind, field)) = resolve(aname) {
                out.push(Hit {
                    kind,
                    field,
                    range: attr_start..k,
                });
            }
        }
        let sens = resolve(qname);
        if self_closing {
            if let Some((kind, field)) = sens {
                out.push(Hit {
                    kind,
                    field,
                    range: start..k,
                });
            }
        } else {
            stack.push((qname.to_string(), start, sens));
        }
        i = k;
    }
    if !stack.is_empty() {
        return Err(XmpError::Malformed("unclosed element"));
    }
    // Keep only outermost hits: a struct like LocationCreated is one finding.
    out.sort_by_key(|h| (h.range.start, std::cmp::Reverse(h.range.end)));
    let mut outer: Vec<Hit> = Vec::new();
    for h in out {
        if outer.last().is_some_and(|o| h.range.end <= o.range.end) {
            continue;
        }
        outer.push(h);
    }
    Ok(outer)
}

pub fn scan(b: &[u8], container: &str) -> Result<Vec<Finding>, XmpError> {
    Ok(hits(b)?
        .into_iter()
        .map(|h| Finding {
            kind: h.kind,
            field: h.field,
            container: container.to_string(),
        })
        .collect())
}

/// Approach (a): blanks the sensitive properties with spaces. Same length.
/// Returns `None` if nothing needed removing.
pub fn scrub(b: &[u8], policy: &Policy) -> Result<Option<Vec<u8>>, XmpError> {
    let mut out = b.to_vec();
    let mut changed = false;
    for h in hits(b)? {
        if !policy.removes(h.kind) {
            continue;
        }
        changed = true;
        for byte in &mut out[h.range] {
            if *byte != b'\n' {
                *byte = b' ';
            }
        }
    }
    Ok(changed.then_some(out))
}

const MINIMAL_HEAD: &str = "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"></rdf:RDF></x:xmpmeta>\n";
const MINIMAL_TAIL: &str = "<?xpacket end=\"w\"?>";

/// Approach (b)/(c) for HEIC: an empty XMP packet padded with spaces to
/// exactly `len` bytes, or `None` if `len` is too short.
pub fn empty_packet(len: usize) -> Option<Vec<u8>> {
    let fixed = MINIMAL_HEAD.len() + MINIMAL_TAIL.len();
    let pad = len.checked_sub(fixed)?;
    let mut v = Vec::with_capacity(len);
    v.extend_from_slice(MINIMAL_HEAD.as_bytes());
    v.extend(std::iter::repeat_n(b' ', pad));
    v.extend_from_slice(MINIMAL_TAIL.as_bytes());
    Some(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"<?xpacket begin='' id='W5M0MpCehiHzreSzNTczkc9d'?>
<x:xmpmeta xmlns:x='adobe:ns:meta/'>
<rdf:RDF xmlns:rdf='http://www.w3.org/1999/02/22-rdf-syntax-ns#'>
 <rdf:Description rdf:about='' xmlns:e='http://ns.adobe.com/exif/1.0/' xmlns:ps='http://ns.adobe.com/photoshop/1.0/'
  e:GPSLatitude='0,30.0N' ps:City='Testville'>
  <dc:title xmlns:dc='http://purl.org/dc/elements/1.1/'><rdf:Alt><rdf:li xml:lang='x-default'>Kept</rdf:li></rdf:Alt></dc:title>
  <ext:LocationCreated xmlns:ext='http://iptc.org/std/Iptc4xmpExt/2008-02-29/'><rdf:Bag><rdf:li rdf:parseType='Resource'><ext:City>Testville</ext:City></rdf:li></rdf:Bag></ext:LocationCreated>
  <aux:SerialNumber xmlns:aux='http://ns.adobe.com/exif/1.0/aux/'>SN-TEST-0001</aux:SerialNumber>
 </rdf:Description>
</rdf:RDF>
</x:xmpmeta>
<?xpacket end='w'?>"#;

    #[test]
    fn s12_xmp_scan_resolves_namespaces_not_prefixes() {
        let f = scan(SAMPLE.as_bytes(), "test").expect("parse");
        let fields: Vec<_> = f.iter().map(|f| (f.kind, f.field.as_str())).collect();
        assert_eq!(
            fields,
            vec![
                (Kind::Gps, "XMP-exif:GPSLatitude"),
                (Kind::Location, "XMP-photoshop:City"),
                (Kind::Location, "XMP-iptcExt:LocationCreated"),
                (Kind::Serial, "XMP-aux:SerialNumber"),
            ]
        );
    }

    #[test]
    fn s12_xmp_scrub_is_same_length_and_keeps_other_properties() {
        let out = scrub(SAMPLE.as_bytes(), &Policy::default())
            .expect("parse")
            .expect("changed");
        assert_eq!(out.len(), SAMPLE.len());
        let s = std::str::from_utf8(&out).expect("utf8");
        assert!(!s.contains("Testville") && !s.contains("SN-TEST") && !s.contains("0,30.0N"));
        assert!(s.contains(">Kept<"));
        assert!(scan(&out, "test").expect("reparse").is_empty());
    }

    #[test]
    fn s12_xmp_empty_packet_has_exact_length() {
        let p = empty_packet(400).expect("fits");
        assert_eq!(p.len(), 400);
        assert!(scan(&p, "t").expect("parse").is_empty());
        assert!(empty_packet(10).is_none());
    }

    #[test]
    fn s12_xmp_malformed_is_an_error_not_a_panic() {
        assert!(scan(b"<a><b></a>", "t").is_err());
        assert!(scan(b"<a x='1", "t").is_err());
        assert!(scan(&[0xff, 0xfe, 0x00], "t").is_err());
    }
}
