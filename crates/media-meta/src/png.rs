//! PNG: `eXIf`, the `XML:com.adobe.xmp` text chunk, ImageMagick "Raw
//! profile type" text chunks, and the `Author` and `Copyright` keywords
//! (S12, DEC-19, 04 M12(b)).
//!
//! Text chunks are read wherever they sit, before or after `IDAT`, and
//! compressed ones are inflated (under the caps in [`crate::zlib`]). The
//! strip copies every chunk it doesn't edit byte for byte, `IDAT`
//! included; an edited chunk keeps its type and header fields, gets a fresh
//! CRC, and is compressed again if it was compressed, so its size can
//! change. Raw profiles keep their payload length (DEC-19) and are edited
//! digit by digit, so their text layout stays the same.

use std::borrow::Cow;
use std::ops::Range;

use crate::zlib::{self, Budget};
use crate::{Finding, FindingKind, MetaError, Orientation, StripOptions, iptc, tiff, xmp};

const XMP_KEYWORD: &[u8] = b"XML:com.adobe.xmp";
const RAW_PROFILE: &[u8] = b"Raw profile type ";
/// The APP1 XMP signature, which an ImageMagick "APP1" profile may hold.
const XMP_SIG: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
/// The largest chunk length PNG allows.
const MAX_CHUNK: usize = 0x7FFF_FFFF;
/// The largest decoded raw profile: 16 MiB.
const MAX_PROFILE: usize = 16 << 20;
/// At most this many chunks, far above a real file's (04 M9).
const MAX_CHUNKS: usize = 1 << 20;

#[derive(Debug)]
struct Chunk {
    typ: [u8; 4],
    start: usize,
    data: Range<usize>,
    end: usize,
}

/// The chunks up to and including `IEND`, and where `IEND` ends.
fn parse(b: &[u8]) -> Result<(Vec<Chunk>, usize), MetaError> {
    if !b.starts_with(crate::PNG_SIGNATURE) {
        return Err(MetaError::Malformed("PNG signature"));
    }
    let mut chunks = Vec::new();
    let mut p = crate::PNG_SIGNATURE.len();
    loop {
        if chunks.len() >= MAX_CHUNKS {
            return Err(MetaError::Malformed("PNG chunk count"));
        }
        let len = crate::bytes::be_u32_at(b, p).ok_or(MetaError::Truncated("PNG chunk"))?;
        let len = crate::bytes::to_usize(len, "PNG chunk length")?;
        if len > MAX_CHUNK {
            return Err(MetaError::Malformed("PNG chunk length"));
        }
        let typ: [u8; 4] =
            crate::bytes::array_at(b, p + 4).ok_or(MetaError::Truncated("PNG chunk"))?;
        let data = p + 8..p + 8 + len;
        let end = data.end + 4;
        if end > b.len() {
            return Err(MetaError::Truncated("PNG chunk"));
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

const CRC_TABLE: [u32; 256] = {
    let mut t = [0u32; 256];
    let mut n = 0;
    while n < 256 {
        let mut c = n as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
            k += 1;
        }
        t[n] = c;
        n += 1;
    }
    t
};

/// The PNG chunk CRC (ISO 3309 CRC-32) over the type and data.
fn crc32(typ: &[u8], data: &[u8]) -> u32 {
    let mut c = !0u32;
    for &x in typ.iter().chain(data) {
        c = CRC_TABLE[usize::from((c as u8) ^ x)] ^ (c >> 8);
    }
    !c
}

fn push_chunk(out: &mut Vec<u8>, typ: &[u8; 4], data: &[u8]) -> Result<(), MetaError> {
    if data.len() > MAX_CHUNK {
        return Err(MetaError::Limit("PNG chunk"));
    }
    let len = u32::try_from(data.len()).map_err(|_| MetaError::Limit("PNG chunk"))?;
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(typ);
    out.extend_from_slice(data);
    out.extend_from_slice(&crc32(typ, data).to_be_bytes());
    Ok(())
}

/// A text chunk split into its header (keyword and the fields before the
/// text) and its text, which may be compressed.
struct Text<'a> {
    keyword: &'a [u8],
    header: &'a [u8],
    body: &'a [u8],
    /// The compression method, when the text is compressed.
    compressed: Option<u8>,
}

/// Splits `tEXt`, `zTXt` and `iTXt`. Anything else, or a header without its
/// NULs, is not a text chunk this crate reads.
fn text<'a>(typ: &[u8; 4], d: &'a [u8]) -> Option<Text<'a>> {
    let nul = d.iter().position(|&x| x == 0)?;
    let keyword = &d[..nul];
    let (at, compressed) = match typ {
        b"tEXt" => (nul + 1, None),
        b"zTXt" => (nul + 2, Some(*d.get(nul + 1)?)),
        b"iTXt" => {
            let flag = *d.get(nul + 1)?;
            let method = *d.get(nul + 2)?;
            let mut p = nul + 3;
            p += d.get(p..)?.iter().position(|&x| x == 0)? + 1;
            p += d.get(p..)?.iter().position(|&x| x == 0)? + 1;
            (p, (flag != 0).then_some(method))
        }
        _ => return None,
    };
    Some(Text {
        keyword,
        header: d.get(..at)?,
        body: d.get(at..)?,
        compressed,
    })
}

