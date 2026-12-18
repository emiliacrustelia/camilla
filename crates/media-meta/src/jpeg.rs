//! JPEG: APP1 Exif, APP1 XMP and Extended XMP, APP13 IPTC, and the data
//! after the end marker (S12, DEC-19).
//!
//! The file is read as a list of pieces from SOI to EOI: marker segments,
//! and raw spans (entropy-coded data, standalone markers). Metadata segments
//! are read wherever they sit, between scans too. The strip writes every
//! piece back byte for byte except the metadata segments it edits, and
//! drops everything after EOI.

use std::collections::BTreeMap;
use std::ops::Range;

use crate::{Finding, FindingKind, MetaError, Orientation, StripOptions, iptc, tiff, xmp};

const SOS: u8 = 0xDA;
const EOI: u8 = 0xD9;
const SOI: u8 = 0xD8;
const APP1: u8 = 0xE1;
const APP2: u8 = 0xE2;
const APP13: u8 = 0xED;
const MPF_SIG: &[u8] = b"MPF\0";
const XMP_SIG: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
const XMP_EXT_SIG: &[u8] = b"http://ns.adobe.com/xmp/extension/\0";
/// An Extended XMP chunk header after its signature: a 32-byte GUID, the
/// full length and the chunk's offset.
const XMP_EXT_HEADER: usize = 32 + 4 + 4;
/// The largest payload a marker segment can hold.
const MAX_SEGMENT_PAYLOAD: usize = 0xFFFF - 2;
/// At most this many pieces: a real JPEG has dozens. Without it, a file
/// of empty segments or standalone markers costs about ten times its size
/// in memory (04 M9; phase 13 security review).
const MAX_PIECES: usize = 65_536;

#[derive(Debug)]
enum Piece {
    /// A marker segment with a length: `start` is its first 0xFF (fill bytes
    /// included), `data` its payload after the two length bytes.
    Segment {
        marker: u8,
        start: usize,
        data: Range<usize>,
    },
    /// Bytes copied as they are.
    Raw(Range<usize>),
}

#[derive(Debug)]
struct Layout {
    pieces: Vec<Piece>,
    /// Where the image ends: after EOI, or the end of the data if a scan
    /// runs to the end without one.
    end: usize,
}

