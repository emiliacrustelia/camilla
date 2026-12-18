//! XMP packets: scan and same-length blanking (S12 approach (a), DEC-19,
//! 04 M12(b)).
//!
//! `roxmltree` parses the packet (DTDs refused, node count capped) and
//! resolves namespaces, so properties are matched by namespace URI and local
//! name, whatever prefix the writer chose. roxmltree is built without its
//! `positions` feature, so a small tokenizer finds each element's and
//! attribute's byte range in the same text; the two walks must agree
//! element for element and attribute for attribute, or the packet is
//! refused. Removal overwrites a property with spaces (line breaks kept): the
//! packet keeps its length, which is what XMP padding is for, and stays
//! well-formed, so every container offset stays valid, HEIC `iloc` included.

use std::ops::Range;

use roxmltree::{Document, ParsingOptions};

use crate::{Finding, FindingKind, MetaError, StripOptions};

/// The largest XMP packet read: 16 MiB.
pub(crate) const MAX_XMP: usize = 16 << 20;
/// At most this many XML nodes per packet.
const MAX_NODES: u32 = 500_000;
/// Longer names from unknown namespaces are cut in findings.
const MAX_NAME: usize = 64;

const NS_EXIF: &str = "http://ns.adobe.com/exif/1.0/";
const NS_EXIF_EX: &str = "http://cipa.jp/exif/1.0/";
const NS_AUX: &str = "http://ns.adobe.com/exif/1.0/aux/";
const NS_PHOTOSHOP: &str = "http://ns.adobe.com/photoshop/1.0/";
const NS_IPTC_CORE: &str = "http://iptc.org/std/Iptc4xmpCore/1.0/xmlns/";
const NS_IPTC_EXT: &str = "http://iptc.org/std/Iptc4xmpExt/2008-02-29/";
const NS_DC: &str = "http://purl.org/dc/elements/1.1/";
const NS_TIFF: &str = "http://ns.adobe.com/tiff/1.0/";

/// The finding a property gives, by namespace URI and local name (01 §3.4,
/// DEC-19).
fn classify(ns: Option<&str>, local: &str) -> Option<FindingKind> {
    use FindingKind::{AuthorCredit, Location, Owner, Serial};
    let kind = match (ns.unwrap_or_default(), local) {
        (NS_EXIF, l) if l.starts_with("GPS") => Location,
        (NS_EXIF_EX, "BodySerialNumber" | "LensSerialNumber") => Serial,
        (NS_EXIF_EX, "CameraOwnerName") => Owner,
        (NS_AUX, "SerialNumber" | "LensSerialNumber") => Serial,
        (NS_AUX, "OwnerName") => Owner,
        (NS_PHOTOSHOP, "City" | "State" | "Country") => Location,
        (NS_IPTC_CORE, "Location" | "CountryCode") => Location,
        (NS_IPTC_CORE, "CreatorContactInfo") => AuthorCredit,
        (
            NS_IPTC_EXT,
            "LocationCreated" | "LocationShown" | "City" | "CountryName" | "CountryCode"
            | "ProvinceState" | "Sublocation" | "WorldRegion" | "LocationName" | "LocationId",
        ) => Location,
        (NS_IPTC_EXT, l) if l.starts_with("GPS") => Location,
        (NS_DC, "creator" | "rights") => AuthorCredit,
        (NS_TIFF, "Artist" | "Copyright") => AuthorCredit,
        // Vendor namespaces (drones, phones): any latitude or longitude
        // property is location. DJI writes "GpsLongtitude".
        (_, l) if is_coordinate(l) => Location,
        _ => return None,
    };
    Some(kind)
}

fn is_coordinate(local: &str) -> bool {
    let l = local.to_ascii_lowercase();
    l.contains("latitude") || l.contains("longitude") || l.contains("longtitude")
}

/// The prefix a finding shows: the usual one for known namespaces, else the
/// one in the packet.
fn label(ns: Option<&str>, doc_prefix: Option<&str>, local: &str) -> String {
    let prefix = match ns.unwrap_or_default() {
        NS_EXIF => "exif",
        NS_EXIF_EX => "exifEX",
        NS_AUX => "aux",
        NS_PHOTOSHOP => "photoshop",
        NS_IPTC_CORE => "Iptc4xmpCore",
        NS_IPTC_EXT => "Iptc4xmpExt",
        NS_DC => "dc",
        NS_TIFF => "tiff",
        _ => doc_prefix.unwrap_or_default(),
    };
    let cut = |s: &str| -> String { s.chars().take(MAX_NAME).collect() };
    if prefix.is_empty() {
        format!("XMP {}", cut(local))
    } else {
        format!("XMP {}:{}", cut(prefix), cut(local))
    }
}

