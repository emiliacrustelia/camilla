//! EXIF payloads (TIFF structure): scan and same-length scrub (S12 approach
//! (a), DEC-19, 04 M12(b)).
//!
//! The scrub drops the sensitive entries from their IFDs, compacts each IFD
//! in place and zeroes the bytes only the dropped entries used. Nothing
//! moves, so the payload keeps its length and every remaining offset stays
//! valid, and the same routine works inside JPEG, PNG, WebP and HEIC. The
//! GPS IFD goes with its pointer; IFD0's Orientation is never touched.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::ops::Range;

use crate::{Finding, FindingKind, MetaError, StripOptions};

/// At most this many IFDs are walked (IFD0, the IFD1 chain, Exif, GPS and
/// Interop); real files have five. More is [`MetaError::Limit`].
pub(crate) const MAX_IFDS: usize = 16;
/// At most this many entries per IFD; real files have a few dozen.
pub(crate) const MAX_IFD_ENTRIES: usize = 4096;

const TAG_ORIENTATION: u16 = 0x0112;
const TAG_EXIF_IFD: u16 = 0x8769;
const TAG_GPS_IFD: u16 = 0x8825;
const TAG_INTEROP_IFD: u16 = 0xA005;
const TAG_MAKERNOTE: u16 = 0x927C;
const TAG_THUMB_OFFSET: u16 = 0x0201;
const TAG_THUMB_LENGTH: u16 = 0x0202;

/// The marker some containers put before the TIFF header: always in JPEG
/// APP1, sometimes (against their specs) in PNG `eXIf`, WebP `EXIF` and the
/// HEIF Exif item.
const EXIF_MARKER: &[u8] = b"Exif\0";

/// The length of the "Exif\0\0" marker before `payload`'s TIFF header, or 0.
pub(crate) fn marker_len(payload: &[u8]) -> usize {
    if payload.len() >= 6 && payload.starts_with(EXIF_MARKER) {
        6
    } else {
        0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IfdKind {
    /// IFD0 and the chain after it (IFD1, the thumbnail, and any further).
    Image,
    Exif,
    Gps,
    Interop,
}

#[derive(Debug)]
struct Entry {
    tag: u16,
    /// Position of the 12-byte entry.
    pos: usize,
    /// Out-of-line value bytes, when the value is longer than 4 bytes and
    /// lies inside the payload. A value pointing outside is left alone.
    data: Option<Range<usize>>,
}

#[derive(Debug)]
struct Ifd {
    kind: IfdKind,
    first: bool,
    pos: usize,
    entries: Vec<Entry>,
    next: u32,
}

impl Ifd {
    fn end(&self) -> usize {
        self.pos + 2 + 12 * self.entries.len() + 4
    }
}

#[derive(Debug)]
struct Tiff {
    le: bool,
    ifds: Vec<Ifd>,
}

struct Reader<'a> {
    b: &'a [u8],
    le: bool,
}

impl Reader<'_> {
    fn u16(&self, at: usize) -> Option<u16> {
        crate::bytes::array_at(self.b, at).map(|a| {
            if self.le {
                u16::from_le_bytes(a)
            } else {
                u16::from_be_bytes(a)
            }
        })
    }

    fn u32(&self, at: usize) -> Option<u32> {
        crate::bytes::array_at(self.b, at).map(|a| {
            if self.le {
                u32::from_le_bytes(a)
            } else {
                u32::from_be_bytes(a)
            }
        })
    }
}

fn put_u16(out: &mut [u8], at: usize, v: u16, le: bool) {
    let bytes = if le { v.to_le_bytes() } else { v.to_be_bytes() };
    if let Some(s) = out.get_mut(at..at + 2) {
        s.copy_from_slice(&bytes);
    }
}