/// The text, inflated if needed. Compression method 0 (zlib) is the only
/// one PNG defines.
fn content<'a>(t: &Text<'a>, budget: &mut Budget) -> Result<Cow<'a, [u8]>, MetaError> {
    match t.compressed {
        None => Ok(Cow::Borrowed(t.body)),
        Some(0) => budget.inflate(t.body).map(Cow::Owned),
        Some(_) => Err(MetaError::Unsupported("PNG text compression method")),
    }
}

/// The chunk data with a new text, compressed again if it was.
fn with_text(t: &Text<'_>, new_text: &[u8]) -> Result<Vec<u8>, MetaError> {
    let body = if t.compressed.is_some() {
        Cow::Owned(zlib::deflate(new_text)?)
    } else {
        Cow::Borrowed(new_text)
    };
    Ok([t.header, &body].concat())
}

/// What a raw profile holds, by the keyword after "Raw profile type ".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Profile {
    Exif,
    App1,
    Xmp,
    Iptc,
    Other,
}

impl Profile {
    fn of(keyword: &[u8]) -> Option<(Profile, &'static str)> {
        let kind = keyword.strip_prefix(RAW_PROFILE)?;
        Some(match kind.to_ascii_lowercase().as_slice() {
            b"exif" => (Profile::Exif, "Raw profile type exif"),
            b"app1" => (Profile::App1, "Raw profile type APP1"),
            b"xmp" => (Profile::Xmp, "Raw profile type xmp"),
            b"iptc" => (Profile::Iptc, "Raw profile type iptc"),
            b"8bim" => (Profile::Iptc, "Raw profile type 8bim"),
            _ => (Profile::Other, ""),
        })
    }
}

/// Decodes an ImageMagick raw profile: `\n<name>\n<length>\n<hex…>`.
fn decode_raw(text: &[u8]) -> Result<Vec<u8>, MetaError> {
    const BAD: MetaError = MetaError::Malformed("PNG raw profile");
    let s = text.iter().position(|&c| c != b'\n').ok_or(BAD)?;
    let name_end = s + text[s..].iter().position(|&c| c == b'\n').ok_or(BAD)?;
    let len_start = name_end + 1;
    let len_end = len_start
        + text[len_start..]
            .iter()
            .position(|&c| c == b'\n')
            .ok_or(BAD)?;
    let digits = std::str::from_utf8(&text[len_start..len_end]).map_err(|_| BAD)?;
    let len: usize = digits.trim().parse().map_err(|_| BAD)?;
    if len > MAX_PROFILE {
        return Err(MetaError::Limit("PNG raw profile"));
    }
    let hex = &text[len_end + 1..];
    // Two digits per byte at least: checked before allocating.
    if hex.len() < 2 * len {
        return Err(MetaError::Truncated("PNG raw profile"));
    }
    let mut out = Vec::with_capacity(len);
    let mut high: Option<u8> = None;
    for &c in hex {
        if out.len() == len {
            break;
        }
        let nibble = match c {
            b'0'..=b'9' => c - b'0',
            b'a'..=b'f' => c - b'a' + 10,
            b'A'..=b'F' => c - b'A' + 10,
            b' ' | b'\t' | b'\r' | b'\n' => continue,
            _ => return Err(BAD),
        };
        match high.take() {
            None => high = Some(nibble),
            Some(h) => out.push((h << 4) | nibble),
        }
    }
    if out.len() != len {
        return Err(MetaError::Truncated("PNG raw profile"));
    }
    Ok(out)
}