/// What a segment holds, by marker and signature.
enum Payload<'a> {
    /// A TIFF payload, after the "Exif\0\0" marker.
    Exif(&'a [u8]),
    /// The main XMP packet.
    Xmp(&'a [u8]),
    /// One chunk of an Extended XMP packet.
    XmpExt,
    /// Photoshop resources, after the "Photoshop 3.0" signature.
    Irb(&'a [u8]),
    Mpf,
    Other,
}

fn payload(marker: u8, d: &[u8]) -> Payload<'_> {
    match marker {
        APP1 if tiff::marker_len(d) == 6 => Payload::Exif(&d[6..]),
        APP1 if d.starts_with(XMP_SIG) => Payload::Xmp(&d[XMP_SIG.len()..]),
        APP1 if d.starts_with(XMP_EXT_SIG) => Payload::XmpExt,
        APP2 if d.starts_with(MPF_SIG) => Payload::Mpf,
        APP13 if d.starts_with(iptc::PHOTOSHOP_SIG) => {
            Payload::Irb(&d[iptc::PHOTOSHOP_SIG.len()..])
        }
        _ => Payload::Other,
    }
}

/// The chunks of one Extended XMP packet.
#[derive(Debug, Default)]
struct Extended {
    full: usize,
    /// (piece index, offset in the packet, chunk data in the file).
    chunks: Vec<(usize, usize, Range<usize>)>,
}

/// Extended XMP packets by GUID. Every chunk of a GUID must agree on the
/// full length, and the chunks must tile the packet exactly.
fn extended(b: &[u8], l: &Layout) -> Result<BTreeMap<[u8; 32], Extended>, MetaError> {
    const BAD: MetaError = MetaError::Malformed("JPEG Extended XMP");
    let mut map: BTreeMap<[u8; 32], Extended> = BTreeMap::new();
    for (i, piece) in l.pieces.iter().enumerate() {
        let Piece::Segment { marker, data, .. } = piece else {
            continue;
        };
        if !matches!(payload(*marker, &b[data.clone()]), Payload::XmpExt) {
            continue;
        }
        let h = data.start + XMP_EXT_SIG.len();
        let head = b
            .get(h..h + XMP_EXT_HEADER)
            .filter(|_| h + XMP_EXT_HEADER <= data.end)
            .ok_or(BAD)?;
        let guid: [u8; 32] = crate::bytes::array_at(head, 0).ok_or(BAD)?;
        let full = crate::bytes::be_u32_at(head, 32).ok_or(BAD)?;
        let off = crate::bytes::be_u32_at(head, 36).ok_or(BAD)?;
        let full = crate::bytes::to_usize(full, "JPEG Extended XMP")?;
        let off = crate::bytes::to_usize(off, "JPEG Extended XMP")?;
        let e = map.entry(guid).or_default();
        if e.chunks.is_empty() {
            e.full = full;
        } else if e.full != full {
            return Err(BAD);
        }
        e.chunks.push((i, off, h + XMP_EXT_HEADER..data.end));
    }
    for e in map.values_mut() {
        if e.full > xmp::MAX_XMP {
            return Err(MetaError::Limit("JPEG Extended XMP"));
        }
        e.chunks.sort_by_key(|c| c.1);
        let mut at = 0;
        for (_, off, r) in &e.chunks {
            if *off != at {
                return Err(BAD);
            }
            at += r.len();
        }
        if at != e.full {
            return Err(BAD);
        }
    }
    Ok(map)
}

/// The packet the chunks make, in offset order. Its length is the sum of
/// the chunks' lengths, bytes already in the file.
fn assemble(b: &[u8], e: &Extended) -> Vec<u8> {
    let mut v = Vec::with_capacity(e.full);
    for (_, _, r) in &e.chunks {
        v.extend_from_slice(&b[r.clone()]);
    }
    v
}

/// Appends `r`, merged into the previous piece when that is raw bytes
/// ending where `r` starts, so runs of standalone markers stay one piece.
fn push_raw(pieces: &mut Vec<Piece>, r: Range<usize>) {
    if let Some(Piece::Raw(last)) = pieces.last_mut()
        && last.end == r.start
    {
        last.end = r.end;
        return;
    }
    pieces.push(Piece::Raw(r));
}

fn has_length(marker: u8) -> bool {
    !matches!(marker, 0x01 | 0xD0..=0xD9)
}

fn parse(b: &[u8]) -> Result<Layout, MetaError> {
    if !b.starts_with(&[0xFF, SOI]) {
        return Err(MetaError::Malformed("JPEG SOI"));
    }
    let mut pieces = vec![Piece::Raw(0..2)];
    let mut p = 2;
    let mut in_scans = false;
    loop {
        if pieces.len() > MAX_PIECES {
            return Err(MetaError::Malformed("JPEG segment count"));
        }
        if p >= b.len() {
            if in_scans {
                // A truncated scan: the image ends with the data.
                return Ok(Layout {
                    pieces,
                    end: b.len(),
                });
            }
            return Err(MetaError::Truncated("JPEG header"));
        }
        if b[p] != 0xFF {
            return Err(MetaError::Malformed("JPEG marker"));
        }
        let start = p;
        while b.get(p) == Some(&0xFF) {
            p += 1;
        }
        let Some(&marker) = b.get(p) else {
            return Err(MetaError::Truncated("JPEG marker"));
        };
        p += 1;
        match marker {
            EOI => {
                pieces.push(Piece::Raw(start..p));
                return Ok(Layout { pieces, end: p });
            }
            SOI | 0x00 => return Err(MetaError::Malformed("JPEG marker")),
            m if !has_length(m) => {
                push_raw(&mut pieces, start..p);
                continue;
            }
            _ => {}
        }
        let len = crate::bytes::be_u16_at(b, p).ok_or(MetaError::Truncated("JPEG segment"))?;
        let len = usize::from(len);
        if len < 2 {
            return Err(MetaError::Malformed("JPEG segment length"));
        }
        let data = p + 2..p + len;
        if data.end > b.len() {
            return Err(MetaError::Truncated("JPEG segment"));
        }
        p = data.end;
        pieces.push(Piece::Segment {
            marker,
            start,
            data,
        });
        if marker == SOS {
            in_scans = true;
            // Entropy-coded data runs to the next 0xFF that isn't a stuffed
            // zero, a restart marker or a fill byte.
            let scan_start = p;
            let mut q = p;
            loop {
                let Some(off) = b.get(q..).and_then(|s| s.iter().position(|&x| x == 0xFF)) else {
                    pieces.push(Piece::Raw(scan_start..b.len()));
                    return Ok(Layout {
                        pieces,
                        end: b.len(),
                    });
                };
                let i = q + off;
                match b.get(i + 1) {
                    None => {
                        pieces.push(Piece::Raw(scan_start..b.len()));
                        return Ok(Layout {
                            pieces,
                            end: b.len(),
                        });
                    }
                    Some(0x00 | 0xD0..=0xD7) => q = i + 2,
                    Some(0xFF) => q = i + 1,
                    Some(_) => {
                        pieces.push(Piece::Raw(scan_start..i));
                        p = i;
                        break;
                    }
                }
            }
        }
    }
}

/// The data after EOI, if it holds anything but zero bytes.
fn trailer(b: &[u8], end: usize) -> Option<&[u8]> {
    let t = b.get(end..)?;
    t.iter().any(|&x| x != 0).then_some(t)
}

pub(crate) fn scan(b: &[u8], out: &mut Vec<Finding>) -> Result<(), MetaError> {
    let l = parse(b)?;
    for piece in &l.pieces {
        let Piece::Segment { marker, data, .. } = piece else {
            continue;
        };
        match payload(*marker, &b[data.clone()]) {
            Payload::Exif(t) => tiff::scan(t, "APP1 Exif", out)?,
            Payload::Xmp(x) => xmp::scan(x, "APP1 XMP", out)?,
            Payload::Irb(r) => iptc::scan_irb(r, "APP13 IPTC", out)?,
            Payload::XmpExt | Payload::Mpf | Payload::Other => {}
        }
    }
    for e in extended(b, &l)?.values() {
        xmp::scan(&assemble(b, e), "APP1 Extended XMP", out)?;
    }
    if let Some(t) = trailer(b, l.end) {
        out.push(Finding {
            kind: FindingKind::Trailer,
            field: "Trailer".into(),
            container: format!("{} bytes after EOI", t.len()),
        });
    }
    Ok(())
}

pub(crate) fn orientation(b: &[u8]) -> Result<Orientation, MetaError> {
    let l = parse(b)?;
    for piece in &l.pieces {
        if let Piece::Segment { marker, data, .. } = piece
            && let Payload::Exif(t) = payload(*marker, &b[data.clone()])
        {
            return Ok(Orientation {
                exif: tiff::orientation(t)?,
                ..Orientation::default()
            });
        }
    }
    Ok(Orientation::default())
}

/// What the strip does with one segment.
enum Edit {
    Keep,
    Drop,
    Replace(Vec<u8>),
}

fn with_prefix(prefix: &[u8], body: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(prefix.len() + body.len());
    v.extend_from_slice(prefix);
    v.extend_from_slice(body);
    v
}

/// The length of every APP13 Photoshop segment and of its resources, for
/// the strip's self-check (DEC-19: IPTC keeps its length).
pub(crate) fn iptc_lengths(b: &[u8]) -> Result<Vec<usize>, MetaError> {
    let l = parse(b)?;
    let mut out = Vec::new();
    for piece in &l.pieces {
        if let Piece::Segment { marker, data, .. } = piece
            && let Payload::Irb(r) = payload(*marker, &b[data.clone()])
        {
            out.push(data.len());
            out.extend(iptc::lengths(r)?);
        }
    }
    Ok(out)
}

pub(crate) fn strip(b: &[u8], opts: StripOptions) -> Result<Vec<u8>, MetaError> {
    let l = parse(b)?;
    // The trailer is always stripped; the MPF index describes its images.
    let drops_trailer = l.end < b.len();
    let mut edits: Vec<Edit> = Vec::with_capacity(l.pieces.len());
    for piece in &l.pieces {
        let edit = match piece {
            Piece::Raw(_) => Edit::Keep,
            Piece::Segment { marker, data, .. } => {
                let d = &b[data.clone()];
                match payload(*marker, d) {
                    Payload::Exif(t) => match tiff::scrub(t, opts)? {
                        Some(new) => Edit::Replace(with_prefix(&d[..6], &new)),
                        None => Edit::Keep,
                    },
                    Payload::Xmp(x) => match xmp::scrub(x, opts)? {
                        Some(new) => Edit::Replace(with_prefix(XMP_SIG, &new)),
                        None => Edit::Keep,
                    },
                    // Same length: values blanked, digest zeroed (DEC-19).
                    Payload::Irb(r) => match iptc::scrub_irb(r, opts)? {
                        Some(new) => Edit::Replace(with_prefix(iptc::PHOTOSHOP_SIG, &new)),
                        None => Edit::Keep,
                    },
                    Payload::Mpf if drops_trailer => Edit::Drop,
                    // Extended XMP is edited as a whole packet below.
                    Payload::XmpExt | Payload::Mpf | Payload::Other => Edit::Keep,
                }
            }
        };
        edits.push(edit);
    }
    // Extended XMP: scrub the whole packet at the same length and write
    // each chunk back with its own header. The main packet's
    // HasExtendedXMP digest goes stale (a known limit).
    for e in extended(b, &l)?.values() {
        let Some(new) = xmp::scrub(&assemble(b, e), opts)? else {
            continue;
        };
        for (i, off, r) in &e.chunks {
            let Some(Piece::Segment { data, .. }) = l.pieces.get(*i) else {
                continue;
            };
            let chunk = new
                .get(*off..*off + r.len())
                .ok_or(MetaError::Malformed("JPEG Extended XMP"))?;
            if let Some(slot) = edits.get_mut(*i) {
                *slot = Edit::Replace(with_prefix(&b[data.start..r.start], chunk));
            }
        }
    }

    let mut out = Vec::with_capacity(l.end);
    for (piece, edit) in l.pieces.iter().zip(edits) {
        match (piece, edit) {
            (_, Edit::Drop) => {}
            (Piece::Raw(r), _) => out.extend_from_slice(&b[r.clone()]),
            (Piece::Segment { start, data, .. }, Edit::Keep) => {
                out.extend_from_slice(&b[*start..data.end]);
            }
            (Piece::Segment { marker, .. }, Edit::Replace(p)) => {
                if p.len() > MAX_SEGMENT_PAYLOAD {
                    return Err(MetaError::Limit("JPEG segment"));
                }
                // p.len() + 2 <= 0xFFFF, checked above.
                let len =
                    u16::try_from(p.len() + 2).map_err(|_| MetaError::Limit("JPEG segment"))?;
                out.extend_from_slice(&[0xFF, *marker]);
                out.extend_from_slice(&len.to_be_bytes());
                out.extend_from_slice(&p);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 04 M9 (phase 13 security review): a run of standalone markers is one
    /// piece, and a file of empty segments past the cap is refused, so a
    /// parse never costs memory out of proportion to a real file.
    #[test]
    fn m9_jpeg_pieces_stay_few() {
        let mut b = vec![0xFF, SOI];
        for _ in 0..100_000 {
            b.extend_from_slice(&[0xFF, 0xD0]);
        }
        b.extend_from_slice(&[0xFF, EOI]);
        let l = parse(&b).expect("standalone markers parse");
        assert_eq!(
            l.pieces.len(),
            2,
            "SOI and the markers are one run, then EOI"
        );
        let mut b = vec![0xFF, SOI];
        for _ in 0..=MAX_PIECES {
            b.extend_from_slice(&[0xFF, 0xE1, 0x00, 0x02]);
        }
        b.extend_from_slice(&[0xFF, EOI]);
        assert_eq!(
            parse(&b).err(),
            Some(MetaError::Malformed("JPEG segment count"))
        );
    }

    #[test]
    fn m9_jpeg_garbage_is_an_error() {
        assert_eq!(parse(b"").err(), Some(MetaError::Malformed("JPEG SOI")));
        assert_eq!(
            parse(&[0xFF, 0xD8]).err(),
            Some(MetaError::Truncated("JPEG header"))
        );
        assert_eq!(
            parse(&[0xFF, 0xD8, 0xFF, 0xE1, 0xFF, 0xFF]).err(),
            Some(MetaError::Truncated("JPEG segment"))
        );
        assert_eq!(
            parse(&[0xFF, 0xD8, 0xFF, 0xE1, 0x00, 0x01]).err(),
            Some(MetaError::Malformed("JPEG segment length"))
        );
        assert_eq!(
            parse(&[0xFF, 0xD8, 0x00]).err(),
            Some(MetaError::Malformed("JPEG marker"))
        );
        assert_eq!(
            parse(&[0xFF, 0xD8, 0xFF, 0xFF]).err(),
            Some(MetaError::Truncated("JPEG marker"))
        );
    }

    #[test]
    fn d10_jpeg_scan_data_with_markers_is_walked_to_eoi() {
        // SOS with stuffed zeros, a restart marker and fill bytes, then EOI
        // and a trailer.
        let b = [
            0xFF, 0xD8, 0xFF, 0xDA, 0x00, 0x02, 0x12, 0xFF, 0x00, 0x34, 0xFF, 0xD0, 0x56, 0xFF,
            0xFF, 0xD9, 0xAA,
        ];
        let l = parse(&b).expect("parse");
        assert_eq!(l.end, b.len() - 1);
        assert_eq!(trailer(&b, l.end), Some(&[0xAA][..]));
        // An all-zero trailer is not a finding.
        let mut z = b.to_vec();
        z[16] = 0;
        assert_eq!(trailer(&z, l.end), None);
    }
}
