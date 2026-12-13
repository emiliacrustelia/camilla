//! Candidate crates compared on the same fixtures (S12, task 5): what each
//! can detect, and what each can write without touching pixels.
//!
//! - kamadak-exif 0.6.2: EXIF reader for JPEG, PNG, WebP, HEIF, TIFF; an
//!   experimental `Writer` that re-serializes a whole TIFF.
//! - nom-exif 3.8.0: EXIF reader (JPEG, HEIF, PNG, WebP, video); no writer.
//! - little_exif 0.6.23: EXIF reader and writer for JPEG, PNG, WebP, HEIF
//!   and more; writes the container itself.
//! - img-parts 0.4.2: container reader and writer for JPEG, PNG, WebP
//!   (segments and chunks, EXIF and ICC accessors); no HEIF, no EXIF
//!   parsing.

use std::io::{BufReader, Cursor};

use crate::{Format, Result, tiff};

/// Sensitive EXIF tags as (context, code): "gps" covers the whole GPS IFD.
const EXIF_SENSITIVE: &[(u16, &str)] = &[
    (0xA430, "CameraOwnerName"),
    (0xA431, "BodySerialNumber"),
    (0xA435, "LensSerialNumber"),
];

#[derive(Debug, Clone, Default)]
pub struct CrateRead {
    pub krate: &'static str,
    /// Sensitive fields seen (GPS tag count reported as "GPS×n").
    pub found: Vec<String>,
    pub orientation: Option<u32>,
    pub error: Option<String>,
}

fn summarize(krate: &'static str, gps: usize, tags: &[u16], orientation: Option<u32>) -> CrateRead {
    let mut found = Vec::new();
    if gps > 0 {
        found.push(format!("GPS×{gps}"));
    }
    for (code, name) in EXIF_SENSITIVE {
        if tags.contains(code) {
            found.push((*name).to_string());
        }
    }
    CrateRead {
        krate,
        found,
        orientation,
        error: None,
    }
}

fn failed(krate: &'static str, e: impl std::fmt::Display) -> CrateRead {
    CrateRead {
        krate,
        error: Some(e.to_string()),
        ..CrateRead::default()
    }
}

pub fn read_kamadak(b: &[u8]) -> CrateRead {
    let r = exif::Reader::new();
    match r.read_from_container(&mut BufReader::new(Cursor::new(b))) {
        Ok(ex) => {
            let gps = ex
                .fields()
                .filter(|f| f.tag.context() == exif::Context::Gps)
                .count();
            let tags: Vec<u16> = ex
                .fields()
                .filter(|f| f.tag.context() == exif::Context::Exif)
                .map(|f| f.tag.number())
                .collect();
            let o = ex
                .get_field(exif::Tag::Orientation, exif::In::PRIMARY)
                .and_then(|f| f.value.get_uint(0));
            summarize("kamadak-exif", gps, &tags, o)
        }
        Err(e) => failed("kamadak-exif", e),
    }
}

pub fn read_nom(b: &[u8]) -> CrateRead {
    let ms = match nom_exif::MediaSource::from_memory(b.to_vec()) {
        Ok(ms) => ms,
        Err(e) => return failed("nom-exif", e),
    };
    let mut parser = nom_exif::MediaParser::new();
    match parser.parse_exif(ms) {
        Ok(iter) => {
            let ex: nom_exif::Exif = iter.into();
            let gps = ex
                .entries()
                .filter(|e| e.ifd_kind() == nom_exif::IfdKind::Gps)
                .count();
            let tags: Vec<u16> = ex
                .entries()
                .filter(|e| e.ifd_kind() == nom_exif::IfdKind::Exif)
                .map(|e| e.tag().code())
                .collect();
            let o = ex
                .get(nom_exif::ExifTag::Orientation)
                .and_then(|v| v.as_u16())
                .map(u32::from);
            summarize("nom-exif", gps, &tags, o)
        }
        Err(e) => failed("nom-exif", e),
    }
}

fn little_ext(fmt: Format) -> little_exif::filetype::FileExtension {
    use little_exif::filetype::FileExtension;
    match fmt {
        Format::Jpeg => FileExtension::JPEG,
        Format::Png => FileExtension::PNG {
            as_zTXt_chunk: false,
        },
        Format::WebP => FileExtension::WEBP,
        Format::Heif => FileExtension::HEIF,
    }
}

