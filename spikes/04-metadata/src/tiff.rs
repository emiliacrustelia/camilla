//! EXIF (TIFF structure) scanner and in-place scrubber (S12).
//!
//! Approach (a) "scrub": remove the GPS IFD pointer and the owner and serial
//! entries from their IFDs, compact each IFD in place and zero the bytes that
//! only the removed entries used. Nothing moves, so the payload keeps its
//! length, every remaining offset (MakerNote included) stays valid, and the
//! same routine works inside JPEG, PNG, WebP and HEIC containers.
//!
//! Approach (b) "replace": [`minimal_exif`] builds a TIFF with one entry,
//! Orientation.

use std::collections::BTreeSet;
use std::ops::Range;

use crate::{Finding, Kind, Policy};

/// Upper bound on entries per IFD; real files have a few dozen.
const MAX_ENTRIES: usize = 4096;
/// Upper bound on IFDs walked, against loops and hostile chains.
const MAX_IFDS: usize = 32;

pub const TAG_ORIENTATION: u16 = 0x0112;
pub const TAG_EXIF_IFD: u16 = 0x8769;
pub const TAG_GPS_IFD: u16 = 0x8825;
pub const TAG_INTEROP_IFD: u16 = 0xA005;
pub const TAG_MAKERNOTE: u16 = 0x927C;
const TAG_THUMB_OFFSET: u16 = 0x0201;
const TAG_THUMB_LENGTH: u16 = 0x0202;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IfdKind {
    Ifd0,
    Ifd1,
    Exif,
    Gps,
    Interop,
}

impl IfdKind {
    pub fn name(self) -> &'static str {
        match self {
            IfdKind::Ifd0 => "IFD0",
            IfdKind::Ifd1 => "IFD1",
            IfdKind::Exif => "ExifIFD",
            IfdKind::Gps => "GPS",
            IfdKind::Interop => "InteropIFD",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub tag: u16,
    pub typ: u16,
    pub count: u32,
    /// Absolute position of the 12-byte entry.
    pub pos: usize,
    /// Out-of-line value bytes, if the value does not fit in 4 bytes.
    pub data: Option<Range<usize>>,
}

#[derive(Debug, Clone)]
pub struct Ifd {
    pub kind: IfdKind,
    pub pos: usize,
    pub entries: Vec<Entry>,
    pub next: u32,
}

impl Ifd {
    pub fn byte_len(&self) -> usize {
        2 + 12 * self.entries.len() + 4
    }
}

#[derive(Debug, Clone)]
pub struct Tiff {
    pub little_endian: bool,
    pub ifds: Vec<Ifd>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TiffError {
    BadHeader,
    OutOfBounds(&'static str),
    TooManyEntries,
}

impl std::fmt::Display for TiffError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TiffError::BadHeader => write!(f, "not a TIFF header"),
            TiffError::OutOfBounds(what) => write!(f, "out of bounds: {what}"),
            TiffError::TooManyEntries => write!(f, "IFD entry count over limit"),
        }
    }
}

fn type_size(typ: u16) -> Option<usize> {
    match typ {
        1 | 2 | 6 | 7 => Some(1),
        3 | 8 => Some(2),
        4 | 9 | 11 | 13 => Some(4),
        5 | 10 | 12 => Some(8),
        _ => None,
    }
}

struct Reader<'a> {
    b: &'a [u8],
    le: bool,
}

impl Reader<'_> {
    fn u16(&self, at: usize) -> Option<u16> {
        let s = self.b.get(at..at.checked_add(2)?)?;
        let a = [s[0], s[1]];
        Some(if self.le {
            u16::from_le_bytes(a)
        } else {
            u16::from_be_bytes(a)
        })
    }
    fn u32(&self, at: usize) -> Option<u32> {
        let s = self.b.get(at..at.checked_add(4)?)?;
        let a = [s[0], s[1], s[2], s[3]];
        Some(if self.le {
            u32::from_le_bytes(a)
        } else {
            u32::from_be_bytes(a)
        })
    }
}

