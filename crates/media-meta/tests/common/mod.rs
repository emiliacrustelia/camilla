//! Test helpers: builders for small synthetic images, fixture loading, and
//! independent readers for the coded image data the strip must keep
//! byte-identical (DEC-19, S12 "coded data").
//!
//! Each test file uses a different subset. Test helpers may panic
//! (.claude/rules/rust.md: unwrap and expect in tests only).
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use media_meta::{Finding, FindingKind};

/// A fixture from `tests/fixtures/` (copied byte-exact from
/// `spikes/04-metadata/fixtures/`, S12).
pub fn fixture(name: &str) -> Vec<u8> {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// One TIFF entry: the value bytes are already in the TIFF's byte order.
#[derive(Debug, Clone)]
pub struct Ent {
    pub tag: u16,
    pub typ: u16,
    pub value: Vec<u8>,
}

fn type_size(typ: u16) -> usize {
    match typ {
        3 | 8 => 2,
        4 | 9 | 11 => 4,
        5 | 10 | 12 => 8,
        _ => 1,
    }
}

pub fn ascii(tag: u16, s: &str) -> Ent {
    let mut value = s.as_bytes().to_vec();
    value.push(0);
    Ent { tag, typ: 2, value }
}

pub fn short(tag: u16, v: u16, le: bool) -> Ent {
    let value = if le { v.to_le_bytes() } else { v.to_be_bytes() }.to_vec();
    Ent { tag, typ: 3, value }
}

pub fn long(tag: u16, v: u32, le: bool) -> Ent {
    let value = if le { v.to_le_bytes() } else { v.to_be_bytes() }.to_vec();
    Ent { tag, typ: 4, value }
}

pub fn undefined(tag: u16, bytes: &[u8]) -> Ent {
    Ent {
        tag,
        typ: 7,
        value: bytes.to_vec(),
    }
}

pub fn rationals(tag: u16, vals: &[(u32, u32)], le: bool) -> Ent {
    let mut value = Vec::new();
    for &(n, d) in vals {
        for v in [n, d] {
            value.extend(if le { v.to_le_bytes() } else { v.to_be_bytes() });
        }
    }
    Ent { tag, typ: 5, value }
}

/// A TIFF payload with IFD0, and an Exif and a GPS IFD when their lists are
/// not empty (their pointers are added to IFD0).
pub fn tiff(le: bool, mut ifd0: Vec<Ent>, exif: Vec<Ent>, gps: Vec<Ent>) -> Vec<u8> {
    let ifd_len = |n: usize| 2 + 12 * n + 4;
    let n0 = ifd0.len() + usize::from(!exif.is_empty()) + usize::from(!gps.is_empty());
    let exif_pos = 8 + ifd_len(n0);
    let gps_pos = exif_pos
        + if exif.is_empty() {
            0
        } else {
            ifd_len(exif.len())
        };
    let data_pos = gps_pos
        + if gps.is_empty() {
            0
        } else {
            ifd_len(gps.len())
        };
    if !exif.is_empty() {
        ifd0.push(long(0x8769, exif_pos as u32, le));
    }
    if !gps.is_empty() {
        ifd0.push(long(0x8825, gps_pos as u32, le));
    }
    let u16b = |v: u16| if le { v.to_le_bytes() } else { v.to_be_bytes() };
    let u32b = |v: u32| if le { v.to_le_bytes() } else { v.to_be_bytes() };
    let mut out = vec![0u8; data_pos];
    out[0..4].copy_from_slice(if le { b"II\x2a\x00" } else { b"MM\x00\x2a" });
    out[4..8].copy_from_slice(&u32b(8));
    let mut extra: Vec<u8> = Vec::new();
    for (pos, mut ents) in [(8, ifd0), (exif_pos, exif), (gps_pos, gps)] {
        if ents.is_empty() {
            continue;
        }
        ents.sort_by_key(|e| e.tag);
        out[pos..pos + 2].copy_from_slice(&u16b(ents.len() as u16));
        for (i, e) in ents.iter().enumerate() {
            let at = pos + 2 + 12 * i;
            out[at..at + 2].copy_from_slice(&u16b(e.tag));
            out[at + 2..at + 4].copy_from_slice(&u16b(e.typ));
            let count = (e.value.len() / type_size(e.typ)) as u32;
            out[at + 4..at + 8].copy_from_slice(&u32b(count));
            if e.value.len() <= 4 {
                out[at + 8..at + 8 + e.value.len()].copy_from_slice(&e.value);
            } else {
                let off = (data_pos + extra.len()) as u32;
                out[at + 8..at + 12].copy_from_slice(&u32b(off));
                extra.extend_from_slice(&e.value);
                if extra.len() % 2 == 1 {
                    extra.push(0);
                }
            }
        }
    }
    out.extend(extra);
    out
}

/// A marker segment.
pub fn segment(marker: u8, payload: &[u8]) -> Vec<u8> {
    let mut v = vec![0xFF, marker];
    v.extend_from_slice(&((payload.len() + 2) as u16).to_be_bytes());
    v.extend_from_slice(payload);
    v
}

/// A one-scan SOS with stuffed zeros and a restart marker, then EOI.
pub const JPEG_SCAN: &[u8] = &[
    0xFF, 0xDA, 0x00, 0x08, 0x01, 0x01, 0x00, 0x00, 0x3F, 0x00, 0x12, 0xFF, 0x00, 0x34, 0xFF, 0xD0,
    0x56, 0xFF, 0xD9,
];

/// SOI, the segments, [`JPEG_SCAN`], then `trailer`.
pub fn jpeg(segments: &[Vec<u8>], trailer: &[u8]) -> Vec<u8> {
    let mut v = vec![0xFF, 0xD8];
    for s in segments {
        v.extend_from_slice(s);
    }
    v.extend_from_slice(JPEG_SCAN);
    v.extend_from_slice(trailer);
    v
}

/// An APP1 Exif segment.
pub fn app1_exif(tiff: &[u8]) -> Vec<u8> {
    let mut p = b"Exif\0\0".to_vec();
    p.extend_from_slice(tiff);
    segment(0xE1, &p)
}

/// JPEG coded data: from the first SOS to the first EOI after it (true for
/// one-scan baseline files such as the fixtures, whose scan data can't hold
/// FF D9).
pub fn jpeg_coded(b: &[u8]) -> &[u8] {
    let mut p = 2;
    while b[p] == 0xFF && b[p + 1] != 0xDA {
        let len = u16::from_be_bytes([b[p + 2], b[p + 3]]) as usize;
        p += 2 + len;
    }
    let eoi = p
        + b[p..]
            .windows(2)
            .position(|w| w == [0xFF, 0xD9])
            .expect("EOI")
        + 2;
    &b[p..eoi]
}

/// The payloads of every JPEG segment before SOS: (marker, payload).
pub fn jpeg_segments(b: &[u8]) -> Vec<(u8, Vec<u8>)> {
    let mut out = Vec::new();
    let mut p = 2;
    while b[p] == 0xFF && b[p + 1] != 0xDA {
        let len = u16::from_be_bytes([b[p + 2], b[p + 3]]) as usize;
        out.push((b[p + 1], b[p + 4..p + 2 + len].to_vec()));
        p += 2 + len;
    }
    out
}

/// Whether `needle` occurs in `hay`.
pub fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

/// Findings of one kind.
pub fn of_kind(f: &[Finding], kind: FindingKind) -> Vec<&Finding> {
    f.iter().filter(|x| x.kind == kind).collect()
}

/// S12's detection table splits location into GPS and other location: GPS
/// is the EXIF GPS IFD and the XMP `exif:GPS*` properties.
pub fn is_gps(f: &Finding) -> bool {
    f.kind == FindingKind::Location
        && (f.field.starts_with("EXIF GPS") || f.field.starts_with("XMP exif:GPS"))
}

/// Counts in S12's Detection table order: GPS, Location, Owner, Serial,
/// Author.
pub fn s12_counts(f: &[Finding]) -> [usize; 5] {
    let gps = f.iter().filter(|x| is_gps(x)).count();
    [
        gps,
        of_kind(f, FindingKind::Location).len() - gps,
        of_kind(f, FindingKind::Owner).len(),
        of_kind(f, FindingKind::Serial).len(),
        of_kind(f, FindingKind::AuthorCredit).len(),
    ]
}

pub const NS_EXIF: &str = "http://ns.adobe.com/exif/1.0/";
pub const NS_AUX: &str = "http://ns.adobe.com/exif/1.0/aux/";
pub const NS_DC: &str = "http://purl.org/dc/elements/1.1/";
pub const NS_PHOTOSHOP: &str = "http://ns.adobe.com/photoshop/1.0/";
pub const NS_XMP_NOTE: &str = "http://ns.adobe.com/xmp/note/";
pub const NS_GCAMERA: &str = "http://ns.google.com/photos/1.0/camera/";

/// The APP1 XMP signature.
pub const XMP_SIG: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
/// The APP1 Extended XMP signature.
pub const EXT_XMP_SIG: &[u8] = b"http://ns.adobe.com/xmp/extension/\0";

/// An XMP packet with one property element per `(namespace, prefix, name,
/// value)`.
pub fn xmp_packet(props: &[(&str, &str, &str, &str)]) -> Vec<u8> {
    let mut s = String::from(
        "<x:xmpmeta xmlns:x='adobe:ns:meta/'><rdf:RDF xmlns:rdf='http://www.w3.org/1999/02/22-rdf-syntax-ns#'><rdf:Description rdf:about=''>",
    );
    for (ns, prefix, name, value) in props {
        s.push_str(&format!(
            "<{prefix}:{name} xmlns:{prefix}='{ns}'>{value}</{prefix}:{name}>"
        ));
    }
    s.push_str("</rdf:Description></rdf:RDF></x:xmpmeta>");
    s.into_bytes()
}

/// One APP1 Extended XMP chunk.
pub fn ext_xmp_chunk(guid: &[u8; 32], full: usize, off: usize, data: &[u8]) -> Vec<u8> {
    let mut p = EXT_XMP_SIG.to_vec();
    p.extend_from_slice(guid);
    p.extend_from_slice(&(full as u32).to_be_bytes());
    p.extend_from_slice(&(off as u32).to_be_bytes());
    p.extend_from_slice(data);
    segment(0xE1, &p)
}

/// PNG chunks as `(type, data)`, up to `IEND`, checking every CRC.
pub fn png_chunks(b: &[u8]) -> Vec<([u8; 4], Vec<u8>)> {
    assert!(b.starts_with(b"\x89PNG\r\n\x1a\n"));
    let mut out = Vec::new();
    let mut p = 8;
    while p < b.len() {
        let len = u32::from_be_bytes(b[p..p + 4].try_into().unwrap()) as usize;
        let typ: [u8; 4] = b[p + 4..p + 8].try_into().unwrap();
        let data = b[p + 8..p + 8 + len].to_vec();
        let crc = u32::from_be_bytes(b[p + 8 + len..p + 12 + len].try_into().unwrap());
        assert_eq!(
            crc,
            png_crc(&typ, &data),
            "CRC of {}",
            String::from_utf8_lossy(&typ)
        );
        out.push((typ, data));
        p += 12 + len;
        if &typ == b"IEND" {
            break;
        }
    }
    out
}

/// A PNG from `(type, data)` chunks.
pub fn png(chunks: &[([u8; 4], Vec<u8>)]) -> Vec<u8> {
    let mut b = b"\x89PNG\r\n\x1a\n".to_vec();
    for (typ, data) in chunks {
        b.extend_from_slice(&(data.len() as u32).to_be_bytes());
        b.extend_from_slice(typ);
        b.extend_from_slice(data);
        b.extend_from_slice(&png_crc(typ, data).to_be_bytes());
    }
    b
}

/// CRC-32 as PNG uses it, bit by bit (independent of the crate's table).
pub fn png_crc(typ: &[u8], data: &[u8]) -> u32 {
    let mut c = !0u32;
    for &x in typ.iter().chain(data) {
        c ^= u32::from(x);
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
    }
    !c
}

/// The data of every chunk of one type, in order.
pub fn png_data(b: &[u8], typ: &[u8; 4]) -> Vec<Vec<u8>> {
    png_chunks(b)
        .into_iter()
        .filter(|(t, _)| t == typ)
        .map(|(_, d)| d)
        .collect()
}

/// Photoshop resources (after the "Photoshop 3.0" signature) as `(id,
/// data range)`, read independently of the crate.
pub fn irb_resources(irb: &[u8]) -> Vec<(u16, std::ops::Range<usize>)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 12 <= irb.len() && &irb[i..i + 4] == b"8BIM" {
        let id = u16::from_be_bytes([irb[i + 4], irb[i + 5]]);
        let name = irb[i + 6] as usize;
        let size_at = i + 6 + (1 + name).next_multiple_of(2);
        let size = u32::from_be_bytes(irb[size_at..size_at + 4].try_into().unwrap()) as usize;
        let data = size_at + 4..size_at + 4 + size;
        i = data.end + size % 2;
        out.push((id, data));
    }
    out
}

