//! HEIC: the `Exif` item and the XMP `mime` item, found through the
//! top-level `meta` box's `iinf` and `iloc` (S12, DEC-19, 04 M12(b)).
//!
//! The strip overwrites the item payloads in place at the same length, so
//! no `iloc` offset, box size or property moves and the file keeps its
//! length. Before writing, every metadata extent must lie inside an `mdat`
//! box (or the `idat` box, for construction method 1) and overlap no other
//! item's extent, so coded image data can't be touched.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use crate::bytes::{Cursor, array_at, be_u32_at, to_usize};
use crate::zlib::Budget;
use crate::{Finding, MetaError, Orientation, StripOptions, tiff, xmp};

/// At most this many boxes inside one box (or at the top level).
const MAX_BOXES: usize = 65_536;
/// At most this many items in `iinf`, `iloc` or `ipma`.
const MAX_ITEMS: usize = 65_536;
/// At most this many extents in `iloc`, over all items.
const MAX_EXTENTS: usize = 65_536;
/// At most this many Exif and XMP items.
const MAX_META_ITEMS: usize = 64;
/// The largest metadata item payload: 16 MiB.
const MAX_ITEM: usize = 16 << 20;
const XMP_MIME: &[u8] = b"application/rdf+xml";

/// One box: its type and the range after its header.
#[derive(Debug, Clone)]
struct Bx {
    typ: [u8; 4],
    data: Range<usize>,
}

/// The boxes in `range` of `b`.
fn boxes(b: &[u8], range: Range<usize>) -> Result<Vec<Bx>, MetaError> {
    const SHORT: MetaError = MetaError::Truncated("HEIF box");
    if range.end > b.len() {
        return Err(SHORT);
    }
    let mut out = Vec::new();
    let mut p = range.start;
    while p < range.end {
        if out.len() == MAX_BOXES {
            return Err(MetaError::Limit("HEIF box count"));
        }
        let left = range.end - p;
        if left < 8 {
            return Err(SHORT);
        }
        let size = be_u32_at(b, p).ok_or(SHORT)?;
        let typ: [u8; 4] = array_at(b, p + 4).ok_or(SHORT)?;
        let (size, mut header) = match size {
            0 => (left, 8),
            1 => {
                if left < 16 {
                    return Err(SHORT);
                }
                let large = array_at::<8>(b, p + 8).ok_or(SHORT)?;
                (to_usize(u64::from_be_bytes(large), "HEIF box size")?, 16)
            }
            s => (to_usize(s, "HEIF box size")?, 8),
        };
        if &typ == b"uuid" {
            header += 16;
        }
        if size < header {
            return Err(MetaError::Malformed("HEIF box size"));
        }
        if size > left {
            return Err(SHORT);
        }
        out.push(Bx {
            typ,
            data: p + header..p + size,
        });
        p += size;
    }
    Ok(out)
}

/// The only box of a type among `bs`, if any.
fn one<'a>(bs: &'a [Bx], typ: &[u8; 4], what: &'static str) -> Result<Option<&'a Bx>, MetaError> {
    let mut it = bs.iter().filter(|x| &x.typ == typ);
    let first = it.next();
    if it.next().is_some() {
        return Err(MetaError::Malformed(what));
    }
    Ok(first)
}

/// A full box's version and flags, and a cursor after them.
fn full<'a>(b: &'a [u8], bx: &Bx, what: &'static str) -> Result<(u8, u32, Cursor<'a>), MetaError> {
    let mut c = Cursor::new(&b[bx.data.clone()], what);
    let vf = c.be_u32()?;
    Ok(((vf >> 24) as u8, vf & 0x00FF_FFFF, c))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Exif,
    /// XMP; `true` if the payload has a content encoding.
    Xmp(bool),
}

/// Whether a `mime` item is XMP. Its content encoding may be empty or
/// `deflate` (a zlib stream, as in HTTP); others are unsupported.
fn mime_kind(content_type: &[u8], encoding: &[u8]) -> Result<Option<Kind>, MetaError> {
    if !content_type.eq_ignore_ascii_case(XMP_MIME) {
        return Ok(None);
    }
    if encoding.is_empty() {
        Ok(Some(Kind::Xmp(false)))
    } else if encoding.eq_ignore_ascii_case(b"deflate") {
        Ok(Some(Kind::Xmp(true)))
    } else {
        Err(MetaError::Unsupported("HEIF XMP content encoding"))
    }
}

