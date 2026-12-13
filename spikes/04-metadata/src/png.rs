//! PNG chunk reader and rewriter (S12). Unchanged chunks are copied byte
//! for byte with their CRC; edited chunks get a fresh CRC.
//!
//! Metadata: `eXIf` (EXIF), `iTXt` "XML:com.adobe.xmp" (XMP), and the
//! ImageMagick/exiftool "Raw profile type …" text chunks (`tEXt`, `zTXt`,
//! `iTXt`) holding hex-encoded EXIF, XMP or IPTC. Compressed text is
//! inflated through the `image` crate's PNG decoder, which exposes only
//! XMP and IPTC; other compressed raw profiles are reported as `Unparsed`
//! and removed whole.

use std::io::Cursor;
use std::ops::Range;

use image::ImageDecoder;
use image::codecs::png::PngDecoder;

use crate::{Approach, Edit, Error, Finding, Kind, Orientation, Policy, Result, iptc, tiff};

pub const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
const XMP_KEYWORD: &[u8] = b"XML:com.adobe.xmp";
const RAW_PROFILE: &[u8] = b"Raw profile type ";

#[derive(Debug, Clone)]
pub struct Chunk {
    pub typ: [u8; 4],
    pub start: usize,
    pub data: Range<usize>,
    pub end: usize,
}

pub fn parse(b: &[u8]) -> Result<(Vec<Chunk>, usize)> {
    if !b.starts_with(SIGNATURE) {
        return Err(Error("PNG: bad signature".into()));
    }
    let mut chunks = Vec::new();
    let mut p = SIGNATURE.len();
    loop {
        let hdr = b
            .get(p..p + 8)
            .ok_or(Error("PNG: truncated chunk header".into()))?;
        let len = u32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]) as usize;
        let typ = [hdr[4], hdr[5], hdr[6], hdr[7]];
        let data = p + 8
            ..(p + 8)
                .checked_add(len)
                .ok_or(Error("PNG: overflow".into()))?;
        let end = data.end + 4;
        if end > b.len() {
            return Err(Error("PNG: truncated chunk".into()));
        }
        chunks.push(Chunk {
            typ,
            start: p,
            data,
            end,
        });
        p = end;
        if &typ == b"IEND" {
            return Ok((chunks, p));
        }
    }
}

pub fn crc32(parts: &[&[u8]]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for part in parts {
        for &byte in *part {
            c ^= byte as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 {
                    0xEDB8_8320 ^ (c >> 1)
                } else {
                    c >> 1
                };
            }
        }
    }
    !c
}

fn push_chunk(out: &mut Vec<u8>, typ: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(typ);
    out.extend_from_slice(data);
    out.extend_from_slice(&crc32(&[typ, data]).to_be_bytes());
}

/// A text chunk split into keyword and text.
struct Text<'a> {
    keyword: &'a [u8],
    /// Uncompressed text, when available without inflating.
    text: Option<&'a [u8]>,
    /// For iTXt: offset of the text within the chunk data.
    text_off: usize,
}

fn text_chunk<'a>(typ: &[u8; 4], d: &'a [u8]) -> Option<Text<'a>> {
    let nul = d.iter().position(|&x| x == 0)?;
    let keyword = &d[..nul];
    match typ {
        b"tEXt" => Some(Text {
            keyword,
            text: Some(&d[nul + 1..]),
            text_off: nul + 1,
        }),
        b"zTXt" => Some(Text {
            keyword,
            text: None,
            text_off: nul + 2,
        }),
        b"iTXt" => {
            let flag = *d.get(nul + 1)?;
            let mut p = nul + 3;
            let lang = d.get(p..)?.iter().position(|&x| x == 0)?;
            p += lang + 1;
            let tk = d.get(p..)?.iter().position(|&x| x == 0)?;
            p += tk + 1;
            Some(Text {
                keyword,
                text: (flag == 0).then(|| &d[p..]),
                text_off: p,
            })
        }
        _ => None,
    }
}