/// IIM datasets as `(record, dataset, value range)`, standard lengths
/// only (the fixtures use no extended lengths).
pub fn iim_datasets(iim: &[u8]) -> Vec<(u8, u8, std::ops::Range<usize>)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 5 <= iim.len() && iim[i] == 0x1C {
        let len = u16::from_be_bytes([iim[i + 3], iim[i + 4]]);
        assert!(len & 0x8000 == 0, "extended length");
        let value = i + 5..i + 5 + len as usize;
        out.push((iim[i + 1], iim[i + 2], value.clone()));
        i = value.end;
    }
    out
}

/// WebP chunks as `(fourcc, data range)`, inside the RIFF.
pub fn webp_chunks(b: &[u8]) -> Vec<([u8; 4], std::ops::Range<usize>)> {
    assert_eq!(&b[0..4], b"RIFF");
    assert_eq!(&b[8..12], b"WEBP");
    let end = 8 + u32::from_le_bytes(b[4..8].try_into().unwrap()) as usize;
    let mut out = Vec::new();
    let mut p = 12;
    while p < end {
        let fourcc: [u8; 4] = b[p..p + 4].try_into().unwrap();
        let size = u32::from_le_bytes(b[p + 4..p + 8].try_into().unwrap()) as usize;
        out.push((fourcc, p + 8..p + 8 + size));
        p += 8 + size + size % 2;
    }
    out
}