/// Parses the IFD tree: IFD0, IFD1, and the Exif, GPS and Interop sub-IFDs.
pub fn parse(b: &[u8]) -> Result<Tiff, TiffError> {
    let le = match b.get(0..4) {
        Some([b'I', b'I', 42, 0]) => true,
        Some([b'M', b'M', 0, 42]) => false,
        _ => return Err(TiffError::BadHeader),
    };
    let r = Reader { b, le };
    let ifd0 = r.u32(4).ok_or(TiffError::BadHeader)? as usize;

    let mut ifds = Vec::new();
    let mut seen = BTreeSet::new();
    let mut queue = vec![(IfdKind::Ifd0, ifd0)];
    while let Some((kind, pos)) = queue.pop() {
        if pos == 0 || !seen.insert(pos) {
            continue;
        }
        if ifds.len() >= MAX_IFDS {
            break;
        }
        let ifd = parse_ifd(&r, kind, pos)?;
        for e in &ifd.entries {
            let child = match (kind, e.tag) {
                (IfdKind::Ifd0, TAG_EXIF_IFD) => Some(IfdKind::Exif),
                (IfdKind::Ifd0, TAG_GPS_IFD) => Some(IfdKind::Gps),
                (IfdKind::Exif, TAG_INTEROP_IFD) => Some(IfdKind::Interop),
                _ => None,
            };
            if let Some(child) = child
                && let Some(off) = r.u32(e.pos + 8)
            {
                queue.push((child, off as usize));
            }
        }
        if kind == IfdKind::Ifd0 && ifd.next != 0 {
            queue.push((IfdKind::Ifd1, ifd.next as usize));
        }
        ifds.push(ifd);
    }
    Ok(Tiff {
        little_endian: le,
        ifds,
    })
}

fn parse_ifd(r: &Reader<'_>, kind: IfdKind, pos: usize) -> Result<Ifd, TiffError> {
    let n = r.u16(pos).ok_or(TiffError::OutOfBounds("IFD count"))? as usize;
    if n > MAX_ENTRIES {
        return Err(TiffError::TooManyEntries);
    }
    let end = pos + 2 + 12 * n;
    let next = r.u32(end).ok_or(TiffError::OutOfBounds("IFD entries"))?;
    let mut entries = Vec::with_capacity(n);
    for i in 0..n {
        let at = pos + 2 + 12 * i;
        let tag = r.u16(at).ok_or(TiffError::OutOfBounds("entry"))?;
        let typ = r.u16(at + 2).ok_or(TiffError::OutOfBounds("entry"))?;
        let count = r.u32(at + 4).ok_or(TiffError::OutOfBounds("entry"))?;
        let data = match type_size(typ).and_then(|s| s.checked_mul(count as usize)) {
            Some(len) if len > 4 => {
                let off = r.u32(at + 8).ok_or(TiffError::OutOfBounds("entry"))? as usize;
                let range = off..off.saturating_add(len);
                // An out-of-range value is kept as-is: the scrubber never
                // reads or zeroes past the buffer.
                (range.end <= r.b.len()).then_some(range)
            }
            _ => None,
        };
        entries.push(Entry {
            tag,
            typ,
            count,
            pos: at,
            data,
        });
    }
    Ok(Ifd {
        kind,
        pos,
        entries,
        next,
    })
}

/// The sensitivity class of a tag in a given IFD, per 01 §3.4 (GPS,
/// owner names, camera or lens serial numbers). `Author` (Artist,
/// Copyright, XPAuthor) is reported but kept unless the policy says so.
pub fn classify(kind: IfdKind, tag: u16) -> Option<(Kind, &'static str)> {
    if kind == IfdKind::Gps {
        return Some((Kind::Gps, gps_tag_name(tag)));
    }
    let primary = matches!(kind, IfdKind::Ifd0 | IfdKind::Ifd1 | IfdKind::Exif);
    if !primary {
        return None;
    }
    match tag {
        TAG_GPS_IFD => Some((Kind::Gps, "GPSInfo")),
        0xA430 => Some((Kind::Owner, "CameraOwnerName")),
        0xA431 => Some((Kind::Serial, "BodySerialNumber")),
        0xA435 => Some((Kind::Serial, "LensSerialNumber")),
        0xC62F => Some((Kind::Serial, "CameraSerialNumber")),
        TAG_MAKERNOTE => Some((Kind::MakerNote, "MakerNote")),
        0x013B => Some((Kind::Author, "Artist")),
        0x8298 => Some((Kind::Author, "Copyright")),
        0x9C9D => Some((Kind::Author, "XPAuthor")),
        _ => None,
    }
}