/// The Exif and XMP items, by ID.
fn items(b: &[u8], iinf: &Bx) -> Result<BTreeMap<u32, Kind>, MetaError> {
    let (v, _, mut c) = full(b, iinf, "HEIF iinf")?;
    let count = if v == 0 {
        usize::from(c.be_u16()?)
    } else {
        to_usize(c.be_u32()?, "HEIF iinf")?
    };
    if count > MAX_ITEMS {
        return Err(MetaError::Limit("HEIF item count"));
    }
    let start = iinf.data.start + if v == 0 { 6 } else { 8 };
    let mut seen = BTreeSet::new();
    let mut out = BTreeMap::new();
    for infe in boxes(b, start..iinf.data.end)? {
        if &infe.typ != b"infe" {
            continue;
        }
        if seen.len() == MAX_ITEMS {
            return Err(MetaError::Limit("HEIF item count"));
        }
        let (v, _, mut c) = full(b, &infe, "HEIF infe")?;
        let (id, kind) = match v {
            0 | 1 => {
                let id = u32::from(c.be_u16()?);
                c.skip(2)?;
                let _name = c.cstr();
                let content_type = c.cstr();
                let encoding = c.cstr();
                (id, mime_kind(content_type, encoding)?)
            }
            2 | 3 => {
                let id = if v == 2 {
                    u32::from(c.be_u16()?)
                } else {
                    c.be_u32()?
                };
                c.skip(2)?;
                let typ = c.take(4)?;
                let _name = c.cstr();
                let kind = match typ {
                    b"Exif" => Some(Kind::Exif),
                    b"mime" => {
                        let content_type = c.cstr();
                        let encoding = c.cstr();
                        mime_kind(content_type, encoding)?
                    }
                    _ => None,
                };
                (id, kind)
            }
            // An unknown version might hide a metadata item: fail closed.
            _ => return Err(MetaError::Unsupported("HEIF infe version")),
        };
        if !seen.insert(id) {
            return Err(MetaError::Malformed("HEIF item IDs"));
        }
        if let Some(kind) = kind {
            if out.len() == MAX_META_ITEMS {
                return Err(MetaError::Limit("HEIF metadata items"));
            }
            out.insert(id, kind);
        }
    }
    Ok(out)
}

/// One `iloc` entry.
#[derive(Debug)]
struct Loc {
    method: u16,
    data_ref: u16,
    base: u64,
    /// (offset, length) pairs, before the base and the area are added.
    extents: Vec<(u64, u64)>,
}

fn iloc(b: &[u8], bx: &Bx) -> Result<BTreeMap<u32, Loc>, MetaError> {
    let (v, _, mut c) = full(b, bx, "HEIF iloc")?;
    if v > 2 {
        return Err(MetaError::Unsupported("HEIF iloc version"));
    }
    let x = c.u8()?;
    let y = c.u8()?;
    let off_size = usize::from(x >> 4);
    let len_size = usize::from(x & 0xF);
    let base_size = usize::from(y >> 4);
    let idx_size = if v >= 1 { usize::from(y & 0xF) } else { 0 };
    if [off_size, len_size, base_size, idx_size]
        .iter()
        .any(|s| !matches!(s, 0 | 4 | 8))
    {
        return Err(MetaError::Malformed("HEIF iloc field size"));
    }
    let count = if v < 2 {
        u32::from(c.be_u16()?)
    } else {
        c.be_u32()?
    };
    if to_usize(count, "HEIF iloc")? > MAX_ITEMS {
        return Err(MetaError::Limit("HEIF item count"));
    }
    let mut out = BTreeMap::new();
    let mut total = 0usize;
    for _ in 0..count {
        let id = if v < 2 {
            u32::from(c.be_u16()?)
        } else {
            c.be_u32()?
        };
        let method = if v >= 1 { c.be_u16()? & 0xF } else { 0 };
        let data_ref = c.be_u16()?;
        let base = c.be_uint(base_size)?;
        let n = usize::from(c.be_u16()?);
        total += n;
        if total > MAX_EXTENTS {
            return Err(MetaError::Limit("HEIF extent count"));
        }
        let mut extents = Vec::with_capacity(n.min(c.remaining()));
        for _ in 0..n {
            c.be_uint(idx_size)?;
            let off = c.be_uint(off_size)?;
            let len = c.be_uint(len_size)?;
            extents.push((off, len));
        }
        let loc = Loc {
            method,
            data_ref,
            base,
            extents,
        };
        if out.insert(id, loc).is_some() {
            return Err(MetaError::Malformed("HEIF iloc item IDs"));
        }
    }
    Ok(out)
}

