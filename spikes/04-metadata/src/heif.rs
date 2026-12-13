//! HEIF/HEIC (ISOBMFF) reader and in-place metadata rewriter (S12).
//!
//! EXIF and XMP are items: an `infe` of type `Exif`, and an `infe` of type
//! `mime` with content type `application/rdf+xml`. Their bytes sit where
//! `iloc` says (in `mdat`, or in `idat`). Removing an item would mean
//! rewriting `iinf`, `iloc`, `iref` and every offset after the change, so
//! this module never moves a byte: both approaches overwrite the item
//! payloads in place with data of the same length. Display orientation is
//! carried by the `irot` and `imir` properties of the primary item, which
//! are never touched.

use std::ops::Range;

use sha2::{Digest, Sha256};

use crate::{Approach, Edit, Error, Finding, Kind, Orientation, Policy, Result, tiff, xmp};

#[derive(Debug, Clone)]
pub struct BoxRef {
    pub typ: [u8; 4],
    pub start: usize,
    /// Payload (after size, type and any large size).
    pub body: Range<usize>,
}

impl BoxRef {
    pub fn end(&self) -> usize {
        self.body.end
    }
}

fn be(b: &[u8], at: usize, n: usize) -> Result<u64> {
    let s = b
        .get(at..at.checked_add(n).ok_or(Error("HEIF: overflow".into()))?)
        .ok_or(Error("HEIF: truncated".into()))?;
    Ok(s.iter().fold(0u64, |a, &x| (a << 8) | x as u64))
}

fn children(b: &[u8], range: Range<usize>) -> Result<Vec<BoxRef>> {
    let mut out = Vec::new();
    let mut p = range.start;
    while p + 8 <= range.end {
        let size32 = be(b, p, 4)? as usize;
        let typ = [b[p + 4], b[p + 5], b[p + 6], b[p + 7]];
        let (hdr, size) = match size32 {
            0 => (8, range.end - p),
            1 => (16, be(b, p + 8, 8)? as usize),
            s => (8, s),
        };
        let end = p.checked_add(size).ok_or(Error("HEIF: overflow".into()))?;
        if size < hdr || end > range.end {
            return Err(Error(format!(
                "HEIF: box {} has a bad size",
                String::from_utf8_lossy(&typ)
            )));
        }
        out.push(BoxRef {
            typ,
            start: p,
            body: p + hdr..end,
        });
        p = end;
        if out.len() > 100_000 {
            return Err(Error("HEIF: too many boxes".into()));
        }
    }
    Ok(out)
}

fn find<'a>(boxes: &'a [BoxRef], typ: &[u8; 4]) -> Option<&'a BoxRef> {
    boxes.iter().find(|x| &x.typ == typ)
}

#[derive(Debug, Clone)]
pub struct Item {
    pub id: u32,
    pub typ: [u8; 4],
    pub content_type: String,
    pub content_encoding: String,
}

#[derive(Debug, Clone)]
pub struct Loc {
    pub id: u32,
    pub method: u8,
    pub base: u64,
    pub extents: Vec<(u64, u64)>,
}

#[derive(Debug, Clone)]
pub struct Heif {
    pub primary: u32,
    pub items: Vec<Item>,
    pub locs: Vec<Loc>,
    pub idat: Option<Range<usize>>,
    /// Property boxes in `ipco`, in order (1-based indices in `ipma`).
    pub props: Vec<BoxRef>,
    /// item id -> property indices.
    pub assoc: Vec<(u32, Vec<u16>)>,
    /// (type, from, to).
    pub refs: Vec<([u8; 4], u32, Vec<u32>)>,
    pub meta: BoxRef,
    pub top: Vec<BoxRef>,
}

fn cstr(b: &[u8], p: &mut usize, end: usize) -> String {
    let s = &b[(*p).min(end)..end];
    let n = s.iter().position(|&x| x == 0).unwrap_or(s.len());
    let out = String::from_utf8_lossy(&s[..n]).to_string();
    *p += (n + 1).min(s.len());
    out
}

