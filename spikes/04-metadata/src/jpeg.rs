//! JPEG segment reader and rewriter (S12). Only the marker segments before
//! the first SOS are touched; everything from the first SOS on (scans,
//! tables between scans, EOI and any trailer) is copied byte for byte.

use std::collections::BTreeMap;
use std::ops::Range;

use crate::{Approach, Edit, Error, Finding, Kind, Orientation, Policy, Result, iptc, tiff};

pub const EXIF_SIG: &[u8] = b"Exif\0\0";
pub const XMP_SIG: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
pub const XMP_EXT_SIG: &[u8] = b"http://ns.adobe.com/xmp/extension/\0";
const APP1: u8 = 0xE1;
const APP13: u8 = 0xED;
const SOS: u8 = 0xDA;
const EOI: u8 = 0xD9;
const MAX_PAYLOAD: usize = 65533;

#[derive(Debug, Clone)]
pub struct Segment {
    pub marker: u8,
    /// Position of the 0xFF that starts the marker.
    pub start: usize,
    /// Payload, after the two length bytes.
    pub data: Range<usize>,
}

#[derive(Debug, Clone)]
pub struct Layout {
    pub header: Vec<Segment>,
    /// Position of the first SOS marker.
    pub scan_start: usize,
    /// End of the EOI marker, if found.
    pub eoi_end: Option<usize>,
}

impl Layout {
    pub fn scan_bytes<'a>(&self, b: &'a [u8]) -> &'a [u8] {
        &b[self.scan_start..self.eoi_end.unwrap_or(b.len())]
    }
    pub fn trailer<'a>(&self, b: &'a [u8]) -> &'a [u8] {
        &b[self.eoi_end.unwrap_or(b.len())..]
    }
}

fn has_length(marker: u8) -> bool {
    !matches!(marker, 0x01 | 0xD0..=0xD9)
}

pub fn parse(b: &[u8]) -> Result<Layout> {
    if !b.starts_with(&[0xFF, 0xD8]) {
        return Err(Error("JPEG: no SOI".into()));
    }
    let mut header = Vec::new();
    let mut p = 2;
    let scan_start = loop {
        if b.get(p) != Some(&0xFF) {
            return Err(Error(format!("JPEG: expected marker at {p}")));
        }
        let start = p;
        while b.get(p) == Some(&0xFF) {
            p += 1;
        }
        let marker = *b.get(p).ok_or(Error("JPEG: truncated".into()))?;
        p += 1;
        if marker == SOS {
            break start;
        }
        if marker == EOI {
            return Err(Error("JPEG: EOI before SOS".into()));
        }
        if !has_length(marker) {
            continue;
        }
        let len = b
            .get(p..p + 2)
            .map(|s| u16::from_be_bytes([s[0], s[1]]) as usize)
            .ok_or(Error("JPEG: truncated length".into()))?;
        if len < 2 || p + len > b.len() {
            return Err(Error("JPEG: bad segment length".into()));
        }
        header.push(Segment {
            marker,
            start,
            data: p + 2..p + len,
        });
        p += len;
    };
    Ok(Layout {
        header,
        scan_start,
        eoi_end: find_eoi(b, scan_start),
    })
}

/// Walks scans and the segments between them up to EOI.
fn find_eoi(b: &[u8], mut p: usize) -> Option<usize> {
    loop {
        // At a marker.
        while b.get(p) == Some(&0xFF) && b.get(p + 1) == Some(&0xFF) {
            p += 1;
        }
        if b.get(p) != Some(&0xFF) {
            return None;
        }
        let marker = *b.get(p + 1)?;
        if marker == EOI {
            return Some(p + 2);
        }
        if !has_length(marker) {
            p += 2;
            continue;
        }
        let len = u16::from_be_bytes([*b.get(p + 2)?, *b.get(p + 3)?]) as usize;
        p += 2 + len;
        if marker == SOS {
            // Entropy-coded data until a marker that isn't a stuffed zero
            // or a restart marker.
            loop {
                let q = p + b.get(p..)?.iter().position(|&x| x == 0xFF)?;
                match *b.get(q + 1)? {
                    0x00 | 0xD0..=0xD7 => p = q + 2,
                    0xFF => p = q + 1,
                    _ => {
                        p = q;
                        break;
                    }
                }
            }
        }
    }
}

fn starts(b: &[u8], s: &Segment, sig: &[u8]) -> bool {
    b[s.data.clone()].starts_with(sig)
}

/// Reassembles Extended XMP by GUID: (guid, full length, chunks of
/// (segment index, offset, data range)).
type ExtChunks = BTreeMap<Vec<u8>, (usize, Vec<(usize, usize, Range<usize>)>)>;