/// One sensitive property and the bytes that remove it.
#[derive(Debug)]
struct Hit {
    kind: FindingKind,
    field: String,
    range: Range<usize>,
}

/// An element as the tokenizer saw it.
#[derive(Debug)]
struct Tok {
    /// From `<` to the end of the end tag (or of `/>`).
    range: Range<usize>,
    /// The qualified name.
    name: Range<usize>,
    /// Attributes other than namespace declarations: (whole, name).
    attrs: Vec<(Range<usize>, Range<usize>)>,
}

fn local_part(qname: &str) -> &str {
    qname.rsplit_once(':').map_or(qname, |(_, l)| l)
}

fn is_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\r' | b'\n')
}

/// Element and attribute byte ranges, in document order. Runs on text
/// roxmltree has already accepted, where `<` only starts markup outside
/// comments, CDATA and processing instructions, which are skipped whole.
fn tokenize(s: &str) -> Result<Vec<Tok>, MetaError> {
    const BAD: MetaError = MetaError::Malformed("XMP");
    let b = s.as_bytes();
    let find = |from: usize, pat: &str| -> Result<usize, MetaError> {
        s.get(from..)
            .and_then(|r| r.find(pat))
            .map(|i| from + i + pat.len())
            .ok_or(BAD)
    };
    let mut toks: Vec<Tok> = Vec::new();
    let mut open: Vec<usize> = Vec::new();
    let mut i = 0;
    while let Some(off) = b.get(i..).and_then(|r| r.iter().position(|&c| c == b'<')) {
        let start = i + off;
        let rest = &s[start..];
        if rest.starts_with("<?") {
            i = find(start, "?>")?;
        } else if rest.starts_with("<!--") {
            i = find(start, "-->")?;
        } else if rest.starts_with("<![CDATA[") {
            i = find(start, "]]>")?;
        } else if rest.starts_with("<!") {
            i = find(start, ">")?;
        } else if rest.starts_with("</") {
            let end = find(start, ">")?;
            let t = open.pop().ok_or(BAD)?;
            toks.get_mut(t).ok_or(BAD)?.range.end = end;
            i = end;
        } else {
            // A start tag: the name, then attributes up to `>` or `/>`.
            let mut k = start + 1;
            while k < b.len() && !is_space(b[k]) && b[k] != b'/' && b[k] != b'>' {
                k += 1;
            }
            let name = start + 1..k;
            let mut attrs = Vec::new();
            let closed = loop {
                while k < b.len() && is_space(b[k]) {
                    k += 1;
                }
                match b.get(k) {
                    Some(b'>') => break false,
                    Some(b'/') => break true,
                    Some(_) => {}
                    None => return Err(BAD),
                }
                let a = k;
                while k < b.len() && !is_space(b[k]) && b[k] != b'=' {
                    k += 1;
                }
                let aname = a..k;
                while k < b.len() && is_space(b[k]) {
                    k += 1;
                }
                if b.get(k) != Some(&b'=') {
                    return Err(BAD);
                }
                k += 1;
                while k < b.len() && is_space(b[k]) {
                    k += 1;
                }
                let q = *b.get(k).ok_or(BAD)?;
                if q != b'"' && q != b'\'' {
                    return Err(BAD);
                }
                let close = b
                    .get(k + 1..)
                    .and_then(|r| r.iter().position(|&c| c == q))
                    .ok_or(BAD)?;
                k += 1 + close + 1;
                let n = &s[aname.clone()];
                if n != "xmlns" && !n.starts_with("xmlns:") {
                    attrs.push((a..k, aname));
                }
            };
            let end = if closed { find(k, ">")? } else { k + 1 };
            if !closed {
                open.push(toks.len());
            }
            toks.push(Tok {
                range: start..end,
                name,
                attrs,
            });
            i = end;
        }
    }
    if !open.is_empty() {
        return Err(BAD);
    }
    Ok(toks)
}