fn gps_tag_name(tag: u16) -> &'static str {
    match tag {
        0x00 => "GPSVersionID",
        0x01 => "GPSLatitudeRef",
        0x02 => "GPSLatitude",
        0x03 => "GPSLongitudeRef",
        0x04 => "GPSLongitude",
        0x05 => "GPSAltitudeRef",
        0x06 => "GPSAltitude",
        0x07 => "GPSTimeStamp",
        0x12 => "GPSMapDatum",
        0x1B => "GPSProcessingMethod",
        0x1D => "GPSDateStamp",
        _ => "GPS(other)",
    }
}

/// Lists the sensitive fields of an EXIF payload. `container` names where
/// the payload sits, e.g. "JPEG APP1 Exif".
pub fn scan(b: &[u8], container: &str) -> Result<Vec<Finding>, TiffError> {
    let t = parse(b)?;
    let mut out = Vec::new();
    for ifd in &t.ifds {
        for e in &ifd.entries {
            // The GPS IFD pointer is reported through the GPS IFD's own
            // entries; report the pointer only if that IFD is empty.
            if e.tag == TAG_GPS_IFD
                && ifd.kind == IfdKind::Ifd0
                && t.ifds
                    .iter()
                    .any(|i| i.kind == IfdKind::Gps && !i.entries.is_empty())
            {
                continue;
            }
            if let Some((kind, name)) = classify(ifd.kind, e.tag) {
                out.push(Finding {
                    kind,
                    field: format!("EXIF:{}:{}", ifd.kind.name(), name),
                    container: container.to_string(),
                });
            }
        }
    }
    Ok(out)
}

/// The EXIF Orientation value in IFD0, if present.
pub fn orientation(b: &[u8]) -> Option<u16> {
    let t = parse(b).ok()?;
    let r = Reader {
        b,
        le: t.little_endian,
    };
    let ifd0 = t.ifds.iter().find(|i| i.kind == IfdKind::Ifd0)?;
    let e = ifd0.entries.iter().find(|e| e.tag == TAG_ORIENTATION)?;
    r.u16(e.pos + 8)
}

fn removed_by(policy: &Policy, kind: IfdKind, tag: u16) -> bool {
    match classify(kind, tag) {
        Some((Kind::Gps | Kind::Owner | Kind::Serial | Kind::Location, _)) => true,
        Some((Kind::Author, _)) => policy.author,
        Some((Kind::MakerNote, _)) => policy.makernote,
        _ => false,
    }
}