/// Decodes an ImageMagick raw profile: "\n<type>\n<len>\n<hex…>".
pub fn decode_raw_profile(text: &[u8]) -> Option<Vec<u8>> {
    let s = std::str::from_utf8(text).ok()?;
    let mut lines = s.trim_start_matches('\n').splitn(3, '\n');
    let _kind = lines.next()?;
    let len: usize = lines.next()?.trim().parse().ok()?;
    let hex: Vec<u8> = lines
        .next()?
        .bytes()
        .filter(|c| c.is_ascii_hexdigit())
        .collect();
    if hex.len() < len * 2 {
        return None;
    }
    let nib = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    (0..len)
        .map(|i| Some((nib(hex[2 * i])? << 4) | nib(hex[2 * i + 1])?))
        .collect()
}

/// Encodes an ImageMagick raw profile, 36 bytes (72 hex digits) per line.
pub fn encode_raw_profile(kind: &str, data: &[u8]) -> Vec<u8> {
    let mut s = format!("\n{kind}\n{:8}\n", data.len());
    for line in data.chunks(36) {
        for byte in line {
            s.push_str(&format!("{byte:02x}"));
        }
        s.push('\n');
    }
    s.into_bytes()
}

/// Inflated XMP and IPTC raw profile text, through `image`'s decoder.
fn inflated(b: &[u8]) -> (Option<Vec<u8>>, Option<Vec<u8>>) {
    match PngDecoder::new(Cursor::new(b)) {
        Ok(mut d) => (
            d.xmp_metadata().ok().flatten(),
            d.iptc_metadata().ok().flatten(),
        ),
        Err(_) => (None, None),
    }
}

/// Scans IPTC from a raw profile payload: IRB ("8BIM…") or bare IIM.
fn scan_iptc_payload(p: &[u8], container: &str) -> Vec<Finding> {
    let r = if p.starts_with(b"8BIM") {
        iptc::scan_irb(p, container)
    } else if p.starts_with(iptc::PHOTOSHOP_SIG) {
        iptc::scan_irb(&p[iptc::PHOTOSHOP_SIG.len()..], container)
    } else {
        iptc::scan_iim(p, container)
    };
    r.unwrap_or_else(|e| {
        vec![Finding {
            kind: Kind::Unparsed,
            field: e.to_string(),
            container: container.to_string(),
        }]
    })
}

fn scrub_iptc_payload(p: &[u8], policy: &Policy) -> Edit {
    let r = if p.starts_with(b"8BIM") {
        iptc::scrub_irb(p, policy)
    } else if p.starts_with(iptc::PHOTOSHOP_SIG) {
        iptc::scrub_irb(&p[iptc::PHOTOSHOP_SIG.len()..], policy).map(|o| {
            o.map(|v| {
                let mut w = iptc::PHOTOSHOP_SIG.to_vec();
                w.extend(v);
                w
            })
        })
    } else {
        iptc::scrub_iim(p, policy)
    };
    match r {
        Ok(None) => Edit::Keep,
        Ok(Some(v)) => Edit::Replace(v),
        Err(_) => Edit::Remove,
    }
}

fn profile_kind(keyword: &[u8]) -> Option<String> {
    keyword
        .strip_prefix(RAW_PROFILE)
        .map(|k| String::from_utf8_lossy(k).to_ascii_lowercase())
}

/// The decoded payload of a raw profile chunk, if it can be had.
fn raw_profile_payload(t: &Text<'_>, kind: &str, b: &[u8]) -> Option<Vec<u8>> {
    if let Some(text) = t.text {
        return decode_raw_profile(text);
    }
    // Compressed: `image` inflates only the IPTC keys.
    if kind == "iptc" || kind == "8bim" {
        return inflated(b).1.and_then(|t| decode_raw_profile(&t));
    }
    None
}