/// The profile text with `payload` (as long as the old one) written over
/// the old hex digits, so the layout stays the same.
fn rewrite_raw(text: &[u8], payload: &[u8]) -> Vec<u8> {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = text.to_vec();
    // The hex starts after the line that holds the length: the second line
    // break after the first non-empty line starts.
    let mut breaks = 0;
    let mut seen_text = false;
    let mut start = out.len();
    for (i, &c) in text.iter().enumerate() {
        if c != b'\n' {
            seen_text = true;
        } else if seen_text {
            breaks += 1;
            if breaks == 2 {
                start = i + 1;
                break;
            }
        }
    }
    let mut nibbles = payload.iter().flat_map(|&x| [x >> 4, x & 0xF]);
    for c in out.iter_mut().skip(start) {
        if c.is_ascii_hexdigit() {
            match nibbles.next() {
                Some(n) => *c = HEX[usize::from(n)],
                None => break,
            }
        }
    }
    out
}

/// What a decoded raw profile's payload is, for scanning and scrubbing.
enum Inner {
    /// A TIFF payload after `n` marker bytes.
    Exif(usize),
    /// An XMP packet after `n` signature bytes.
    Xmp(usize),
    Iptc,
    None,
}

fn inner(profile: Profile, payload: &[u8]) -> Inner {
    match profile {
        Profile::Exif => Inner::Exif(tiff::marker_len(payload)),
        Profile::App1 if payload.starts_with(XMP_SIG) => Inner::Xmp(XMP_SIG.len()),
        Profile::App1 => Inner::Exif(tiff::marker_len(payload)),
        Profile::Xmp => Inner::Xmp(0),
        Profile::Iptc => Inner::Iptc,
        Profile::Other => Inner::None,
    }
}

fn type_name(typ: &[u8; 4]) -> &'static str {
    match typ {
        b"tEXt" => "tEXt",
        b"zTXt" => "zTXt",
        _ => "iTXt",
    }
}

pub(crate) fn scan(b: &[u8], out: &mut Vec<Finding>) -> Result<(), MetaError> {
    let (chunks, _) = parse(b)?;
    let mut budget = Budget::new();
    for c in &chunks {
        let d = &b[c.data.clone()];
        if &c.typ == b"eXIf" {
            tiff::scan(&d[tiff::marker_len(d)..], "eXIf", out)?;
            continue;
        }
        let Some(t) = text(&c.typ, d) else {
            continue;
        };
        let typ = type_name(&c.typ);
        if t.keyword == XMP_KEYWORD {
            xmp::scan(&content(&t, &mut budget)?, &format!("{typ} XMP"), out)?;
        } else if let Some((profile, name)) = Profile::of(t.keyword)
            && profile != Profile::Other
        {
            let payload = decode_raw(&content(&t, &mut budget)?)?;
            let container = format!("{typ} {name}");
            match inner(profile, &payload) {
                Inner::Exif(n) => tiff::scan(&payload[n..], &container, out)?,
                Inner::Xmp(n) => xmp::scan(&payload[n..], &container, out)?,
                Inner::Iptc => iptc::scan_any(&payload, &container, out)?,
                Inner::None => {}
            }
        } else if let Some(name) = author_keyword(t.keyword) {
            out.push(Finding {
                kind: FindingKind::AuthorCredit,
                field: format!("PNG {name}"),
                container: typ.to_string(),
            });
        }
    }
    Ok(())
}

fn author_keyword(keyword: &[u8]) -> Option<&'static str> {
    match keyword {
        b"Author" => Some("Author"),
        b"Copyright" => Some("Copyright"),
        _ => None,
    }
}