pub fn parse(b: &[u8]) -> Result<Heif> {
    let top = children(b, 0..b.len())?;
    let meta = find(&top, b"meta")
        .ok_or(Error("HEIF: no meta box".into()))?
        .clone();
    // meta is a FullBox: 4 bytes of version and flags.
    let mb = children(b, meta.body.start + 4..meta.body.end)?;

    let pitm = find(&mb, b"pitm").ok_or(Error("HEIF: no pitm".into()))?;
    let primary = if be(b, pitm.body.start, 1)? == 0 {
        be(b, pitm.body.start + 4, 2)?
    } else {
        be(b, pitm.body.start + 4, 4)?
    } as u32;

    let mut items = Vec::new();
    if let Some(iinf) = find(&mb, b"iinf") {
        let v = be(b, iinf.body.start, 1)?;
        let skip = if v == 0 { 2 } else { 4 };
        for infe in children(b, iinf.body.start + 4 + skip..iinf.body.end)? {
            if &infe.typ != b"infe" {
                continue;
            }
            let s = infe.body.start;
            let v = be(b, s, 1)?;
            if v < 2 {
                continue; // versions 0 and 1 carry no item_type
            }
            let (id, mut p) = if v == 2 {
                (be(b, s + 4, 2)? as u32, s + 6)
            } else {
                (be(b, s + 4, 4)? as u32, s + 8)
            };
            p += 2; // protection index
            let t = b.get(p..p + 4).ok_or(Error("HEIF: short infe".into()))?;
            let typ = [t[0], t[1], t[2], t[3]];
            p += 4;
            let _name = cstr(b, &mut p, infe.body.end);
            let (content_type, content_encoding) = if &typ == b"mime" {
                let ct = cstr(b, &mut p, infe.body.end);
                let ce = if p < infe.body.end {
                    cstr(b, &mut p, infe.body.end)
                } else {
                    String::new()
                };
                (ct, ce)
            } else {
                (String::new(), String::new())
            };
            items.push(Item {
                id,
                typ,
                content_type,
                content_encoding,
            });
        }
    }

    let mut locs = Vec::new();
    if let Some(iloc) = find(&mb, b"iloc") {
        let s = iloc.body.start;
        let v = be(b, s, 1)?;
        let sizes = be(b, s + 4, 2)? as u16;
        let off_sz = (sizes >> 12) as usize;
        let len_sz = ((sizes >> 8) & 0xF) as usize;
        let base_sz = ((sizes >> 4) & 0xF) as usize;
        let idx_sz = if v >= 1 { (sizes & 0xF) as usize } else { 0 };
        let mut p = s + 6;
        let count = if v < 2 {
            let c = be(b, p, 2)?;
            p += 2;
            c
        } else {
            let c = be(b, p, 4)?;
            p += 4;
            c
        };
        for _ in 0..count {
            let id = if v < 2 {
                let x = be(b, p, 2)?;
                p += 2;
                x
            } else {
                let x = be(b, p, 4)?;
                p += 4;
                x
            } as u32;
            let method = if v >= 1 {
                let m = (be(b, p, 2)? & 0xF) as u8;
                p += 2;
                m
            } else {
                0
            };
            p += 2; // data_reference_index
            let base = be(b, p, base_sz)?;
            p += base_sz;
            let n = be(b, p, 2)?;
            p += 2;
            let mut extents = Vec::new();
            for _ in 0..n {
                p += idx_sz;
                let off = be(b, p, off_sz)?;
                p += off_sz;
                let len = be(b, p, len_sz)?;
                p += len_sz;
                extents.push((off, len));
            }
            locs.push(Loc {
                id,
                method,
                base,
                extents,
            });
            if p > iloc.body.end {
                return Err(Error("HEIF: iloc overrun".into()));
            }
        }
    }

    let idat = find(&mb, b"idat").map(|x| x.body.clone());

    let mut props = Vec::new();
    let mut assoc = Vec::new();
    if let Some(iprp) = find(&mb, b"iprp") {
        let ib = children(b, iprp.body.clone())?;
        if let Some(ipco) = find(&ib, b"ipco") {
            props = children(b, ipco.body.clone())?;
        }
        for ipma in ib.iter().filter(|x| &x.typ == b"ipma") {
            let s = ipma.body.start;
            let v = be(b, s, 1)?;
            let flags = be(b, s + 1, 3)?;
            let n = be(b, s + 4, 4)?;
            let mut p = s + 8;
            for _ in 0..n {
                let id = if v < 1 {
                    let x = be(b, p, 2)?;
                    p += 2;
                    x
                } else {
                    let x = be(b, p, 4)?;
                    p += 4;
                    x
                } as u32;
                let k = be(b, p, 1)?;
                p += 1;
                let mut idx = Vec::new();
                for _ in 0..k {
                    if flags & 1 != 0 {
                        idx.push((be(b, p, 2)? & 0x7FFF) as u16);
                        p += 2;
                    } else {
                        idx.push((be(b, p, 1)? & 0x7F) as u16);
                        p += 1;
                    }
                }
                assoc.push((id, idx));
            }
        }
    }

    let mut refs = Vec::new();
    if let Some(iref) = find(&mb, b"iref") {
        let v = be(b, iref.body.start, 1)?;
        let w = if v == 0 { 2 } else { 4 };
        for r in children(b, iref.body.start + 4..iref.body.end)? {
            let mut p = r.body.start;
            let from = be(b, p, w)? as u32;
            p += w;
            let n = be(b, p, 2)?;
            p += 2;
            let mut to = Vec::new();
            for _ in 0..n {
                to.push(be(b, p, w)? as u32);
                p += w;
            }
            refs.push((r.typ, from, to));
        }
    }

    Ok(Heif {
        primary,
        items,
        locs,
        idat,
        props,
        assoc,
        refs,
        meta,
        top,
    })
}