pub fn detect(b: &[u8]) -> Result<Vec<Finding>> {
    let (chunks, end) = parse(b)?;
    let mut out = Vec::new();
    for c in &chunks {
        let d = &b[c.data.clone()];
        if &c.typ == b"eXIf" {
            out.extend(crate::scan_exif_payload(d, "PNG eXIf"));
            continue;
        }
        let Some(t) = text_chunk(&c.typ, d) else {
            continue;
        };
        let ctype = String::from_utf8_lossy(&c.typ).to_string();
        if t.keyword == XMP_KEYWORD {
            let container = format!("PNG {ctype} XMP");
            match t.text {
                Some(x) => out.extend(crate::scan_xmp_payload(x, &container)),
                None => match inflated(b).0 {
                    Some(x) => out.extend(crate::scan_xmp_payload(&x, &container)),
                    None => out.push(unparsed("compressed XMP", &container)),
                },
            }
        } else if let Some(kind) = profile_kind(t.keyword) {
            let container = format!("PNG {ctype} Raw profile type {kind}");
            match raw_profile_payload(&t, &kind, b) {
                None => out.push(unparsed(
                    "raw profile (not inflated or bad hex)",
                    &container,
                )),
                Some(p) => match kind.as_str() {
                    "exif" | "app1" => out.extend(crate::scan_exif_payload(&p, &container)),
                    "xmp" => out.extend(crate::scan_xmp_payload(&p, &container)),
                    "iptc" | "8bim" => out.extend(scan_iptc_payload(&p, &container)),
                    _ => {}
                },
            }
        } else if matches!(t.keyword, b"Author" | b"Copyright") {
            out.push(Finding {
                kind: Kind::Author,
                field: format!("PNG:{}", String::from_utf8_lossy(t.keyword)),
                container: format!("PNG {ctype}"),
            });
        }
    }
    if end < b.len() {
        out.push(Finding {
            kind: Kind::Trailer,
            field: format!("{} bytes after IEND", b.len() - end),
            container: "PNG trailer".into(),
        });
    }
    Ok(out)
}

fn unparsed(what: &str, container: &str) -> Finding {
    Finding {
        kind: Kind::Unparsed,
        field: what.to_string(),
        container: container.to_string(),
    }
}

pub fn orientation(b: &[u8]) -> Result<Orientation> {
    let (chunks, _) = parse(b)?;
    let exif = chunks
        .iter()
        .find(|c| &c.typ == b"eXIf")
        .and_then(|c| crate::exif_payload_orientation(&b[c.data.clone()]));
    Ok(Orientation {
        exif,
        ..Orientation::default()
    })
}

/// IDAT payloads concatenated (the compressed pixel stream).
pub fn idat(b: &[u8]) -> Result<Vec<u8>> {
    let (chunks, _) = parse(b)?;
    Ok(chunks
        .iter()
        .filter(|c| &c.typ == b"IDAT")
        .flat_map(|c| b[c.data.clone()].iter().copied())
        .collect())
}

fn text_chunk_bytes(keyword: &[u8], text: &[u8]) -> Vec<u8> {
    let mut v = keyword.to_vec();
    v.push(0);
    v.extend_from_slice(text);
    v
}

fn itxt_bytes(keyword: &[u8], text: &[u8]) -> Vec<u8> {
    let mut v = keyword.to_vec();
    v.extend_from_slice(&[0, 0, 0, 0, 0]); // flag, method, lang\0, tkw\0
    v.extend_from_slice(text);
    v
}

struct FirstExif {
    index: usize,
    payload: Vec<u8>,
    /// (keyword, kind) when the EXIF came from a raw profile text chunk.
    raw_profile: Option<(Vec<u8>, String)>,
}

/// One output chunk: (type, data), or the original bytes.
enum Out {
    Orig,
    Drop,
    New([u8; 4], Vec<u8>),
}