/// The file ranges of an item's extents, or `None` if its data is not in
/// this file's bytes (another item's, or another file's).
fn resolve(
    loc: &Loc,
    file: usize,
    idat: Option<&Range<usize>>,
) -> Result<Option<Vec<Range<usize>>>, MetaError> {
    const OUT: MetaError = MetaError::Truncated("HEIF item data");
    if loc.data_ref != 0 {
        return Ok(None);
    }
    let area = match loc.method {
        0 => 0..file,
        1 => idat.cloned().ok_or(MetaError::Malformed("HEIF idat"))?,
        _ => return Ok(None),
    };
    let mut out = Vec::with_capacity(loc.extents.len());
    for &(off, len) in &loc.extents {
        let start = loc
            .base
            .checked_add(off)
            .and_then(|s| usize::try_from(s).ok())
            .and_then(|s| s.checked_add(area.start))
            .filter(|&s| s <= area.end)
            .ok_or(OUT)?;
        let end = if len == 0 {
            area.end
        } else {
            usize::try_from(len)
                .ok()
                .and_then(|l| start.checked_add(l))
                .filter(|&e| e <= area.end)
                .ok_or(OUT)?
        };
        out.push(start..end);
    }
    Ok(Some(out))
}

/// One Exif or XMP item, located.
#[derive(Debug)]
struct MetaItem {
    kind: Kind,
    extents: Vec<Range<usize>>,
}

impl MetaItem {
    fn payload(&self, b: &[u8]) -> Vec<u8> {
        let mut p = Vec::new();
        for r in &self.extents {
            p.extend_from_slice(&b[r.clone()]);
        }
        p
    }
}

#[derive(Debug)]
struct Layout {
    meta_items: Vec<MetaItem>,
    primary: Option<u32>,
    iprp: Option<Bx>,
}

fn parse(b: &[u8]) -> Result<Layout, MetaError> {
    let top = boxes(b, 0..b.len())?;
    // Metadata in an image sequence's `moov` is not read: fail closed.
    let meta = one(&top, b"meta", "HEIF meta box count")?
        .ok_or(MetaError::Unsupported("HEIF without a top-level meta box"))?;
    let mdats: Vec<Range<usize>> = top
        .iter()
        .filter(|x| &x.typ == b"mdat")
        .map(|x| x.data.clone())
        .collect();
    if meta.data.len() < 4 {
        return Err(MetaError::Truncated("HEIF meta"));
    }
    let kids = boxes(b, meta.data.start + 4..meta.data.end)?;
    let primary = match one(&kids, b"pitm", "HEIF pitm")? {
        Some(p) => {
            let (v, _, mut c) = full(b, p, "HEIF pitm")?;
            Some(if v == 0 {
                u32::from(c.be_u16()?)
            } else {
                c.be_u32()?
            })
        }
        None => None,
    };
    let kinds = match one(&kids, b"iinf", "HEIF iinf")? {
        Some(x) => items(b, x)?,
        None => BTreeMap::new(),
    };
    let locs = match one(&kids, b"iloc", "HEIF iloc")? {
        Some(x) => iloc(b, x)?,
        None => BTreeMap::new(),
    };
    let idat = one(&kids, b"idat", "HEIF idat")?.map(|x| x.data.clone());

    // Every extent in the file, tagged with whether it is metadata.
    let mut all: Vec<(Range<usize>, bool)> = Vec::new();
    let mut meta_items = Vec::new();
    for (id, loc) in &locs {
        let kind = kinds.get(id).copied();
        let Some(extents) = resolve(loc, b.len(), idat.as_ref())? else {
            if kind.is_some() {
                return Err(MetaError::Unsupported("HEIF metadata item construction"));
            }
            continue;
        };
        all.extend(extents.iter().map(|r| (r.clone(), kind.is_some())));
        if let Some(kind) = kind {
            if loc.method == 0
                && !extents
                    .iter()
                    .all(|r| mdats.iter().any(|m| m.start <= r.start && r.end <= m.end))
            {
                return Err(MetaError::Unsupported("HEIF metadata outside mdat"));
            }
            let total = extents.iter().map(|r| r.len()).sum::<usize>();
            if total > MAX_ITEM {
                return Err(MetaError::Limit("HEIF metadata item"));
            }
            meta_items.push(MetaItem { kind, extents });
        }
    }
    if kinds.keys().any(|id| !locs.contains_key(id)) {
        return Err(MetaError::Malformed("HEIF item location"));
    }
    // A metadata extent may overlap nothing else: the strip writes to it.
    all.sort_by_key(|(r, _)| (r.start, r.end));
    let mut reach: Option<(usize, bool)> = None;
    for (r, is_meta) in &all {
        if r.is_empty() {
            continue;
        }
        if let Some((end, m)) = reach
            && r.start < end
            && (m || *is_meta)
        {
            return Err(MetaError::Malformed("HEIF metadata extents overlap"));
        }
        if reach.is_none_or(|(end, _)| r.end > end) {
            reach = Some((r.end, *is_meta));
        }
    }
    Ok(Layout {
        meta_items,
        primary,
        iprp: one(&kids, b"iprp", "HEIF iprp")?.cloned(),
    })
}