/// Every sensitive property in the packet, outermost only: a structure such
/// as `Iptc4xmpExt:LocationCreated` is one hit.
fn hits(packet: &[u8]) -> Result<Vec<Hit>, MetaError> {
    if packet.len() > MAX_XMP {
        return Err(MetaError::Limit("XMP packet"));
    }
    let head = packet.get(..4).unwrap_or(packet);
    if head.starts_with(&[0xFE, 0xFF]) || head.starts_with(&[0xFF, 0xFE]) || head.contains(&0) {
        return Err(MetaError::Unsupported("XMP in UTF-16 or UTF-32"));
    }
    // Some writers end the packet with NUL bytes.
    let end = packet.iter().rposition(|&c| c != 0).map_or(0, |i| i + 1);
    let text = std::str::from_utf8(&packet[..end])
        .map_err(|_| MetaError::Malformed("XMP is not UTF-8"))?;
    let opts = ParsingOptions {
        allow_dtd: false,
        nodes_limit: MAX_NODES,
        ..ParsingOptions::default()
    };
    let doc = Document::parse_with_options(text, opts).map_err(|e| match e {
        roxmltree::Error::NodesLimitReached => MetaError::Limit("XMP node count"),
        _ => MetaError::Malformed("XMP"),
    })?;
    let toks = tokenize(text)?;

    let mismatch = MetaError::Malformed("XMP tokens");
    let mut out = Vec::new();
    let mut elements = doc.descendants().filter(|n| n.is_element());
    for tok in &toks {
        let node = elements.next().ok_or(mismatch)?;
        let local = node.tag_name().name();
        if local_part(&text[tok.name.clone()]) != local {
            return Err(mismatch);
        }
        let ns = node.tag_name().namespace();
        if let Some(kind) = classify(ns, local) {
            out.push(Hit {
                kind,
                field: label(ns, ns.and_then(|u| node.lookup_prefix(u)), local),
                range: tok.range.clone(),
            });
        }
        let mut attrs = node.attributes();
        for (range, name) in &tok.attrs {
            let a = attrs.next().ok_or(mismatch)?;
            if local_part(&text[name.clone()]) != a.name() {
                return Err(mismatch);
            }
            if let Some(kind) = classify(a.namespace(), a.name()) {
                let prefix = a.namespace().and_then(|u| node.lookup_prefix(u));
                out.push(Hit {
                    kind,
                    field: label(a.namespace(), prefix, a.name()),
                    range: range.clone(),
                });
            }
        }
        if attrs.next().is_some() {
            return Err(mismatch);
        }
    }
    if elements.next().is_some() {
        return Err(mismatch);
    }

    out.sort_by_key(|h| (h.range.start, std::cmp::Reverse(h.range.end)));
    let mut outer: Vec<Hit> = Vec::with_capacity(out.len());
    for h in out {
        if outer.last().is_some_and(|o| h.range.end <= o.range.end) {
            continue;
        }
        outer.push(h);
    }
    Ok(outer)
}

/// Lists the findings in an XMP packet.
pub(crate) fn scan(
    packet: &[u8],
    container: &str,
    out: &mut Vec<Finding>,
) -> Result<(), MetaError> {
    for h in hits(packet)? {
        out.push(Finding {
            kind: h.kind,
            field: h.field,
            container: container.to_string(),
        });
    }
    Ok(())
}