pub fn strip(b: &[u8], approach: Approach, policy: &Policy) -> Result<Vec<u8>> {
    let (chunks, end) = parse(b)?;
    let mut plan: Vec<Out> = chunks.iter().map(|_| Out::Orig).collect();
    // Approach (b): where the first EXIF lived, so the minimal EXIF goes
    // back into the same kind of container (eXIf chunk or raw profile).
    let mut first_exif: Option<FirstExif> = None;

    for (i, c) in chunks.iter().enumerate() {
        let d = &b[c.data.clone()];
        if &c.typ == b"eXIf" {
            if first_exif.is_none() {
                first_exif = Some(FirstExif {
                    index: i,
                    payload: d.to_vec(),
                    raw_profile: None,
                });
            }
            plan[i] = match approach {
                Approach::Replace => Out::Drop,
                Approach::Scrub => match crate::scrub_exif_payload(d, policy) {
                    Edit::Keep => Out::Orig,
                    Edit::Replace(v) => Out::New(*b"eXIf", v),
                    Edit::Remove => Out::Drop,
                },
            };
            continue;
        }
        let Some(t) = text_chunk(&c.typ, d) else {
            continue;
        };
        if t.keyword == XMP_KEYWORD {
            plan[i] = match approach {
                Approach::Replace => Out::Drop,
                Approach::Scrub => {
                    let packet = match t.text {
                        Some(x) => Some(x.to_vec()),
                        None => inflated(b).0,
                    };
                    match packet.map(|p| (crate::scrub_xmp_payload(&p, policy), t.text.is_some())) {
                        None => Out::Drop,
                        Some((Edit::Keep, _)) => Out::Orig,
                        Some((Edit::Remove, _)) => Out::Drop,
                        // Uncompressed: same-length edit in place.
                        Some((Edit::Replace(v), true)) => {
                            let mut n = d[..t.text_off].to_vec();
                            n.extend(v);
                            Out::New(c.typ, n)
                        }
                        // Compressed: written back uncompressed.
                        Some((Edit::Replace(v), false)) => {
                            Out::New(*b"iTXt", itxt_bytes(XMP_KEYWORD, &v))
                        }
                    }
                }
            };
        } else if let Some(kind) = profile_kind(t.keyword) {
            if first_exif.is_none()
                && (kind == "exif" || kind == "app1")
                && let Some(p) = raw_profile_payload(&t, &kind, b)
            {
                first_exif = Some(FirstExif {
                    index: i,
                    payload: p,
                    raw_profile: Some((t.keyword.to_vec(), kind.clone())),
                });
            }
            plan[i] = match approach {
                Approach::Replace => Out::Drop,
                Approach::Scrub => {
                    let edit = match raw_profile_payload(&t, &kind, b) {
                        None => Edit::Remove,
                        Some(p) => match kind.as_str() {
                            "exif" | "app1" => crate::scrub_exif_payload(&p, policy),
                            "xmp" => crate::scrub_xmp_payload(&p, policy),
                            "iptc" | "8bim" => scrub_iptc_payload(&p, policy),
                            _ => Edit::Keep,
                        },
                    };
                    match edit {
                        Edit::Keep => Out::Orig,
                        Edit::Remove => Out::Drop,
                        // Written back as uncompressed tEXt: no deflate
                        // encoder is a direct dependency.
                        Edit::Replace(v) => Out::New(
                            *b"tEXt",
                            text_chunk_bytes(t.keyword, &encode_raw_profile(&kind, &v)),
                        ),
                    }
                }
            };
        } else if matches!(t.keyword, b"Author" | b"Copyright") && policy.author {
            plan[i] = Out::Drop;
        }
    }

    if approach == Approach::Replace
        && let Some(f) = first_exif
        && let Some(o) = crate::exif_payload_orientation(&f.payload)
    {
        let le = crate::exif_payload_little_endian(&f.payload);
        let mut payload = f.payload[..crate::exif_tiff_start(&f.payload)].to_vec();
        payload.extend(tiff::minimal_exif(o, le));
        plan[f.index] = match f.raw_profile {
            None => Out::New(*b"eXIf", payload),
            Some((keyword, kind)) => Out::New(
                *b"tEXt",
                text_chunk_bytes(&keyword, &encode_raw_profile(&kind, &payload)),
            ),
        };
    }

    let mut out = Vec::with_capacity(b.len());
    out.extend_from_slice(SIGNATURE);
    for (c, p) in chunks.iter().zip(plan) {
        match p {
            Out::Orig => out.extend_from_slice(&b[c.start..c.end]),
            Out::Drop => {}
            Out::New(typ, data) => push_chunk(&mut out, &typ, &data),
        }
    }
    out.extend_from_slice(&b[end..]);
    Ok(out)
}