/// The data of every WebP chunk of one type, in order.
pub fn webp_data(b: &[u8], fourcc: &[u8; 4]) -> Vec<Vec<u8>> {
    webp_chunks(b)
        .into_iter()
        .filter(|(f, _)| f == fourcc)
        .map(|(_, r)| b[r].to_vec())
        .collect()
}

/// One item for [`heic`].
#[derive(Debug, Clone)]
pub struct HeifItem {
    pub id: u16,
    /// `hvc1`, `Exif` or `mime`.
    pub typ: [u8; 4],
    /// For `mime` items: content type and content encoding.
    pub mime: Option<(&'static str, &'static str)>,
    pub data: Vec<u8>,
    /// Stored in `idat` (construction method 1) instead of `mdat`.
    pub in_idat: bool,
    /// An absolute file offset to claim in `iloc` instead of the real one.
    pub claim_at: Option<u32>,
}

impl HeifItem {
    pub fn new(id: u16, typ: &[u8; 4], data: Vec<u8>) -> Self {
        HeifItem {
            id,
            typ: *typ,
            mime: None,
            data,
            in_idat: false,
            claim_at: None,
        }
    }

    /// An Exif item: offset field 6, "Exif\0\0", then the TIFF.
    pub fn exif(id: u16, tiff: &[u8]) -> Self {
        Self::new(
            id,
            b"Exif",
            [&[0, 0, 0, 6], b"Exif\0\0".as_slice(), tiff].concat(),
        )
    }