/// Approach (a): returns the scrubbed payload (same length as `b`), or
/// `None` if nothing needed removing.
pub fn scrub(b: &[u8], policy: &Policy) -> Result<Option<Vec<u8>>, TiffError> {
    let t = parse(b)?;
    let le = t.little_endian;
    let r = Reader { b, le };
    let mut out = b.to_vec();
    let mut zero: Vec<Range<usize>> = Vec::new();
    // The 8-byte TIFF header is always kept.
    let header: Range<usize> = 0..8;
    let mut keep: Vec<Range<usize>> = Vec::new();
    keep.push(header);
    let mut changed = false;

    for ifd in &t.ifds {
        if ifd.kind == IfdKind::Gps {
            // Dropped as a whole through its pointer in IFD0.
            zero.push(ifd.pos..ifd.pos + ifd.byte_len());
            zero.extend(ifd.entries.iter().filter_map(|e| e.data.clone()));
            continue;
        }
        let (kept, dropped): (Vec<&Entry>, Vec<&Entry>) = ifd
            .entries
            .iter()
            .partition(|e| !removed_by(policy, ifd.kind, e.tag));
        for e in &kept {
            keep.extend(e.data.clone());
            if e.tag == TAG_THUMB_OFFSET
                && let (Some(off), Some(len)) = (
                    r.u32(e.pos + 8),
                    ifd.entries
                        .iter()
                        .find(|x| x.tag == TAG_THUMB_LENGTH)
                        .and_then(|x| r.u32(x.pos + 8)),
                )
            {
                keep.push(off as usize..(off as usize).saturating_add(len as usize));
            }
        }
        let new_len = 2 + 12 * kept.len() + 4;
        keep.push(ifd.pos..ifd.pos + new_len);
        if dropped.is_empty() {
            continue;
        }
        changed = true;
        zero.extend(dropped.iter().filter_map(|e| e.data.clone()));
        zero.push(ifd.pos + new_len..ifd.pos + ifd.byte_len());

        // Rewrite the IFD in place: count, kept entries in their original
        // (sorted) order, then the next-IFD offset.
        let count = kept.len() as u16;
        let mut w = ifd.pos;
        put_u16(&mut out, w, count, le);
        w += 2;
        for e in &kept {
            out.copy_from_slice_at(w, &b[e.pos..e.pos + 12]);
            w += 12;
        }
        put_u32(&mut out, w, ifd.next, le);
    }
    if !changed {
        return Ok(None);
    }

    let mut keep_mask = vec![false; b.len()];
    for k in keep {
        let (s, e) = (k.start.min(b.len()), k.end.min(b.len()));
        keep_mask[s..e.max(s)].fill(true);
    }
    for z in zero {
        for i in z.start.min(b.len())..z.end.min(b.len()) {
            if !keep_mask[i] {
                out[i] = 0;
            }
        }
    }
    Ok(Some(out))
}

trait CopyAt {
    fn copy_from_slice_at(&mut self, at: usize, src: &[u8]);
}

impl CopyAt for Vec<u8> {
    fn copy_from_slice_at(&mut self, at: usize, src: &[u8]) {
        self[at..at + src.len()].copy_from_slice(src);
    }
}

fn put_u16(out: &mut [u8], at: usize, v: u16, le: bool) {
    let bytes = if le { v.to_le_bytes() } else { v.to_be_bytes() };
    out[at..at + 2].copy_from_slice(&bytes);
}

fn put_u32(out: &mut [u8], at: usize, v: u32, le: bool) {
    let bytes = if le { v.to_le_bytes() } else { v.to_be_bytes() };
    out[at..at + 4].copy_from_slice(&bytes);
}