/// Adds a `tEXt` "Raw profile type exif" chunk with `exif` (an EXIF payload
/// with the "Exif\0\0" marker, as ImageMagick writes it) before IDAT. Used
/// to make the raw-profile fixture.
pub fn add_raw_profile_exif(png: &[u8], exif: &[u8]) -> Result<Vec<u8>> {
    let (chunks, end) = parse(png)?;
    let mut out = SIGNATURE.to_vec();
    let mut done = false;
    for c in &chunks {
        if !done && &c.typ == b"IDAT" {
            let text =
                text_chunk_bytes(b"Raw profile type exif", &encode_raw_profile("exif", exif));
            push_chunk(&mut out, b"tEXt", &text);
            done = true;
        }
        out.extend_from_slice(&png[c.start..c.end]);
    }
    out.extend_from_slice(&png[end..]);
    Ok(out)
}

/// Replaces the TIFF part of the eXIf chunk with `f(tiff)`, for the crate
/// comparison (kamadak-exif rebuild).
pub fn map_exif(b: &[u8], f: &dyn Fn(&[u8]) -> Option<Vec<u8>>) -> Result<Vec<u8>> {
    let (chunks, end) = parse(b)?;
    let mut out = SIGNATURE.to_vec();
    for c in &chunks {
        let d = &b[c.data.clone()];
        if &c.typ == b"eXIf" {
            let ts = crate::exif_tiff_start(d);
            if let Some(t) = f(&d[ts..]) {
                let mut p = d[..ts].to_vec();
                p.extend(t);
                push_chunk(&mut out, b"eXIf", &p);
                continue;
            }
        }
        out.extend_from_slice(&b[c.start..c.end]);
    }
    out.extend_from_slice(&b[end..]);
    Ok(out)
}

pub fn chunk_kinds(b: &[u8]) -> Result<Vec<String>> {
    let (chunks, _) = parse(b)?;
    Ok(chunks
        .iter()
        .map(|c| {
            let d = &b[c.data.clone()];
            let kw = text_chunk(&c.typ, d)
                .map(|t| format!(" \"{}\"", String::from_utf8_lossy(t.keyword)))
                .unwrap_or_default();
            format!(
                "{}{} ({} bytes)",
                String::from_utf8_lossy(&c.typ),
                kw,
                d.len()
            )
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn s12_png_crc32_matches_known_value() {
        // CRC of the IEND chunk type with no data.
        assert_eq!(crc32(&[b"IEND"]), 0xAE42_6082);
    }

    #[test]
    fn s12_png_raw_profile_roundtrip() {
        let data: Vec<u8> = (0u8..=200).collect();
        let enc = encode_raw_profile("exif", &data);
        assert_eq!(decode_raw_profile(&enc), Some(data));
        assert_eq!(decode_raw_profile(b"\nexif\n   10\nzz"), None);
    }

    #[test]
    fn s12_png_rejects_garbage_without_panicking() {
        assert!(parse(b"\x89PNG\r\n\x1a\n\x00\x00").is_err());
        assert!(parse(b"\x89PNG\r\n\x1a\n\xff\xff\xff\xffIDAT").is_err());
    }
}