impl Heif {
    /// Absolute file ranges of an item's extents (construction methods 0
    /// and 1).
    pub fn ranges(&self, b: &[u8], id: u32) -> Result<Vec<Range<usize>>> {
        let loc = self
            .locs
            .iter()
            .find(|l| l.id == id)
            .ok_or(Error(format!("HEIF: no iloc for item {id}")))?;
        let (origin, limit) = match loc.method {
            0 => (0usize, b.len()),
            1 => {
                let idat = self.idat.clone().ok_or(Error("HEIF: no idat".into()))?;
                (idat.start, idat.end)
            }
            m => return Err(Error(format!("HEIF: construction method {m} unsupported"))),
        };
        let mut out = Vec::new();
        for &(off, len) in &loc.extents {
            let start = origin
                .checked_add(loc.base as usize)
                .and_then(|x| x.checked_add(off as usize))
                .ok_or(Error("HEIF: overflow".into()))?;
            let end = if len == 0 {
                limit
            } else {
                start
                    .checked_add(len as usize)
                    .ok_or(Error("HEIF: overflow".into()))?
            };
            if end > limit || start > end {
                return Err(Error("HEIF: extent out of range".into()));
            }
            out.push(start..end);
        }
        Ok(out)
    }

    pub fn item_bytes(&self, b: &[u8], id: u32) -> Result<Vec<u8>> {
        Ok(self
            .ranges(b, id)?
            .into_iter()
            .flat_map(|r| b[r].iter().copied())
            .collect())
    }

    fn props_of(&self, id: u32) -> Vec<&BoxRef> {
        self.assoc
            .iter()
            .filter(|(i, _)| *i == id)
            .flat_map(|(_, idx)| idx.iter())
            .filter_map(|&k| (k as usize).checked_sub(1).and_then(|k| self.props.get(k)))
            .collect()
    }

    fn is_exif(i: &Item) -> bool {
        &i.typ == b"Exif"
    }

    fn is_xmp(i: &Item) -> bool {
        &i.typ == b"mime" && i.content_type == "application/rdf+xml"
    }

    /// Items that carry metadata rather than coded image data.
    pub fn is_metadata(i: &Item) -> bool {
        Self::is_exif(i) || &i.typ == b"mime" || &i.typ == b"uri "
    }
}

/// The HEIF Exif item starts with a 4-byte offset to the TIFF header.
fn exif_tiff_offset(payload: &[u8]) -> Option<usize> {
    let o = u32::from_be_bytes(payload.get(0..4)?.try_into().ok()?) as usize;
    let s = 4usize.checked_add(o)?;
    (s <= payload.len()).then_some(s)
}