fn extended_xmp(b: &[u8], l: &Layout) -> ExtChunks {
    let mut map: ExtChunks = BTreeMap::new();
    for (i, s) in l.header.iter().enumerate() {
        if s.marker != APP1 || !starts(b, s, XMP_EXT_SIG) {
            continue;
        }
        let d = s.data.start + XMP_EXT_SIG.len();
        if d + 40 > s.data.end {
            continue;
        }
        let guid = b[d..d + 32].to_vec();
        let full = u32::from_be_bytes([b[d + 32], b[d + 33], b[d + 34], b[d + 35]]) as usize;
        let off = u32::from_be_bytes([b[d + 36], b[d + 37], b[d + 38], b[d + 39]]) as usize;
        let e = map.entry(guid).or_insert((full, Vec::new()));
        e.1.push((i, off, d + 40..s.data.end));
    }
    map
}

fn assemble(b: &[u8], full: usize, chunks: &[(usize, usize, Range<usize>)]) -> Option<Vec<u8>> {
    if full > 16 << 20 {
        return None;
    }
    let mut v = vec![0u8; full];
    for (_, off, r) in chunks {
        let end = off.checked_add(r.len())?;
        v.get_mut(*off..end)?.copy_from_slice(&b[r.clone()]);
    }
    Some(v)
}

pub fn detect(b: &[u8]) -> Result<Vec<Finding>> {
    let l = parse(b)?;
    let mut out = Vec::new();
    for s in &l.header {
        let d = &b[s.data.clone()];
        if s.marker == APP1 && d.starts_with(b"Exif\0") {
            out.extend(crate::scan_exif_payload(d, "JPEG APP1 Exif"));
        } else if s.marker == APP1 && d.starts_with(XMP_SIG) {
            out.extend(crate::scan_xmp_payload(
                &d[XMP_SIG.len()..],
                "JPEG APP1 XMP",
            ));
        } else if s.marker == APP13 && d.starts_with(iptc::PHOTOSHOP_SIG) {
            match iptc::scan_irb(&d[iptc::PHOTOSHOP_SIG.len()..], "JPEG APP13 IPTC") {
                Ok(f) => out.extend(f),
                Err(e) => out.push(Finding {
                    kind: Kind::Unparsed,
                    field: e.to_string(),
                    container: "JPEG APP13".into(),
                }),
            }
        }
    }
    for (full, chunks) in extended_xmp(b, &l).values() {
        match assemble(b, *full, chunks) {
            Some(x) => out.extend(crate::scan_xmp_payload(&x, "JPEG APP1 ExtendedXMP")),
            None => out.push(Finding {
                kind: Kind::Unparsed,
                field: "ExtendedXMP (bad chunks)".into(),
                container: "JPEG APP1 ExtendedXMP".into(),
            }),
        }
    }
    let t = l.trailer(b);
    if !t.is_empty() {
        out.push(Finding {
            kind: Kind::Trailer,
            field: format!(
                "{} bytes after EOI (MPF images, motion photo, ...)",
                t.len()
            ),
            container: "JPEG trailer".into(),
        });
    }
    Ok(out)
}

pub fn orientation(b: &[u8]) -> Result<Orientation> {
    let l = parse(b)?;
    let exif = l
        .header
        .iter()
        .find(|s| s.marker == APP1 && starts(b, s, b"Exif\0"))
        .and_then(|s| crate::exif_payload_orientation(&b[s.data.clone()]));
    Ok(Orientation {
        exif,
        ..Orientation::default()
    })
}

fn push_segment(out: &mut Vec<u8>, marker: u8, payload: &[u8]) -> Result<()> {
    if payload.len() > MAX_PAYLOAD {
        return Err(Error("JPEG: segment payload too large".into()));
    }
    out.extend_from_slice(&[0xFF, marker]);
    out.extend_from_slice(&((payload.len() + 2) as u16).to_be_bytes());
    out.extend_from_slice(payload);
    Ok(())
}

fn with_sig(sig: &[u8], body: &[u8]) -> Vec<u8> {
    let mut v = sig.to_vec();
    v.extend_from_slice(body);
    v
}