    /// An XMP item.
    pub fn xmp(id: u16, data: Vec<u8>, encoding: &'static str) -> Self {
        let mut it = Self::new(id, b"mime", data);
        it.mime = Some(("application/rdf+xml", encoding));
        it
    }
}

/// An ISO BMFF box.
pub fn bmff(typ: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut v = ((data.len() + 8) as u32).to_be_bytes().to_vec();
    v.extend_from_slice(typ);
    v.extend_from_slice(data);
    v
}

/// A full box (version 0, flags 0).
fn full_box(typ: &[u8; 4], data: &[u8]) -> Vec<u8> {
    bmff(typ, &[&[0, 0, 0, 0], data].concat())
}

/// A minimal HEIC: `ftyp`, `meta` (hdlr, pitm, iinf with infe v2, iprp
/// with the primary item's `irot`/`imir`, idat, iloc v1), then `mdat`.
pub fn heic(items: &[HeifItem], primary: u16, irot: Option<u8>, imir: Option<u8>) -> Vec<u8> {
    let ftyp = bmff(b"ftyp", b"heic\0\0\0\0mif1heic");
    let build = |mdat_data_at: usize| -> (Vec<u8>, Vec<u8>) {
        let hdlr = full_box(b"hdlr", b"\0\0\0\0pict\0\0\0\0\0\0\0\0\0\0\0\0\0");
        let pitm = full_box(b"pitm", &primary.to_be_bytes());
        let mut iinf = (items.len() as u16).to_be_bytes().to_vec();
        for it in items {
            let mut d = vec![2, 0, 0, 0];
            d.extend_from_slice(&it.id.to_be_bytes());
            d.extend_from_slice(&[0, 0]);
            d.extend_from_slice(&it.typ);
            d.push(0);
            if let Some((ct, enc)) = it.mime {
                d.extend_from_slice(ct.as_bytes());
                d.push(0);
                d.extend_from_slice(enc.as_bytes());
                d.push(0);
            }
            iinf.extend(bmff(b"infe", &d));
        }
        let iinf = full_box(b"iinf", &iinf);
        let mut ipco = Vec::new();
        let mut assoc = Vec::new();
        for (typ, v) in [(b"irot", irot), (b"imir", imir)] {
            if let Some(v) = v {
                ipco.extend(bmff(typ, &[v]));
                assoc.push(0x80 | (assoc.len() as u8 + 1));
            }
        }
        let mut ipma = 1u32.to_be_bytes().to_vec();
        ipma.extend_from_slice(&primary.to_be_bytes());
        ipma.push(assoc.len() as u8);
        ipma.extend(assoc);
        let iprp = bmff(
            b"iprp",
            &[bmff(b"ipco", &ipco), full_box(b"ipma", &ipma)].concat(),
        );
        let mut idat = Vec::new();
        let mut mdat = Vec::new();
        let mut iloc = vec![1, 0, 0, 0, 0x44, 0x00];
        iloc.extend_from_slice(&(items.len() as u16).to_be_bytes());
        for it in items {
            let (method, off) = if it.in_idat {
                (1u16, idat.len())
            } else {
                (0u16, mdat_data_at + mdat.len())
            };
            let off = it.claim_at.unwrap_or(off as u32);
            iloc.extend_from_slice(&it.id.to_be_bytes());
            iloc.extend_from_slice(&method.to_be_bytes());
            iloc.extend_from_slice(&[0, 0, 0, 1]);
            iloc.extend_from_slice(&off.to_be_bytes());
            iloc.extend_from_slice(&(it.data.len() as u32).to_be_bytes());
            if it.in_idat {
                idat.extend_from_slice(&it.data);
            } else {
                mdat.extend_from_slice(&it.data);
            }
        }
        let mut meta = [hdlr, pitm, iinf, iprp].concat();
        if !idat.is_empty() {
            meta.extend(bmff(b"idat", &idat));
        }
        // Version 1 is in `iloc` already.
        meta.extend(bmff(b"iloc", &iloc));
        (full_box(b"meta", &meta), bmff(b"mdat", &mdat))
    };
    let (meta, _) = build(0);
    let at = ftyp.len() + meta.len() + 8;
    let (meta, mdat) = build(at);
    [ftyp, meta, mdat].concat()
}

/// A zlib stream of stored (uncompressed) deflate blocks, built by hand so
/// the tests don't depend on the crate's own deflate.
pub fn zlib_stored(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = if data.is_empty() {
        vec![&[]]
    } else {
        data.chunks(0xFFFF).collect()
    };
    for (i, block) in blocks.iter().enumerate() {
        out.push(u8::from(i + 1 == blocks.len()));
        let len = block.len() as u16;
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(!len).to_le_bytes());
        out.extend_from_slice(block);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &x in data {
        a = (a + u32::from(x)) % 65521;
        b = (b + a) % 65521;
    }
    out.extend_from_slice(&((b << 16) | a).to_be_bytes());
    out
}