/// Where the TIFF header starts in an Exif item: after the 4-byte offset
/// field and the bytes it skips.
fn tiff_start(p: &[u8]) -> Result<usize, MetaError> {
    let skip = be_u32_at(p, 0).ok_or(MetaError::Truncated("HEIF Exif item"))?;
    to_usize(skip, "HEIF Exif item")?
        .checked_add(4)
        .filter(|&s| s <= p.len())
        .ok_or(MetaError::Malformed("HEIF Exif item"))
}

/// The XMP text of an item, inflated if it has a content encoding.
fn xmp_text(p: Vec<u8>, encoded: bool, budget: &mut Budget) -> Result<Vec<u8>, MetaError> {
    if encoded { budget.inflate(&p) } else { Ok(p) }
}

pub(crate) fn scan(b: &[u8], out: &mut Vec<Finding>) -> Result<(), MetaError> {
    let l = parse(b)?;
    let mut budget = Budget::new();
    for m in &l.meta_items {
        let p = m.payload(b);
        match m.kind {
            Kind::Exif => tiff::scan(&p[tiff_start(&p)?..], "Exif item", out)?,
            Kind::Xmp(enc) => xmp::scan(&xmp_text(p, enc, &mut budget)?, "XMP item", out)?,
        }
    }
    Ok(())
}

pub(crate) fn strip(b: &[u8], opts: StripOptions) -> Result<Vec<u8>, MetaError> {
    let l = parse(b)?;
    let mut out = b.to_vec();
    let mut budget = Budget::new();
    for m in &l.meta_items {
        let p = m.payload(b);
        let new = match m.kind {
            Kind::Exif => {
                let at = tiff_start(&p)?;
                tiff::scrub(&p[at..], opts)?.map(|t| [&p[..at], &t].concat())
            }
            Kind::Xmp(false) => xmp::scrub(&p, opts)?,
            Kind::Xmp(true) => {
                let text = xmp_text(p.clone(), true, &mut budget)?;
                if xmp::scrub(&text, opts)?.is_some() {
                    return Err(MetaError::Unsupported("compressed HEIF XMP item"));
                }
                None
            }
        };
        let Some(new) = new else { continue };
        if new.len() != p.len() {
            return Err(MetaError::StripCheck("HEIF item length"));
        }
        let mut at = 0;
        for r in &m.extents {
            out[r.clone()].copy_from_slice(&new[at..at + r.len()]);
            at += r.len();
        }
    }
    Ok(out)
}