pub fn detect(b: &[u8]) -> Result<Vec<Finding>> {
    let h = parse(b)?;
    let mut out = Vec::new();
    for i in &h.items {
        if Heif::is_exif(i) {
            let data = h.item_bytes(b, i.id)?;
            match exif_tiff_offset(&data) {
                Some(s) => out.extend(crate::scan_exif_payload(&data[s..], "HEIF Exif item")),
                None => out.push(Finding {
                    kind: Kind::Unparsed,
                    field: "Exif item (bad header offset)".into(),
                    container: "HEIF Exif item".into(),
                }),
            }
        } else if Heif::is_xmp(i) {
            if !i.content_encoding.is_empty() {
                out.push(Finding {
                    kind: Kind::Unparsed,
                    field: format!("XMP item (content encoding {})", i.content_encoding),
                    container: "HEIF mime item".into(),
                });
                continue;
            }
            let data = h.item_bytes(b, i.id)?;
            out.extend(crate::scan_xmp_payload(&data, "HEIF XMP item"));
        }
    }
    Ok(out)
}

pub fn orientation(b: &[u8]) -> Result<Orientation> {
    let h = parse(b)?;
    let mut o = Orientation::default();
    for p in h.props_of(h.primary) {
        match &p.typ {
            b"irot" => o.irot = b.get(p.body.start).map(|x| x & 3),
            b"imir" => o.imir = b.get(p.body.start).map(|x| x & 1),
            _ => {}
        }
    }
    if let Some(i) = h.items.iter().find(|i| Heif::is_exif(i)) {
        let data = h.item_bytes(b, i.id)?;
        o.exif = exif_tiff_offset(&data).and_then(|s| tiff::orientation(&data[s..]));
    }
    Ok(o)
}

/// Writes `data` back over the item's extents. `data` must have the
/// item's exact length.
fn write_back(out: &mut [u8], ranges: &[Range<usize>], data: &[u8]) -> Result<()> {
    let total: usize = ranges.iter().map(|r| r.len()).sum();
    if total != data.len() {
        return Err(Error("HEIF: in-place edit changed the length".into()));
    }
    let mut p = 0;
    for r in ranges {
        out[r.clone()].copy_from_slice(&data[p..p + r.len()]);
        p += r.len();
    }
    Ok(())
}

pub fn strip(b: &[u8], approach: Approach, policy: &Policy) -> Result<Vec<u8>> {
    let h = parse(b)?;
    let mut out = b.to_vec();
    for i in &h.items {
        let exif = Heif::is_exif(i);
        let xmp_item = Heif::is_xmp(i);
        if !exif && !xmp_item {
            continue;
        }
        let ranges = h.ranges(b, i.id)?;
        let data = h.item_bytes(b, i.id)?;
        let new = if exif {
            let Some(s) = exif_tiff_offset(&data) else {
                return Err(Error("HEIF: Exif item header".into()));
            };
            let edit = match approach {
                Approach::Scrub => crate::scrub_exif_payload(&data[s..], policy),
                Approach::Replace => Edit::Remove,
            };
            let tiff_new = match edit {
                Edit::Keep => continue,
                Edit::Replace(v) => v,
                // (c): same-length minimal EXIF, zero padded. Keeps
                // Orientation when it can be read.
                Edit::Remove => {
                    let payload = &data[s..];
                    let o = crate::exif_payload_orientation(payload);
                    let le = crate::exif_payload_little_endian(payload);
                    let ts = crate::exif_tiff_start(payload);
                    let mut v = payload[..ts].to_vec();
                    v.extend(match o {
                        Some(o) => tiff::minimal_exif(o, le),
                        None => empty_tiff(le),
                    });
                    if v.len() > payload.len() {
                        return Err(Error("HEIF: Exif item too small for minimal EXIF".into()));
                    }
                    v.resize(payload.len(), 0);
                    v
                }
            };
            let mut v = data[..s].to_vec();
            v.extend(tiff_new);
            v
        } else {
            let edit = if !i.content_encoding.is_empty() {
                Edit::Remove
            } else {
                match approach {
                    Approach::Scrub => crate::scrub_xmp_payload(&data, policy),
                    Approach::Replace => Edit::Remove,
                }
            };
            match edit {
                Edit::Keep => continue,
                Edit::Replace(v) => v,
                Edit::Remove => xmp::empty_packet(data.len())
                    .ok_or(Error("HEIF: XMP item too small for an empty packet".into()))?,
            }
        };
        write_back(&mut out, &ranges, &new)?;
    }
    Ok(out)
}