/// The decoded length of every IPTC raw profile and of its resources, for
/// the strip's self-check (DEC-19: IPTC keeps its length).
pub(crate) fn iptc_lengths(b: &[u8]) -> Result<Vec<usize>, MetaError> {
    let (chunks, _) = parse(b)?;
    let mut budget = Budget::new();
    let mut out = Vec::new();
    for c in &chunks {
        if let Some(t) = text(&c.typ, &b[c.data.clone()])
            && let Some((Profile::Iptc, _)) = Profile::of(t.keyword)
        {
            let payload = decode_raw(&content(&t, &mut budget)?)?;
            out.push(payload.len());
            out.extend(iptc::lengths_any(&payload)?);
        }
    }
    Ok(out)
}

/// The first `eXIf` chunk's orientation, which is the one browsers apply.
pub(crate) fn orientation(b: &[u8]) -> Result<Orientation, MetaError> {
    let (chunks, _) = parse(b)?;
    let Some(c) = chunks.iter().find(|c| &c.typ == b"eXIf") else {
        return Ok(Orientation::default());
    };
    let d = &b[c.data.clone()];
    Ok(Orientation {
        exif: tiff::orientation(&d[tiff::marker_len(d)..])?,
        ..Orientation::default()
    })
}

/// What the strip does with one chunk.
enum Plan {
    Keep,
    Drop,
    Data(Vec<u8>),
}

fn prefixed(prefix: &[u8], body: Option<Vec<u8>>) -> Option<Vec<u8>> {
    body.map(|v| [prefix, &v].concat())
}