/// The first Exif item's orientation, and the primary item's `irot` and
/// `imir` properties.
pub(crate) fn orientation(b: &[u8]) -> Result<Orientation, MetaError> {
    let l = parse(b)?;
    let mut o = Orientation::default();
    if let Some(m) = l.meta_items.iter().find(|m| m.kind == Kind::Exif) {
        let p = m.payload(b);
        o.exif = tiff::orientation(&p[tiff_start(&p)?..])?;
    }
    let (Some(primary), Some(iprp)) = (l.primary, &l.iprp) else {
        return Ok(o);
    };
    let kids = boxes(b, iprp.data.clone())?;
    let Some(ipco) = one(&kids, b"ipco", "HEIF ipco")? else {
        return Ok(o);
    };
    let props = boxes(b, ipco.data.clone())?;
    for ipma in kids.iter().filter(|x| &x.typ == b"ipma") {
        let (v, flags, mut c) = full(b, ipma, "HEIF ipma")?;
        let n = c.be_u32()?;
        if to_usize(n, "HEIF ipma")? > MAX_ITEMS {
            return Err(MetaError::Limit("HEIF item count"));
        }
        for _ in 0..n {
            let id = if v < 1 {
                u32::from(c.be_u16()?)
            } else {
                c.be_u32()?
            };
            let k = c.u8()?;
            for _ in 0..k {
                let index = if flags & 1 != 0 {
                    usize::from(c.be_u16()? & 0x7FFF)
                } else {
                    usize::from(c.u8()? & 0x7F)
                };
                if id != primary || index == 0 {
                    continue;
                }
                let prop = props
                    .get(index - 1)
                    .ok_or(MetaError::Malformed("HEIF ipma"))?;
                let first = b[prop.data.clone()].first().copied();
                match &prop.typ {
                    b"irot" => {
                        o.heif_rotation = Some(first.ok_or(MetaError::Truncated("HEIF irot"))? & 3)
                    }
                    b"imir" => {
                        o.heif_mirror = Some(first.ok_or(MetaError::Truncated("HEIF imir"))? & 1)
                    }
                    _ => {}
                }
            }
        }
    }
    Ok(o)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bx(typ: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut v = ((data.len() + 8) as u32).to_be_bytes().to_vec();
        v.extend_from_slice(typ);
        v.extend_from_slice(data);
        v
    }

    #[test]
    fn m9_heif_boxes_large_zero_and_bad_sizes() {
        let mut b = bx(b"ftyp", b"heic");
        // largesize
        b.extend_from_slice(&1u32.to_be_bytes());
        b.extend_from_slice(b"free");
        b.extend_from_slice(&20u64.to_be_bytes());
        b.extend_from_slice(&[0; 4]);
        // size 0: to the end
        b.extend_from_slice(&0u32.to_be_bytes());
        b.extend_from_slice(b"mdat");
        b.extend_from_slice(&[7; 3]);
        let got = boxes(&b, 0..b.len()).expect("parse");
        let types: Vec<&[u8; 4]> = got.iter().map(|x| &x.typ).collect();
        assert_eq!(types, vec![b"ftyp", b"free", b"mdat"]);
        assert_eq!(got[2].data.len(), 3);

        assert_eq!(
            boxes(b"\0\0\0\x04free", 0..8).err(),
            Some(MetaError::Malformed("HEIF box size"))
        );
        assert_eq!(
            boxes(b"\0\0\0\x10free", 0..8).err(),
            Some(MetaError::Truncated("HEIF box"))
        );
        assert_eq!(
            boxes(b"\0\0\0\x01free\xff\xff\xff\xff\xff\xff\xff\xff", 0..16).err(),
            Some(MetaError::Truncated("HEIF box"))
        );
        assert_eq!(
            boxes(b"\0\0\0\x08fr", 0..6).err(),
            Some(MetaError::Truncated("HEIF box"))
        );
        assert_eq!(
            boxes(b"\0\0\0\x18uuid", 0..8).err(),
            Some(MetaError::Truncated("HEIF box"))
        );
    }

    #[test]
    fn m9_heif_box_count_is_capped() {
        let b = bx(b"free", b"").repeat(MAX_BOXES + 1);
        assert_eq!(
            boxes(&b, 0..b.len()).err(),
            Some(MetaError::Limit("HEIF box count"))
        );
    }
}