fn put_u32(out: &mut [u8], at: usize, v: u32, le: bool) {
    let bytes = if le { v.to_le_bytes() } else { v.to_be_bytes() };
    if let Some(s) = out.get_mut(at..at + 4) {
        s.copy_from_slice(&bytes);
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

/// Walks IFD0, the IFD chain after it, and the Exif, GPS and Interop IFDs
/// they point to. An IFD reached twice is a loop, an error.
fn parse(b: &[u8]) -> Result<Tiff, MetaError> {
    let le = match b.get(0..4) {
        Some([b'I', b'I', 42, 0]) => true,
        Some([b'M', b'M', 0, 42]) => false,
        Some(_) => return Err(MetaError::Malformed("EXIF TIFF header")),
        None => return Err(MetaError::Truncated("EXIF TIFF header")),
    };
    let r = Reader { b, le };
    let ifd0 = r.u32(4).ok_or(MetaError::Truncated("EXIF TIFF header"))?;

    let mut ifds: Vec<Ifd> = Vec::new();
    let mut seen = BTreeSet::new();
    let mut queue = vec![(IfdKind::Image, true, ifd0)];
    while let Some((kind, first, off)) = queue.pop() {
        if off == 0 {
            continue;
        }
        let pos = crate::bytes::to_usize(off, "EXIF IFD offset")?;
        if pos < 8 {
            return Err(MetaError::Malformed("EXIF IFD offset"));
        }
        if !seen.insert(pos) {
            return Err(MetaError::Malformed("EXIF IFD loop"));
        }
        if ifds.len() >= MAX_IFDS {
            return Err(MetaError::Limit("EXIF IFD count"));
        }
        let ifd = parse_ifd(&r, kind, first, pos)?;
        for e in &ifd.entries {
            let child = match (kind, e.tag) {
                (IfdKind::Image, TAG_EXIF_IFD) => Some(IfdKind::Exif),
                (IfdKind::Image | IfdKind::Exif, TAG_GPS_IFD) => Some(IfdKind::Gps),
                (IfdKind::Exif, TAG_INTEROP_IFD) => Some(IfdKind::Interop),
                _ => None,
            };
            if let Some(child) = child {
                let off = r.u32(e.pos + 8).ok_or(MetaError::Truncated("EXIF IFD"))?;
                queue.push((child, false, off));
            }
        }
        if kind == IfdKind::Image {
            queue.push((IfdKind::Image, false, ifd.next));
        }
        ifds.push(ifd);
    }

    // IFDs that overlap would corrupt each other when compacted in place.
    let mut spans: Vec<(usize, usize)> = ifds.iter().map(|i| (i.pos, i.end())).collect();
    spans.sort_unstable();
    if spans.windows(2).any(|w| w[1].0 < w[0].1) {
        return Err(MetaError::Malformed("EXIF IFDs overlap"));
    }
    Ok(Tiff { le, ifds })
}

fn parse_ifd(r: &Reader<'_>, kind: IfdKind, first: bool, pos: usize) -> Result<Ifd, MetaError> {
    let n = usize::from(r.u16(pos).ok_or(MetaError::Truncated("EXIF IFD"))?);
    if n > MAX_IFD_ENTRIES {
        return Err(MetaError::Limit("EXIF IFD entries"));
    }
    // n <= 4096, so this can't overflow once pos is a valid index.
    let end = pos + 2 + 12 * n;
    let next = r.u32(end).ok_or(MetaError::Truncated("EXIF IFD"))?;
    let mut entries = Vec::with_capacity(n);
    for i in 0..n {
        let at = pos + 2 + 12 * i;
        let tag = r.u16(at).ok_or(MetaError::Truncated("EXIF IFD"))?;
        let typ = r.u16(at + 2).ok_or(MetaError::Truncated("EXIF IFD"))?;
        let count = r.u32(at + 4).ok_or(MetaError::Truncated("EXIF IFD"))?;
        let len = type_size(typ).and_then(|s| s.checked_mul(usize::try_from(count).ok()?));
        let data = match len {
            Some(len) if len > 4 => {
                let off = r.u32(at + 8).ok_or(MetaError::Truncated("EXIF IFD"))?;
                usize::try_from(off)
                    .ok()
                    .and_then(|off| Some(off..off.checked_add(len)?))
                    .filter(|range| range.end <= r.b.len())
            }
            _ => None,
        };
        entries.push(Entry { tag, pos: at, data });
    }
    Ok(Ifd {
        kind,
        first,
        pos,
        entries,
        next,
    })
}

/// The finding a tag gives in an IFD (01 §3.4, DEC-19): GPS is location;
/// owner names, camera and lens serials, author credit and the MakerNote
/// have their own kinds.
fn classify(kind: IfdKind, tag: u16) -> Option<(FindingKind, Cow<'static, str>)> {
    let named = |k, n: &'static str| Some((k, Cow::Borrowed(n)));
    match kind {
        IfdKind::Gps => Some((FindingKind::Location, gps_tag_name(tag))),
        IfdKind::Interop => None,
        IfdKind::Image | IfdKind::Exif => match tag {
            TAG_GPS_IFD => named(FindingKind::Location, "GPSInfo"),
            0xA430 => named(FindingKind::Owner, "CameraOwnerName"),
            // Written by Photoshop Camera Raw.
            0xFDE8 => named(FindingKind::Owner, "OwnerName"),
            0xA431 => named(FindingKind::Serial, "BodySerialNumber"),
            0xA435 => named(FindingKind::Serial, "LensSerialNumber"),
            0xC62F => named(FindingKind::Serial, "CameraSerialNumber"),
            0xFDE9 => named(FindingKind::Serial, "SerialNumber"),
            TAG_MAKERNOTE => named(FindingKind::MakerNote, "MakerNote"),
            0x013B => named(FindingKind::AuthorCredit, "Artist"),
            0x8298 => named(FindingKind::AuthorCredit, "Copyright"),
            0x9C9D => named(FindingKind::AuthorCredit, "XPAuthor"),
            _ => None,
        },
    }
}

fn gps_tag_name(tag: u16) -> Cow<'static, str> {
    const NAMES: [&str; 32] = [
        "GPSVersionID",
        "GPSLatitudeRef",
        "GPSLatitude",
        "GPSLongitudeRef",
        "GPSLongitude",
        "GPSAltitudeRef",
        "GPSAltitude",
        "GPSTimeStamp",
        "GPSSatellites",
        "GPSStatus",
        "GPSMeasureMode",
        "GPSDOP",
        "GPSSpeedRef",
        "GPSSpeed",
        "GPSTrackRef",
        "GPSTrack",
        "GPSImgDirectionRef",
        "GPSImgDirection",
        "GPSMapDatum",
        "GPSDestLatitudeRef",
        "GPSDestLatitude",
        "GPSDestLongitudeRef",
        "GPSDestLongitude",
        "GPSDestBearingRef",
        "GPSDestBearing",
        "GPSDestDistanceRef",
        "GPSDestDistance",
        "GPSProcessingMethod",
        "GPSAreaInformation",
        "GPSDateStamp",
        "GPSDifferential",
        "GPSHPositioningError",
    ];
    match NAMES.get(usize::from(tag)) {
        Some(n) => Cow::Borrowed(n),
        None => Cow::Owned(format!("GPS tag 0x{tag:04X}")),
    }
}

/// Lists the findings in a TIFF payload (no "Exif\0\0" marker).
pub(crate) fn scan(b: &[u8], container: &str, out: &mut Vec<Finding>) -> Result<(), MetaError> {
    let t = parse(b)?;
    let gps_listed = t
        .ifds
        .iter()
        .any(|i| i.kind == IfdKind::Gps && !i.entries.is_empty());
    for ifd in &t.ifds {
        for e in &ifd.entries {
            // A GPS pointer is listed through its IFD's entries, unless that
            // IFD is empty or missing.
            if e.tag == TAG_GPS_IFD && ifd.kind != IfdKind::Gps && gps_listed {
                continue;
            }
            if let Some((kind, name)) = classify(ifd.kind, e.tag) {
                out.push(Finding {
                    kind,
                    field: format!("EXIF {name}"),
                    container: container.to_string(),
                });
            }
        }
    }
    Ok(())
}

/// IFD0's Orientation, if present.
pub(crate) fn orientation(b: &[u8]) -> Result<Option<u16>, MetaError> {
    let t = parse(b)?;
    let r = Reader { b, le: t.le };
    Ok(t.ifds
        .iter()
        .find(|i| i.first)
        .and_then(|i| i.entries.iter().find(|e| e.tag == TAG_ORIENTATION))
        .and_then(|e| r.u16(e.pos + 8)))
}

fn removes(opts: StripOptions, kind: IfdKind, tag: u16) -> bool {
    classify(kind, tag).is_some_and(|(k, _)| opts.removes(k))
}

/// Returns the payload with the entries `opts` removes taken out, at the
/// same length, or `None` if there is nothing to remove.
pub(crate) fn scrub(b: &[u8], opts: StripOptions) -> Result<Option<Vec<u8>>, MetaError> {
    let t = parse(b)?;
    let le = t.le;
    let r = Reader { b, le };
    let mut out = b.to_vec();
    // Bytes something kept still uses: never zeroed.
    let mut keep = vec![false; b.len()];
    let mut zero: Vec<Range<usize>> = Vec::new();
    let mut mark = |range: Range<usize>| {
        let end = range.end.min(keep.len());
        if let Some(s) = keep.get_mut(range.start.min(end)..end) {
            s.fill(true);
        }
    };
    mark(0..8);
    let mut changed = false;

    for ifd in &t.ifds {
        if ifd.kind == IfdKind::Gps {
            // Goes as a whole with its pointer, which is always removed.
            zero.push(ifd.pos..ifd.end());
            zero.extend(ifd.entries.iter().filter_map(|e| e.data.clone()));
            continue;
        }
        let (kept, dropped): (Vec<&Entry>, Vec<&Entry>) = ifd
            .entries
            .iter()
            .partition(|e| !removes(opts, ifd.kind, e.tag));
        for e in &kept {
            if let Some(d) = &e.data {
                mark(d.clone());
            }
            if e.tag == TAG_THUMB_OFFSET {
                let len = ifd
                    .entries
                    .iter()
                    .find(|x| x.tag == TAG_THUMB_LENGTH)
                    .and_then(|x| r.u32(x.pos + 8));
                if let (Some(off), Some(len)) = (r.u32(e.pos + 8), len)
                    && let (Ok(off), Ok(len)) = (usize::try_from(off), usize::try_from(len))
                {
                    mark(off..off.saturating_add(len));
                }
            }
        }
        let new_end = ifd.pos + 2 + 12 * kept.len() + 4;
        mark(ifd.pos..new_end);
        if dropped.is_empty() {
            continue;
        }
        changed = true;
        zero.extend(dropped.iter().filter_map(|e| e.data.clone()));
        zero.push(new_end..ifd.end());

        // Rewrite in place: the count, the kept entries in their original
        // order, then the next-IFD offset. kept.len() <= MAX_IFD_ENTRIES.
        let count = u16::try_from(kept.len()).map_err(|_| MetaError::Limit("EXIF IFD entries"))?;
        put_u16(&mut out, ifd.pos, count, le);
        let mut w = ifd.pos + 2;
        for e in &kept {
            if let (Some(dst), Some(src)) = (out.get_mut(w..w + 12), b.get(e.pos..e.pos + 12)) {
                dst.copy_from_slice(src);
            }
            w += 12;
        }
        put_u32(&mut out, w, ifd.next, le);
    }
    if !changed {
        return Ok(None);
    }
    for z in zero {
        let end = z.end.min(out.len());
        for i in z.start.min(end)..end {
            if !keep[i] {
                out[i] = 0;
            }
        }
    }
    Ok(Some(out))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A big-endian TIFF: IFD0 {Make, Orientation, Artist, ExifIFD,
    /// GPSInfo}, ExifIFD {MakerNote, BodySerialNumber} and GPS
    /// {GPSLatitudeRef, GPSLatitude}.
    pub(crate) fn sample() -> Vec<u8> {
        let le = false;
        let mut b = vec![0u8; 300];
        b[0..8].copy_from_slice(b"MM\x00\x2a\x00\x00\x00\x08");
        let e = |b: &mut Vec<u8>, at: usize, tag: u16, typ: u16, count: u32, val: u32| {
            put_u16(b, at, tag, le);
            put_u16(b, at + 2, typ, le);
            put_u32(b, at + 4, count, le);
            put_u32(b, at + 8, val, le);
        };
        // IFD0 at 8: 5 entries, 2 + 60 + 4 = 66 bytes, ends at 74.
        put_u16(&mut b, 8, 5, le);
        e(&mut b, 10, 0x010F, 2, 9, 200); // Make -> "TestMake\0" at 200
        e(&mut b, 22, TAG_ORIENTATION, 3, 1, 6 << 16);
        e(&mut b, 34, 0x013B, 2, 12, 240); // Artist -> "Test Artist\0" at 240
        e(&mut b, 46, TAG_EXIF_IFD, 4, 1, 80);
        e(&mut b, 58, TAG_GPS_IFD, 4, 1, 120);
        put_u32(&mut b, 70, 0, le);
        // ExifIFD at 80: 2 entries, 30 bytes, ends at 110.
        put_u16(&mut b, 80, 2, le);
        e(&mut b, 82, TAG_MAKERNOTE, 7, 8, 210); // "MKNOTE!!" at 210
        e(&mut b, 94, 0xA431, 2, 13, 220); // "SN-TEST-0001\0" at 220
        put_u32(&mut b, 106, 0, le);
        // GPS at 120: 2 entries, 30 bytes, ends at 150.
        put_u16(&mut b, 120, 2, le);
        e(&mut b, 122, 0x01, 2, 2, u32::from_be_bytes(*b"N\0\0\0"));
        e(&mut b, 134, 0x02, 5, 3, 160); // 24 bytes at 160
        put_u32(&mut b, 146, 0, le);
        b[160..184].copy_from_slice(&[1u8; 24]);
        b[200..209].copy_from_slice(b"TestMake\0");
        b[210..218].copy_from_slice(b"MKNOTE!!");
        b[220..233].copy_from_slice(b"SN-TEST-0001\0");
        b[240..252].copy_from_slice(b"Test Artist\0");
        b
    }

    fn fields(b: &[u8]) -> Vec<(FindingKind, String)> {
        let mut out = Vec::new();
        scan(b, "t", &mut out).expect("parse");
        out.into_iter().map(|f| (f.kind, f.field)).collect()
    }

    #[test]
    fn d10_tiff_scan_finds_gps_serial_makernote_and_author() {
        let f = fields(&sample());
        assert!(f.contains(&(FindingKind::Location, "EXIF GPSLatitude".into())));
        assert!(f.contains(&(FindingKind::Location, "EXIF GPSLatitudeRef".into())));
        assert!(f.contains(&(FindingKind::Serial, "EXIF BodySerialNumber".into())));
        assert!(f.contains(&(FindingKind::MakerNote, "EXIF MakerNote".into())));
        assert!(f.contains(&(FindingKind::AuthorCredit, "EXIF Artist".into())));
        // The pointer is listed through the GPS IFD's entries.
        assert!(!f.iter().any(|(_, n)| n == "EXIF GPSInfo"));
        assert_eq!(orientation(&sample()), Ok(Some(6)));
    }

    #[test]
    fn dec19_tiff_scrub_is_same_length_and_keeps_orientation_make_and_author() {
        let src = sample();
        let out = scrub(&src, StripOptions::default())
            .expect("parse")
            .expect("changed");
        assert_eq!(out.len(), src.len());
        assert_eq!(orientation(&out), Ok(Some(6)));
        assert_eq!(
            fields(&out),
            vec![(FindingKind::AuthorCredit, "EXIF Artist".to_string())]
        );
        // GPS values, the serial and the MakerNote are zeroed; Make and
        // Artist stay at their offsets.
        assert_eq!(&out[160..184], &[0u8; 24]);
        assert_eq!(&out[120..150], &[0u8; 30]);
        assert_eq!(&out[210..218], &[0u8; 8]);
        assert!(!out.windows(12).any(|w| w == b"SN-TEST-0001"));
        assert_eq!(&out[200..209], b"TestMake\0");
        assert_eq!(&out[240..252], b"Test Artist\0");
    }

    #[test]
    fn d10_tiff_scrub_with_author_credit_removes_artist() {
        let out = scrub(
            &sample(),
            StripOptions {
                author_credit: true,
            },
        )
        .expect("parse")
        .expect("changed");
        assert!(fields(&out).is_empty());
        assert_eq!(&out[240..252], &[0u8; 12]);
        assert_eq!(orientation(&out), Ok(Some(6)));
    }

    #[test]
    fn dec19_tiff_scrub_of_clean_payload_is_none() {
        let src = scrub(
            &sample(),
            StripOptions {
                author_credit: true,
            },
        )
        .expect("parse")
        .expect("changed");
        assert_eq!(
            scrub(
                &src,
                StripOptions {
                    author_credit: true
                }
            ),
            Ok(None)
        );
    }

    #[test]
    fn dec19_tiff_little_endian_scrubs_too() {
        // The same structure, little-endian: swap every field.
        let le = true;
        let mut b = vec![0u8; 64];
        b[0..8].copy_from_slice(b"II\x2a\x00\x08\x00\x00\x00");
        put_u16(&mut b, 8, 2, le);
        put_u16(&mut b, 10, TAG_ORIENTATION, le);
        put_u16(&mut b, 12, 3, le);
        put_u32(&mut b, 14, 1, le);
        put_u16(&mut b, 18, 8, le);
        put_u16(&mut b, 22, 0xA430, le); // CameraOwnerName, inline "Bob\0"
        put_u16(&mut b, 24, 2, le);
        put_u32(&mut b, 26, 4, le);
        b[30..34].copy_from_slice(b"Bob\0");
        put_u32(&mut b, 34, 0, le);
        let out = scrub(&b, StripOptions::default())
            .expect("parse")
            .expect("changed");
        assert_eq!(orientation(&out), Ok(Some(8)));
        assert!(fields(&out).is_empty());
        assert!(!out.windows(3).any(|w| w == b"Bob"));
    }

    #[test]
    fn m9_tiff_loops_and_garbage_are_errors() {
        let mut b = sample();
        // IFD0's next pointer back to itself.
        put_u32(&mut b, 70, 8, false);
        assert_eq!(parse(&b).err(), Some(MetaError::Malformed("EXIF IFD loop")));
        // The GPS pointer at the Exif IFD.
        let mut b = sample();
        put_u32(&mut b, 66, 80, false);
        assert_eq!(parse(&b).err(), Some(MetaError::Malformed("EXIF IFD loop")));
        // An IFD overlapping another.
        let mut b = sample();
        put_u32(&mut b, 66, 84, false);
        assert_eq!(
            parse(&b).err(),
            Some(MetaError::Malformed("EXIF IFDs overlap"))
        );
        assert_eq!(
            parse(b"XXXX\0\0\0\x08").err(),
            Some(MetaError::Malformed("EXIF TIFF header"))
        );
        assert_eq!(
            parse(b"MM").err(),
            Some(MetaError::Truncated("EXIF TIFF header"))
        );
        let mut short = sample();
        short.truncate(40);
        assert_eq!(parse(&short).err(), Some(MetaError::Truncated("EXIF IFD")));
        // An absurd entry count.
        let mut b = sample();
        put_u16(&mut b, 8, 0xFFFF, false);
        assert_eq!(parse(&b).err(), Some(MetaError::Limit("EXIF IFD entries")));
        // An offset past the end, and one into the header.
        let mut b = sample();
        put_u32(&mut b, 4, 0xFFFF_FFF0, false);
        assert_eq!(parse(&b).err(), Some(MetaError::Truncated("EXIF IFD")));
        let mut b = sample();
        put_u32(&mut b, 4, 2, false);
        assert_eq!(
            parse(&b).err(),
            Some(MetaError::Malformed("EXIF IFD offset"))
        );
    }

    #[test]
    fn m9_tiff_ifd_chain_is_capped() {
        // IFD0 then a chain of 20 empty IFDs.
        let le = false;
        let mut b = vec![0u8; 8 + 21 * 6];
        b[0..8].copy_from_slice(b"MM\x00\x2a\x00\x00\x00\x08");
        for i in 0..21 {
            let pos = 8 + 6 * i;
            let next = if i == 20 { 0 } else { pos + 6 };
            put_u32(&mut b, pos + 2, next as u32, le);
        }
        assert_eq!(parse(&b).err(), Some(MetaError::Limit("EXIF IFD count")));
    }
}