pub fn read_little(b: &[u8], fmt: Format) -> CrateRead {
    use little_exif::ifd::ExifTagGroup;
    match little_exif::metadata::Metadata::new_from_vec(&b.to_vec(), little_ext(fmt)) {
        Ok(md) => {
            let gps = md
                .get_ifd(ExifTagGroup::GPS, 0)
                .map_or(0, |i| i.get_tags().len());
            let tags: Vec<u16> = md
                .get_ifd(ExifTagGroup::EXIF, 0)
                .map(|i| i.get_tags().iter().map(|t| t.as_u16()).collect())
                .unwrap_or_default();
            let o = md
                .get_ifd(ExifTagGroup::GENERIC, 0)
                .and_then(|i| {
                    i.get_tags()
                        .iter()
                        .find(|t| t.as_u16() == tiff::TAG_ORIENTATION)
                        .cloned()
                })
                .and_then(|t| match t {
                    little_exif::exif_tag::ExifTag::Orientation(v) => v.first().map(|x| *x as u32),
                    _ => None,
                });
            summarize("little_exif", gps, &tags, o)
        }
        Err(e) => failed("little_exif", e),
    }
}

/// img-parts reads containers only: report whether it exposes the EXIF
/// payload and which metadata segments/chunks it can see.
pub fn read_img_parts(b: &[u8], fmt: Format) -> CrateRead {
    use img_parts::{Bytes, ImageEXIF};
    let bytes = Bytes::copy_from_slice(b);
    let exif = match fmt {
        Format::Jpeg => img_parts::jpeg::Jpeg::from_bytes(bytes).map(|j| j.exif()),
        Format::Png => img_parts::png::Png::from_bytes(bytes).map(|p| p.exif()),
        Format::WebP => img_parts::webp::WebP::from_bytes(bytes).map(|w| w.exif()),
        Format::Heif => return failed("img-parts", "HEIF not supported"),
    };
    match exif {
        // img-parts hands back the raw TIFF; parsed here with this spike's
        // TIFF walker.
        Ok(Some(e)) => match tiff::parse(&e) {
            Ok(t) => {
                let gps = t
                    .ifds
                    .iter()
                    .filter(|i| i.kind == tiff::IfdKind::Gps)
                    .map(|i| i.entries.len())
                    .sum();
                let tags: Vec<u16> = t
                    .ifds
                    .iter()
                    .filter(|i| i.kind == tiff::IfdKind::Exif)
                    .flat_map(|i| i.entries.iter().map(|x| x.tag))
                    .collect();
                summarize(
                    "img-parts",
                    gps,
                    &tags,
                    tiff::orientation(&e).map(u32::from),
                )
            }
            Err(err) => failed("img-parts", err),
        },
        Ok(None) => CrateRead {
            krate: "img-parts",
            ..CrateRead::default()
        },
        Err(e) => failed("img-parts", e),
    }
}

pub fn read_all(b: &[u8], fmt: Format) -> Vec<CrateRead> {
    vec![
        read_kamadak(b),
        read_nom(b),
        read_little(b, fmt),
        read_img_parts(b, fmt),
    ]
}

/// Crate-based strips, each verified like the custom approaches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrateStrip {
    /// little_exif: remove the GPS IFD tags and the owner and serial tags,
    /// then let little_exif write the file. EXIF only.
    LittleExif,
    /// kamadak-exif: read the TIFF, push every field except GPS, owner and
    /// serial into the experimental `Writer`, put the new TIFF back with
    /// this spike's container code. EXIF only.
    KamadakRebuild,
    /// img-parts: approach (b) through img-parts (drop XMP and IPTC
    /// segments/chunks, set a minimal EXIF). JPEG, PNG, WebP.
    ImgPartsReplace,
}

impl CrateStrip {
    pub const ALL: [CrateStrip; 3] = [
        CrateStrip::LittleExif,
        CrateStrip::KamadakRebuild,
        CrateStrip::ImgPartsReplace,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            CrateStrip::LittleExif => "l-little_exif",
            CrateStrip::KamadakRebuild => "k-kamadak-rebuild",
            CrateStrip::ImgPartsReplace => "i-img-parts-replace",
        }
    }

    pub fn run(self, b: &[u8], fmt: Format) -> Result<Vec<u8>> {
        match self {
            CrateStrip::LittleExif => strip_little(b, fmt),
            CrateStrip::KamadakRebuild => strip_kamadak(b, fmt),
            CrateStrip::ImgPartsReplace => strip_img_parts(b, fmt),
        }
    }
}

fn err(e: impl std::fmt::Display) -> crate::Error {
    crate::Error(e.to_string())
}