pub(crate) fn strip(b: &[u8], opts: StripOptions) -> Result<Vec<u8>, MetaError> {
    let (chunks, end) = parse(b)?;
    let mut budget = Budget::new();
    let mut out = Vec::with_capacity(b.len());
    out.extend_from_slice(crate::PNG_SIGNATURE);
    for c in &chunks {
        let d = &b[c.data.clone()];
        let plan = if &c.typ == b"eXIf" {
            let n = tiff::marker_len(d);
            match prefixed(&d[..n], tiff::scrub(&d[n..], opts)?) {
                Some(new) => Plan::Data(new),
                None => Plan::Keep,
            }
        } else if let Some(t) = text(&c.typ, d) {
            if t.keyword == XMP_KEYWORD {
                match xmp::scrub(&content(&t, &mut budget)?, opts)? {
                    Some(new) => Plan::Data(with_text(&t, &new)?),
                    None => Plan::Keep,
                }
            } else if let Some((profile, _)) = Profile::of(t.keyword)
                && profile != Profile::Other
            {
                let raw = content(&t, &mut budget)?;
                let payload = decode_raw(&raw)?;
                let new = match inner(profile, &payload) {
                    Inner::Exif(n) => prefixed(&payload[..n], tiff::scrub(&payload[n..], opts)?),
                    Inner::Xmp(n) => prefixed(&payload[..n], xmp::scrub(&payload[n..], opts)?),
                    Inner::Iptc => iptc::scrub_any(&payload, opts)?,
                    Inner::None => None,
                };
                // Every scrub keeps the payload's length (DEC-19), so the
                // profile is rewritten digit by digit.
                match new {
                    Some(new) if new.len() == payload.len() => {
                        Plan::Data(with_text(&t, &rewrite_raw(&raw, &new))?)
                    }
                    Some(_) => return Err(MetaError::StripCheck("PNG raw profile length")),
                    None => Plan::Keep,
                }
            } else if author_keyword(t.keyword).is_some() && opts.author_credit {
                Plan::Drop
            } else {
                Plan::Keep
            }
        } else {
            Plan::Keep
        };
        match plan {
            Plan::Keep => out.extend_from_slice(&b[c.start..c.end]),
            Plan::Drop => {}
            Plan::Data(data) => push_chunk(&mut out, &c.typ, &data)?,
        }
    }
    // Anything after IEND is copied as it is (not scanned).
    out.extend_from_slice(&b[end..]);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 04 M9 (phase 13 security review): a file of more empty chunks than
    /// the cap is refused before its list grows further.
    #[test]
    fn m9_png_chunk_count_is_capped() {
        let mut b = crate::PNG_SIGNATURE.to_vec();
        for _ in 0..=MAX_CHUNKS {
            b.extend_from_slice(&[0, 0, 0, 0, b't', b'E', b'X', b't', 0, 0, 0, 0]);
        }
        assert_eq!(
            parse(&b).err(),
            Some(MetaError::Malformed("PNG chunk count"))
        );
    }

    /// A raw profile text in ImageMagick's layout.
    fn encode_raw(name_line: &[u8], payload: &[u8]) -> Vec<u8> {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut out =
            Vec::with_capacity(name_line.len() + 16 + payload.len() * 2 + payload.len() / 36 + 2);
        out.push(b'\n');
        out.extend_from_slice(name_line);
        out.extend_from_slice(format!("\n{:8}\n", payload.len()).as_bytes());
        for line in payload.chunks(36) {
            for &x in line {
                out.push(HEX[usize::from(x >> 4)]);
                out.push(HEX[usize::from(x & 0xF)]);
            }
            out.push(b'\n');
        }
        out
    }

    /// The profile's name line (its first non-empty line).
    fn name_line(text: &[u8]) -> &[u8] {
        let s = text.iter().position(|&c| c != b'\n').unwrap_or(text.len());
        let e = text[s..]
            .iter()
            .position(|&c| c == b'\n')
            .map_or(text.len(), |i| s + i);
        &text[s..e]
    }

    #[test]
    fn dec19_png_crc32_matches_known_values() {
        assert_eq!(crc32(b"IEND", b""), 0xAE42_6082);
        assert_eq!(crc32(b"", b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn dec19_png_raw_profile_roundtrip_and_in_place_rewrite() {
        let data: Vec<u8> = (0u8..=200).collect();
        let enc = encode_raw(b"exif", &data);
        assert!(enc.starts_with(b"\nexif\n     201\n"));
        assert_eq!(decode_raw(&enc), Ok(data.clone()));
        let other: Vec<u8> = data.iter().map(|x| x ^ 0x5A).collect();
        let rew = rewrite_raw(&enc, &other);
        assert_eq!(rew.len(), enc.len());
        assert_eq!(decode_raw(&rew), Ok(other));
        assert_eq!(name_line(&enc), b"exif");
    }

    #[test]
    fn m9_png_raw_profile_garbage_is_an_error() {
        assert_eq!(
            decode_raw(b"\nexif\n   10\nzz"),
            Err(MetaError::Truncated("PNG raw profile"))
        );
        assert_eq!(
            decode_raw(b"\nexif\n   2\nzzzz"),
            Err(MetaError::Malformed("PNG raw profile"))
        );
        assert_eq!(
            decode_raw(b"\nexif\n99999999999\n"),
            Err(MetaError::Limit("PNG raw profile"))
        );
        assert_eq!(
            decode_raw(b"\nexif\nlots\n00"),
            Err(MetaError::Malformed("PNG raw profile"))
        );
        assert_eq!(
            decode_raw(b""),
            Err(MetaError::Malformed("PNG raw profile"))
        );
    }

    #[test]
    fn m9_png_garbage_is_an_error() {
        assert_eq!(
            parse(b"\x89PNG\r\n\x1a\n\x00\x00").err(),
            Some(MetaError::Truncated("PNG chunk"))
        );
        assert_eq!(
            parse(b"\x89PNG\r\n\x1a\n\x7f\xff\xff\xffIDAT").err(),
            Some(MetaError::Truncated("PNG chunk"))
        );
        assert_eq!(
            parse(b"\x89PNG\r\n\x1a\n\xff\xff\xff\xffIDAT").err(),
            Some(MetaError::Malformed("PNG chunk length"))
        );
        // No IEND.
        let mut b = crate::PNG_SIGNATURE.to_vec();
        push_chunk(&mut b, b"IHDR", &[0; 13]).expect("chunk");
        assert_eq!(parse(&b).err(), Some(MetaError::Truncated("PNG chunk")));
        assert!(text(b"tEXt", b"no nul").is_none());
        assert!(text(b"iTXt", b"key\0\x01").is_none());
    }
}