/// Approach (b): a TIFF with IFD0 holding only Orientation. 26 bytes.
pub fn minimal_exif(orientation: u16, little_endian: bool) -> Vec<u8> {
    let le = little_endian;
    let mut v = vec![0u8; 26];
    v[0..4].copy_from_slice(if le { b"II\x2a\x00" } else { b"MM\x00\x2a" });
    put_u32(&mut v, 4, 8, le);
    put_u16(&mut v, 8, 1, le);
    put_u16(&mut v, 10, TAG_ORIENTATION, le);
    put_u16(&mut v, 12, 3, le); // SHORT
    put_u32(&mut v, 14, 1, le);
    put_u16(&mut v, 18, orientation, le); // value, left-justified
    put_u32(&mut v, 22, 0, le); // no next IFD
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A big-endian TIFF with IFD0 {Make, Orientation, ExifIFD, GPSInfo},
    /// ExifIFD {BodySerialNumber, MakerNote} and GPS {LatitudeRef, Latitude}.
    fn sample() -> Vec<u8> {
        let mut b = vec![0u8; 256];
        b[0..8].copy_from_slice(b"MM\x00\x2a\x00\x00\x00\x08");
        let le = false;
        // IFD0 at 8: 4 entries -> 2 + 48 + 4 = 54 bytes, ends at 62.
        put_u16(&mut b, 8, 4, le);
        let e = |b: &mut Vec<u8>, at: usize, tag: u16, typ: u16, count: u32, val: u32| {
            put_u16(b, at, tag, le);
            put_u16(b, at + 2, typ, le);
            put_u32(b, at + 4, count, le);
            put_u32(b, at + 8, val, le);
        };
        e(&mut b, 10, 0x010F, 2, 9, 200); // Make -> "TestMake\0" at 200
        e(&mut b, 22, TAG_ORIENTATION, 3, 1, 6 << 16);
        e(&mut b, 34, TAG_EXIF_IFD, 4, 1, 70);
        e(&mut b, 46, TAG_GPS_IFD, 4, 1, 120);
        put_u32(&mut b, 58, 0, le);
        // ExifIFD at 70: 2 entries -> 30 bytes, ends at 100.
        put_u16(&mut b, 70, 2, le);
        e(&mut b, 72, TAG_MAKERNOTE, 7, 8, 210); // MakerNote at 210
        e(&mut b, 84, 0xA431, 2, 13, 220); // "SN-TEST-0001\0" at 220
        put_u32(&mut b, 96, 0, le);
        // GPS at 120: 2 entries -> 30 bytes.
        put_u16(&mut b, 120, 2, le);
        e(&mut b, 122, 0x01, 2, 2, u32::from_be_bytes(*b"N\0\0\0"));
        e(&mut b, 134, 0x02, 5, 3, 160); // 24 bytes at 160
        put_u32(&mut b, 146, 0, le);
        b[160..184].copy_from_slice(&[1u8; 24]);
        b[200..209].copy_from_slice(b"TestMake\0");
        b[210..218].copy_from_slice(b"MKNOTE!!");
        b[220..233].copy_from_slice(b"SN-TEST-0001\0");
        b
    }

    #[test]
    fn s12_tiff_scan_finds_gps_serial_and_makernote() {
        let f = scan(&sample(), "test").expect("parse");
        let fields: Vec<_> = f.iter().map(|f| f.field.as_str()).collect();
        assert!(fields.contains(&"EXIF:GPS:GPSLatitude"));
        assert!(fields.contains(&"EXIF:ExifIFD:BodySerialNumber"));
        assert!(fields.contains(&"EXIF:ExifIFD:MakerNote"));
        assert_eq!(orientation(&sample()), Some(6));
    }

    #[test]
    fn s12_tiff_scrub_is_same_length_and_keeps_orientation_and_makernote() {
        let src = sample();
        let out = scrub(&src, &Policy::default())
            .expect("parse")
            .expect("changed");
        assert_eq!(out.len(), src.len());
        assert_eq!(orientation(&out), Some(6));
        let f = scan(&out, "test").expect("parse");
        assert_eq!(
            f.iter().map(|f| f.field.as_str()).collect::<Vec<_>>(),
            vec!["EXIF:ExifIFD:MakerNote"]
        );
        // Serial and GPS bytes are gone from the payload, Make and the
        // MakerNote (kept by default policy) are still there at the same
        // offsets.
        assert!(!out.windows(12).any(|w| w == b"SN-TEST-0001"));
        assert_eq!(&out[160..184], &[0u8; 24]);
        assert_eq!(&out[200..209], b"TestMake\0");
        assert_eq!(&out[210..218], b"MKNOTE!!");
    }

    #[test]
    fn s12_tiff_scrub_makernote_policy_removes_it() {
        let policy = Policy {
            makernote: true,
            ..Policy::default()
        };
        let out = scrub(&sample(), &policy).expect("parse").expect("changed");
        assert!(scan(&out, "test").expect("parse").is_empty());
        assert_eq!(&out[210..218], &[0u8; 8]);
    }

    #[test]
    fn s12_tiff_minimal_exif_holds_only_orientation() {
        for le in [true, false] {
            let m = minimal_exif(6, le);
            assert_eq!(orientation(&m), Some(6));
            let t = parse(&m).expect("parse");
            assert_eq!(t.ifds.len(), 1);
            assert_eq!(t.ifds[0].entries.len(), 1);
        }
    }

    #[test]
    fn s12_tiff_rejects_loops_and_garbage() {
        let mut b = sample();
        // IFD0's next pointer back to itself: walked once.
        put_u32(&mut b, 58, 8, false);
        assert!(parse(&b).is_ok());
        assert_eq!(parse(b"XXXX").err(), Some(TiffError::BadHeader));
        let mut short = sample();
        short.truncate(30);
        assert!(parse(&short).is_err());
    }
}