fn strip_little(b: &[u8], fmt: Format) -> Result<Vec<u8>> {
    use little_exif::ifd::ExifTagGroup;
    let ext = little_ext(fmt);
    let mut md = little_exif::metadata::Metadata::new_from_vec(&b.to_vec(), ext).map_err(err)?;
    let gps: Vec<u16> = md
        .get_ifd(ExifTagGroup::GPS, 0)
        .map(|i| i.get_tags().iter().map(|t| t.as_u16()).collect())
        .unwrap_or_default();
    for t in gps {
        md.remove_tag_by_hex_group(t, ExifTagGroup::GPS);
    }
    for (code, _) in EXIF_SENSITIVE {
        md.remove_tag_by_hex_group(*code, ExifTagGroup::EXIF);
    }
    let mut out = b.to_vec();
    md.write_to_vec(&mut out, ext).map_err(err)?;
    Ok(out)
}

fn kamadak_rebuild(t: &[u8]) -> Option<Vec<u8>> {
    let ex = exif::Reader::new().read_raw(t.to_vec()).ok()?;
    let keep: Vec<&exif::Field> = ex
        .fields()
        .filter(|f| f.tag.context() != exif::Context::Gps)
        .filter(|f| {
            !(f.tag.context() == exif::Context::Exif
                && EXIF_SENSITIVE.iter().any(|(c, _)| *c == f.tag.number()))
        })
        .collect();
    let mut w = exif::experimental::Writer::new();
    for f in &keep {
        w.push_field(f);
    }
    let thumb = ex
        .get_field(exif::Tag::JPEGInterchangeFormat, exif::In::THUMBNAIL)
        .and_then(|f| f.value.get_uint(0))
        .zip(
            ex.get_field(exif::Tag::JPEGInterchangeFormatLength, exif::In::THUMBNAIL)
                .and_then(|f| f.value.get_uint(0)),
        )
        .and_then(|(o, l)| ex.buf().get(o as usize..(o + l) as usize));
    if let Some(j) = thumb {
        w.set_jpeg(j, exif::In::THUMBNAIL);
    }
    let mut buf = Cursor::new(Vec::new());
    w.write(&mut buf, ex.little_endian()).ok()?;
    Some(buf.into_inner())
}

fn strip_kamadak(b: &[u8], fmt: Format) -> Result<Vec<u8>> {
    let f: &dyn Fn(&[u8]) -> Option<Vec<u8>> = &kamadak_rebuild;
    match fmt {
        Format::Jpeg => crate::jpeg::map_exif(b, f),
        Format::Png => crate::png::map_exif(b, f),
        Format::WebP => crate::webp::map_exif(b, f),
        Format::Heif => crate::heif::map_exif(b, f),
    }
}

fn strip_img_parts(b: &[u8], fmt: Format) -> Result<Vec<u8>> {
    use img_parts::{Bytes, ImageEXIF};
    let bytes = Bytes::copy_from_slice(b);
    let orient = |e: &Option<Bytes>| -> Option<(u16, bool)> {
        let e = e.as_ref()?;
        Some((tiff::orientation(e)?, e.starts_with(b"II")))
    };
    let minimal = |o: Option<(u16, bool)>| o.map(|(o, le)| Bytes::from(tiff::minimal_exif(o, le)));
    let out = match fmt {
        Format::Jpeg => {
            let mut j = img_parts::jpeg::Jpeg::from_bytes(bytes).map_err(err)?;
            let o = orient(&j.exif());
            j.segments_mut().retain(|s| {
                let c = s.contents();
                !((s.marker() == 0xE1
                    && (c.starts_with(crate::jpeg::XMP_SIG)
                        || c.starts_with(crate::jpeg::XMP_EXT_SIG)))
                    || (s.marker() == 0xED && c.starts_with(crate::iptc::PHOTOSHOP_SIG)))
            });
            j.set_exif(minimal(o));
            j.encoder().bytes()
        }
        Format::Png => {
            let mut p = img_parts::png::Png::from_bytes(bytes).map_err(err)?;
            let o = orient(&p.exif());
            p.chunks_mut().retain(|c| {
                let kind = c.kind();
                let d = c.contents();
                !(matches!(&kind, b"tEXt" | b"zTXt" | b"iTXt")
                    && (d.starts_with(b"XML:com.adobe.xmp\0")
                        || d.starts_with(b"Raw profile type ")))
            });
            p.set_exif(minimal(o));
            p.encoder().bytes()
        }
        Format::WebP => {
            let mut w = img_parts::webp::WebP::from_bytes(bytes).map_err(err)?;
            let o = orient(&w.exif());
            w.remove_chunks_by_id(img_parts::webp::CHUNK_XMP);
            w.set_exif(minimal(o));
            w.encoder().bytes()
        }
        Format::Heif => return Err(crate::Error("img-parts has no HEIF support".into())),
    };
    Ok(out.to_vec())
}