/// Replaces the TIFF part of the Exif item with `f(tiff)`, zero padded to
/// the same length (in place), for the crate comparison. Fails if the new
/// TIFF is longer.
pub fn map_exif(b: &[u8], f: &dyn Fn(&[u8]) -> Option<Vec<u8>>) -> Result<Vec<u8>> {
    let h = parse(b)?;
    let mut out = b.to_vec();
    for i in h.items.iter().filter(|i| Heif::is_exif(i)) {
        let ranges = h.ranges(b, i.id)?;
        let data = h.item_bytes(b, i.id)?;
        let s = exif_tiff_offset(&data).ok_or(Error("HEIF: Exif item header".into()))?;
        let s = s + crate::exif_tiff_start(&data[s..]);
        let Some(t) = f(&data[s..]) else { continue };
        if t.len() > data.len() - s {
            return Err(Error("HEIF: rebuilt EXIF is longer than the item".into()));
        }
        let mut v = data[..s].to_vec();
        v.extend(t);
        v.resize(data.len(), 0);
        write_back(&mut out, &ranges, &v)?;
    }
    Ok(out)
}

fn empty_tiff(le: bool) -> Vec<u8> {
    let mut v = if le {
        b"II\x2a\x00\x08\x00\x00\x00".to_vec()
    } else {
        b"MM\x00\x2a\x00\x00\x00\x08".to_vec()
    };
    v.extend_from_slice(&[0; 6]); // zero entries, no next IFD
    v
}

/// Ranges of every metadata item's extents (for the "nothing else moved"
/// check).
pub fn metadata_ranges(b: &[u8]) -> Result<Vec<Range<usize>>> {
    let h = parse(b)?;
    let mut out = Vec::new();
    for i in h.items.iter().filter(|i| Heif::is_metadata(i)) {
        out.extend(h.ranges(b, i.id)?);
    }
    Ok(out)
}

/// SHA-256 over the coded image data: for every non-metadata item (the
/// primary image, grid tiles, thumbnails, auxiliary images), its id, type,
/// extent bytes and the raw bytes of its associated properties (`hvcC`,
/// `ispe`, `colr`, `irot`, `imir`, …), plus the `iref` graph.
pub fn coded_digest(b: &[u8]) -> Result<String> {
    let h = parse(b)?;
    let mut hasher = Sha256::new();
    let mut items: Vec<&Item> = h.items.iter().filter(|i| !Heif::is_metadata(i)).collect();
    items.sort_by_key(|i| i.id);
    for i in items {
        hasher.update(i.id.to_be_bytes());
        hasher.update(i.typ);
        for r in h.ranges(b, i.id)? {
            hasher.update(&b[r]);
        }
        for p in h.props_of(i.id) {
            hasher.update(&b[p.start..p.end()]);
        }
    }
    let mut refs = h.refs.clone();
    refs.sort();
    for (t, from, to) in refs {
        hasher.update(t);
        hasher.update(from.to_be_bytes());
        for x in to {
            hasher.update(x.to_be_bytes());
        }
    }
    hasher.update(h.primary.to_be_bytes());
    Ok(hex(&hasher.finalize()))
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn item_kinds(b: &[u8]) -> Result<Vec<String>> {
    let h = parse(b)?;
    let mut out = Vec::new();
    for i in &h.items {
        let ranges = h.ranges(b, i.id).unwrap_or_default();
        let len: usize = ranges.iter().map(|r| r.len()).sum();
        let props: Vec<String> = h
            .props_of(i.id)
            .iter()
            .map(|p| String::from_utf8_lossy(&p.typ).to_string())
            .collect();
        out.push(format!(
            "item {} '{}'{}{} ({} bytes in {} extent(s)){}",
            i.id,
            String::from_utf8_lossy(&i.typ),
            if i.content_type.is_empty() {
                String::new()
            } else {
                format!(" {}", i.content_type)
            },
            if i.id == h.primary { " primary" } else { "" },
            len,
            ranges.len(),
            if props.is_empty() {
                String::new()
            } else {
                format!(" props [{}]", props.join(", "))
            }
        ));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn s12_heif_rejects_garbage_without_panicking() {
        assert!(parse(b"\x00\x00\x00\x10ftypheic\x00\x00\x00\x00").is_err());
        assert!(parse(b"\x00\x00\x00\x10ftypheic\x00\x00\x00\x00\xff\xff\xff\xffmeta").is_err());
    }
}