pub fn strip(b: &[u8], approach: Approach, policy: &Policy) -> Result<Vec<u8>> {
    let l = parse(b)?;
    // New payload per header segment: None = drop, Some(bytes) = write.
    let mut payloads: Vec<Option<Vec<u8>>> = l
        .header
        .iter()
        .map(|s| Some(b[s.data.clone()].to_vec()))
        .collect();

    match approach {
        Approach::Scrub => {
            for (i, s) in l.header.iter().enumerate() {
                let d = &b[s.data.clone()];
                if s.marker == APP1 && d.starts_with(b"Exif\0") {
                    match crate::scrub_exif_payload(d, policy) {
                        Edit::Keep => {}
                        Edit::Replace(v) => payloads[i] = Some(v),
                        Edit::Remove => payloads[i] = None,
                    }
                } else if s.marker == APP1 && d.starts_with(XMP_SIG) {
                    match crate::scrub_xmp_payload(&d[XMP_SIG.len()..], policy) {
                        Edit::Keep => {}
                        Edit::Replace(v) => payloads[i] = Some(with_sig(XMP_SIG, &v)),
                        Edit::Remove => payloads[i] = None,
                    }
                } else if s.marker == APP13 && d.starts_with(iptc::PHOTOSHOP_SIG) {
                    match iptc::scrub_irb(&d[iptc::PHOTOSHOP_SIG.len()..], policy) {
                        Ok(None) => {}
                        Ok(Some(v)) => payloads[i] = Some(with_sig(iptc::PHOTOSHOP_SIG, &v)),
                        Err(_) => payloads[i] = None,
                    }
                }
            }
            // Extended XMP: scrub the reassembled packet (same length) and
            // write each chunk back at its offset. The main packet's
            // xmpNote:HasExtendedXMP MD5 no longer matches (S12 limit).
            for (full, chunks) in extended_xmp(b, &l).values() {
                let Some(x) = assemble(b, *full, chunks) else {
                    for (i, _, _) in chunks {
                        payloads[*i] = None;
                    }
                    continue;
                };
                match crate::scrub_xmp_payload(&x, policy) {
                    Edit::Keep => {}
                    Edit::Replace(v) => {
                        for (i, off, r) in chunks {
                            let s = &l.header[*i];
                            let head = &b[s.data.start..r.start];
                            let mut p = head.to_vec();
                            p.extend_from_slice(&v[*off..*off + r.len()]);
                            payloads[*i] = Some(p);
                        }
                    }
                    Edit::Remove => {
                        for (i, _, _) in chunks {
                            payloads[*i] = None;
                        }
                    }
                }
            }
        }
        Approach::Replace => {
            let mut orient = None;
            let mut le = false;
            let mut first_exif = None;
            for (i, s) in l.header.iter().enumerate() {
                let d = &b[s.data.clone()];
                let is_exif = s.marker == APP1 && d.starts_with(b"Exif\0");
                let is_xmp =
                    s.marker == APP1 && (d.starts_with(XMP_SIG) || d.starts_with(XMP_EXT_SIG));
                let is_irb = s.marker == APP13 && d.starts_with(iptc::PHOTOSHOP_SIG);
                if is_exif && first_exif.is_none() {
                    first_exif = Some(i);
                    orient = crate::exif_payload_orientation(d);
                    le = crate::exif_payload_little_endian(d);
                }
                if is_exif || is_xmp || is_irb {
                    payloads[i] = None;
                }
            }
            if let (Some(i), Some(o)) = (first_exif, orient) {
                payloads[i] = Some(with_sig(EXIF_SIG, &tiff::minimal_exif(o, le)));
            }
        }
    }

    let mut out = Vec::with_capacity(b.len());
    out.extend_from_slice(&[0xFF, 0xD8]);
    for (s, p) in l.header.iter().zip(payloads) {
        match p {
            None => {}
            Some(p) if p == b[s.data.clone()] => out.extend_from_slice(&b[s.start..s.data.end]),
            Some(p) => push_segment(&mut out, s.marker, &p)?,
        }
    }
    out.extend_from_slice(&b[l.scan_start..]);
    Ok(out)
}

/// Replaces the TIFF part of every APP1 Exif segment with `f(tiff)`, for
/// the crate comparison (kamadak-exif rebuild).
pub fn map_exif(b: &[u8], f: &dyn Fn(&[u8]) -> Option<Vec<u8>>) -> Result<Vec<u8>> {
    let l = parse(b)?;
    let mut out = vec![0xFF, 0xD8];
    for s in &l.header {
        let d = &b[s.data.clone()];
        if s.marker == APP1 && d.starts_with(b"Exif\0") {
            let ts = crate::exif_tiff_start(d);
            if let Some(t) = f(&d[ts..]) {
                let mut p = d[..ts].to_vec();
                p.extend(t);
                push_segment(&mut out, s.marker, &p)?;
                continue;
            }
        }
        out.extend_from_slice(&b[s.start..s.data.end]);
    }
    out.extend_from_slice(&b[l.scan_start..]);
    Ok(out)
}

/// Lists the header segments, for reports.
pub fn segment_kinds(b: &[u8]) -> Result<Vec<String>> {
    let l = parse(b)?;
    Ok(l.header
        .iter()
        .map(|s| {
            let d = &b[s.data.clone()];
            let what = if d.starts_with(b"Exif\0") {
                " Exif"
            } else if d.starts_with(XMP_SIG) {
                " XMP"
            } else if d.starts_with(XMP_EXT_SIG) {
                " ExtendedXMP"
            } else if d.starts_with(iptc::PHOTOSHOP_SIG) {
                " Photoshop"
            } else if d.starts_with(b"ICC_PROFILE\0") {
                " ICC"
            } else if d.starts_with(b"JFIF\0") {
                " JFIF"
            } else {
                ""
            };
            format!("FF{:02X}{} ({} bytes)", s.marker, what, s.data.len())
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn s12_jpeg_rejects_garbage_without_panicking() {
        assert!(parse(b"").is_err());
        assert!(parse(&[0xFF, 0xD8, 0xFF, 0xE1, 0xFF, 0xFF]).is_err());
        assert!(
            detect(&[
                0xFF, 0xD8, 0xFF, 0xE1, 0x00, 0x08, b'E', b'x', b'i', b'f', 0, 0
            ])
            .is_err()
        );
    }
}