/// Returns the packet with the properties `opts` removes blanked with
/// spaces, at the same length, or `None` if there is nothing to remove.
pub(crate) fn scrub(packet: &[u8], opts: StripOptions) -> Result<Option<Vec<u8>>, MetaError> {
    let mut out = packet.to_vec();
    let mut changed = false;
    for h in hits(packet)? {
        if !opts.removes(h.kind) {
            continue;
        }
        changed = true;
        for c in out.get_mut(h.range).unwrap_or_default() {
            if *c != b'\n' && *c != b'\r' {
                *c = b' ';
            }
        }
    }
    Ok(changed.then_some(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "<?xpacket begin='\u{feff}' id='W5M0MpCehiHzreSzNTczkc9d'?>
<x:xmpmeta xmlns:x='adobe:ns:meta/'>
<rdf:RDF xmlns:rdf='http://www.w3.org/1999/02/22-rdf-syntax-ns#'>
 <rdf:Description rdf:about='' xmlns:e='http://ns.adobe.com/exif/1.0/' xmlns:ps='http://ns.adobe.com/photoshop/1.0/'
  e:GPSLatitude='0,30.0N' ps:City='Testville' ps:Headline='a &gt; b'>
  <dc:title xmlns:dc='http://purl.org/dc/elements/1.1/'><rdf:Alt><rdf:li xml:lang='x-default'>Kept</rdf:li></rdf:Alt></dc:title>
  <!-- <aux:SerialNumber>in a comment</aux:SerialNumber> -->
  <ext:LocationCreated xmlns:ext='http://iptc.org/std/Iptc4xmpExt/2008-02-29/'><rdf:Bag><rdf:li rdf:parseType='Resource'><ext:City>Testville</ext:City></rdf:li></rdf:Bag></ext:LocationCreated>
  <aux:SerialNumber xmlns:aux='http://ns.adobe.com/exif/1.0/aux/'>SN-TEST-0001</aux:SerialNumber>
  <dc:creator xmlns:dc='http://purl.org/dc/elements/1.1/'><rdf:Seq><rdf:li>Test Artist</rdf:li></rdf:Seq></dc:creator>
  <drone:GpsLongtitude xmlns:drone='http://www.dji.com/drone-dji/1.0/'>-25.5</drone:GpsLongtitude>
  <ps:Instructions><![CDATA[<ps:City>not markup</ps:City>]]></ps:Instructions>
 </rdf:Description>
</rdf:RDF>
</x:xmpmeta>
<?xpacket end='w'?>";

    fn fields(p: &[u8]) -> Vec<(FindingKind, String)> {
        let mut out = Vec::new();
        scan(p, "t", &mut out).expect("parse");
        out.into_iter().map(|f| (f.kind, f.field)).collect()
    }

    #[test]
    fn d10_xmp_scan_resolves_namespaces_not_prefixes() {
        assert_eq!(
            fields(SAMPLE.as_bytes()),
            vec![
                (FindingKind::Location, "XMP exif:GPSLatitude".to_string()),
                (FindingKind::Location, "XMP photoshop:City".to_string()),
                (
                    FindingKind::Location,
                    "XMP Iptc4xmpExt:LocationCreated".to_string()
                ),
                (FindingKind::Serial, "XMP aux:SerialNumber".to_string()),
                (FindingKind::AuthorCredit, "XMP dc:creator".to_string()),
                (FindingKind::Location, "XMP drone:GpsLongtitude".to_string()),
            ]
        );
    }

    #[test]
    fn dec19_xmp_scrub_is_same_length_and_keeps_other_properties() {
        let out = scrub(SAMPLE.as_bytes(), StripOptions::default())
            .expect("parse")
            .expect("changed");
        assert_eq!(out.len(), SAMPLE.len());
        let s = std::str::from_utf8(&out).expect("utf8");
        assert!(!s.contains("SN-TEST") && !s.contains("0,30.0N") && !s.contains("-25.5"));
        assert!(!s.contains(">Testville<") && !s.contains("'Testville'"));
        assert!(s.contains(">Kept<") && s.contains("Test Artist") && s.contains("a &gt; b"));
        assert_eq!(s.lines().count(), SAMPLE.lines().count());
        assert_eq!(
            fields(&out),
            vec![(FindingKind::AuthorCredit, "XMP dc:creator".to_string())]
        );
        let all = scrub(
            &out,
            StripOptions {
                author_credit: true,
            },
        )
        .expect("parse")
        .expect("changed");
        assert!(fields(&all).is_empty());
        assert_eq!(
            scrub(
                &all,
                StripOptions {
                    author_credit: true
                }
            ),
            Ok(None)
        );
    }

    #[test]
    fn dec19_xmp_trailing_nuls_and_bom_are_read() {
        let mut p = b"\xEF\xBB\xBF".to_vec();
        p.extend_from_slice(SAMPLE.as_bytes());
        p.extend_from_slice(&[0, 0, 0]);
        assert_eq!(fields(&p).len(), 6);
        let out = scrub(&p, StripOptions::default())
            .expect("parse")
            .expect("changed");
        assert_eq!(out.len(), p.len());
    }

    #[test]
    fn m9_xmp_utf16_dtd_and_malformed_are_errors() {
        let utf16: Vec<u8> = "\u{feff}<x/>"
            .encode_utf16()
            .flat_map(u16::to_be_bytes)
            .collect();
        assert_eq!(
            hits(&utf16).err(),
            Some(MetaError::Unsupported("XMP in UTF-16 or UTF-32"))
        );
        let le: Vec<u8> = "<x/>".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(
            hits(&le).err(),
            Some(MetaError::Unsupported("XMP in UTF-16 or UTF-32"))
        );
        let dtd = b"<!DOCTYPE x [<!ENTITY a 'b'>]><x>&a;</x>";
        assert_eq!(hits(dtd).err(), Some(MetaError::Malformed("XMP")));
        assert_eq!(hits(b"<a><b></a>").err(), Some(MetaError::Malformed("XMP")));
        assert_eq!(hits(b"<a x='1").err(), Some(MetaError::Malformed("XMP")));
        assert_eq!(
            hits(&[0xC3, 0x28, b'<']).err(),
            Some(MetaError::Malformed("XMP is not UTF-8"))
        );
        let big = vec![b' '; MAX_XMP + 1];
        assert_eq!(hits(&big).err(), Some(MetaError::Limit("XMP packet")));
    }

    #[test]
    fn m9_xmp_node_cap() {
        let mut p = String::from("<r>");
        for _ in 0..MAX_NODES {
            p.push_str("<a/>");
        }
        p.push_str("</r>");
        assert_eq!(
            hits(p.as_bytes()).err(),
            Some(MetaError::Limit("XMP node count"))
        );
    }
}
