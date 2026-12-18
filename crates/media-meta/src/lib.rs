//! Finds location and camera metadata in JPEG, PNG, WebP and HEIC images and
//! strips it losslessly (DEC-14 D10, DEC-19, spike S12, 04 M12(b), T6.5).
//!
//! The service scans each image at upload and again at pre-flight, warns
//! about what [`scan`] finds, and offers "Strip location and camera data",
//! which is [`strip`] (01 §3.4). Nothing is stripped without the author's
//! choice. This crate does no I/O: bytes in, findings or bytes out.
//!
//! # What is found
//!
//! | [`FindingKind`] | EXIF | XMP | IPTC |
//! |---|---|---|---|
//! | `Location` | the GPS IFD | `exif:GPS*`, `photoshop:City`/`State`/`Country`, `Iptc4xmpCore:Location`/`CountryCode`, `Iptc4xmpExt:LocationCreated`/`LocationShown` and their fields, any property whose name holds "latitude" or "longitude" | 2:26, 2:27, 2:90, 2:92, 2:95, 2:100, 2:101 |
//! | `Owner` | `CameraOwnerName`, `OwnerName` (0xFDE8) | `aux:OwnerName`, `exifEX:CameraOwnerName` | |
//! | `Serial` | `BodySerialNumber`, `LensSerialNumber`, `CameraSerialNumber`, `SerialNumber` (0xFDE9) | `aux:SerialNumber`/`LensSerialNumber`, `exifEX:BodySerialNumber`/`LensSerialNumber` | |
//! | `AuthorCredit` | `Artist`, `Copyright`, `XPAuthor` | `dc:creator`, `dc:rights`, `tiff:Artist`/`Copyright`, `Iptc4xmpCore:CreatorContactInfo` | 2:80 By-line, 2:85, 2:116, 2:118 |
//! | `MakerNote` | `MakerNote` | | |
//! | `Trailer` | data after a JPEG's end marker (MPF images, motion-photo video) that isn't all zero bytes | | |
//!
//! Where each payload is read:
//!
//! - **JPEG:** APP1 Exif, APP1 XMP and Extended XMP, APP13 Photoshop IPTC,
//!   wherever they sit before the end marker (between scans too).
//! - **PNG:** `eXIf`; the `XML:com.adobe.xmp` text chunk; ImageMagick "Raw
//!   profile type" text chunks holding EXIF, XMP or IPTC (`exif`, `app1`,
//!   `xmp`, `iptc`, `8bim`), compressed or not, before or after `IDAT`; and
//!   the `Author` and `Copyright` text keywords (author credit).
//! - **WebP:** the `EXIF` and `XMP ` chunks.
//! - **HEIC:** the `Exif` item and the XMP `mime` item, located through
//!   `meta`, `iinf` and `iloc`.
//!
//! # What the strip does
//!
//! [`strip`] is S12's approach (a), field-level (DEC-19). Location, owner,
//! serial, MakerNote and trailer findings always go; author credit goes only
//! with [`StripOptions::author_credit`].
//!
//! - **EXIF:** the entries are dropped from their IFD, which is compacted in
//!   place; the bytes only they used are zeroed. The payload keeps its
//!   length and every other offset.
//! - **XMP:** the property (element or attribute) is overwritten with
//!   spaces, so the packet keeps its length and stays well-formed.
//! - **IPTC:** the datasets are removed and the IIM block is rebuilt, so it
//!   gets shorter; the Photoshop IPTC digest (resource 0x0425) is dropped,
//!   since it would no longer match. IPTC only occurs in JPEG APP13 and PNG
//!   text chunks, whose lengths are self-describing, so nothing else moves.
//! - **JPEG:** segments keep their place; everything from the first SOS to
//!   EOI except metadata segments is copied byte for byte. Data after EOI is
//!   dropped, and with it the APP2 MPF index, which only describes the
//!   images that were there. A JPEG whose scan data ends without EOI (a
//!   cut-off download) is read and copied as it is; a JPEG cut before its
//!   first scan is an error.
//! - **PNG:** an edited chunk keeps its place and type and gets a fresh CRC.
//!   A compressed text chunk is inflated, edited and compressed again, so
//!   its size changes. A raw profile whose payload keeps its length is
//!   rewritten digit by digit; one that shrinks (IPTC) is written out again
//!   in ImageMagick's layout. With author credit ticked, `Author` and
//!   `Copyright` text chunks are dropped. `IDAT` and every other chunk are
//!   copied byte for byte.
//! - **WebP:** the `EXIF` and `XMP ` chunks are edited in place at the same
//!   length; no chunk header or `VP8X` flag changes.
//! - **HEIC:** the Exif and XMP item payloads are overwritten in place at the
//!   same length, so no `iloc` offset moves and the file length is the same.
//!   The `irot` and `imir` properties are never touched.
//!
//! Pixels and coded image data stay byte-identical, and so does the
//! orientation (EXIF, and HEIF `irot`/`imir`). A file with nothing to strip
//! comes back byte-identical. Before returning, [`strip`] scans its own
//! output and compares the orientation; if anything it should have removed
//! is left, or the orientation changed, it returns
//! [`MetaError::StripCheck`] instead of the bytes (fail closed).
//!
//! # Caps
//!
//! Malformed input is a [`MetaError`], never a panic, and no allocation is
//! sized from an unchecked length in the file (04 M9 spirit):
//!
//! - an XMP packet, IPTC block, reassembled Extended XMP packet, inflated
//!   text chunk, decoded raw profile or HEIC metadata item over 16 MiB is
//!   [`MetaError::Limit`]; so is more than 64 MiB inflated in one call;
//! - an XMP packet over 500,000 XML nodes is refused, and a DTD is refused;
//! - EXIF: at most 16 IFDs and 4,096 entries per IFD; an IFD reached twice
//!   (a loop) or two overlapping IFDs are [`MetaError::Malformed`];
//! - HEIC: at most 65,536 boxes in one box, 65,536 items, 65,536 extents in
//!   all and 64 metadata items.
//!
//! # Known limits
//!
//! - **Extended XMP (JPEG):** its sensitive properties are blanked like the
//!   main packet's, at the same length, but the main packet's
//!   `xmpNote:HasExtendedXMP` value, the MD5 of the extended packet, is then
//!   stale. Readers that check it may ignore the extended packet.
//! - **XMP in UTF-16 or UTF-32** is [`MetaError::Unsupported`]. Every
//!   writer the spike met uses UTF-8.
//! - **A compressed XMP item in HEIC** (`content_encoding` `deflate`) is
//!   scanned, but stripping anything from it is [`MetaError::Unsupported`]:
//!   it can't be rewritten at the same length. Other content encodings are
//!   unsupported.
//! - **HEIC layout:** metadata is read from the top-level `meta` box only; a
//!   file without one (an image sequence) is [`MetaError::Unsupported`]. A
//!   metadata item must lie inside `mdat` (or `idat`) and overlap no other
//!   item, or the file is refused, so the strip can't touch boxes or coded
//!   data. Items stored as references to other items or files are
//!   unsupported for Exif and XMP.
//! - **Unreadable metadata is an error**, not a finding: a malformed EXIF,
//!   XMP or IPTC payload makes [`scan`] and [`strip`] fail, since the crate
//!   can't tell what it holds.
//! - **Photoshop resources split over several APP13 segments** are an
//!   error: each segment's resource block must be whole.
//! - **Motion photos:** after the trailer goes, XMP properties that describe
//!   it (such as `GCamera:MicroVideoOffset`) are left and point past the end.
//! - **Not scanned:** data after a PNG's `IEND` or a WebP's RIFF end (kept
//!   as is), face-region names, and AVIF and other HEIF brands (they sniff as
//!   unknown).
//!
//! Test names starting `d10_` refer to DEC-14 D10, not DEC-20 D10.

mod bytes;
mod error;
mod heif;
mod iptc;
mod jpeg;
mod png;
mod tiff;
mod webp;
mod xmp;
mod zlib;

pub use error::MetaError;

/// An image format this crate reads (DEC-19: JPEG, PNG, WebP and HEIC).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Format {
    /// JPEG (JFIF or Exif).
    Jpeg,
    /// PNG.
    Png,
    /// WebP (RIFF).
    Webp,
    /// HEIC: an ISOBMFF file with an HEVC image brand.
    Heic,
}

/// The PNG file signature.
const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

/// HEIF brands for HEVC-coded images and sequences (ISO/IEC 23008-12).
const HEIC_BRANDS: [&[u8; 4]; 8] = [
    b"heic", b"heix", b"heim", b"heis", b"hevc", b"hevx", b"hevm", b"hevs",
];

impl Format {
    /// The format, from the first bytes of the file, or `None` for anything
    /// else (GIF, SVG, AVIF and others are not scanned). Callers sniff first
    /// and skip unknown formats; [`scan`] and [`strip`] refuse them with
    /// [`MetaError::UnknownFormat`] (D10).
    pub fn sniff(bytes: &[u8]) -> Option<Format> {
        if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
            Some(Format::Jpeg)
        } else if bytes.starts_with(PNG_SIGNATURE) {
            Some(Format::Png)
        } else if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
            Some(Format::Webp)
        } else if is_heic(bytes) {
            Some(Format::Heic)
        } else {
            None
        }
    }
}

/// An `ftyp` box first, with a HEVC image brand as its major brand or among
/// its compatible brands.
fn is_heic(b: &[u8]) -> bool {
    if b.get(4..8) != Some(b"ftyp") {
        return false;
    }
    let Some(size) = bytes::be_u32_at(b, 0).and_then(|s| usize::try_from(s).ok()) else {
        return false;
    };
    let Some(ftyp) = b.get(8..size.min(b.len())) else {
        return false;
    };
    // Major brand, minor version, then compatible brands.
    let major = ftyp.first_chunk::<4>();
    let (compatible, _) = ftyp.get(8..).unwrap_or_default().as_chunks::<4>();
    major
        .into_iter()
        .chain(compatible)
        .any(|brand| HEIC_BRANDS.contains(&brand))
}

/// What a finding is about (01 §3.4, DEC-19). The order is the order of
/// [`scan`]'s output.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FindingKind {
    /// EXIF GPS, or XMP or IPTC location. Always stripped.
    Location,
    /// The camera owner's name: EXIF `CameraOwnerName` and the XMP owner
    /// properties. Always stripped.
    Owner,
    /// A camera body or lens serial number. Always stripped.
    Serial,
    /// Author credit: EXIF `Artist` and `Copyright`, XMP `dc:creator` and
    /// `dc:rights`, IPTC By-line and copyright notice. Listed in the warning,
    /// kept unless the author ticks it ([`StripOptions::author_credit`]).
    AuthorCredit,
    /// The EXIF MakerNote: a vendor blob that can hold serials no generic
    /// parser can find. Always stripped.
    MakerNote,
    /// Data after a JPEG's end marker (MPF secondary images, motion-photo
    /// video), which can carry its own EXIF and GPS. Always stripped.
    Trailer,
}

impl FindingKind {
    /// A stable lowercase name, for APIs and logs: `location`, `owner`,
    /// `serial`, `author-credit`, `maker-note` or `trailer`.
    pub fn as_str(self) -> &'static str {
        match self {
            FindingKind::Location => "location",
            FindingKind::Owner => "owner",
            FindingKind::Serial => "serial",
            FindingKind::AuthorCredit => "author-credit",
            FindingKind::MakerNote => "maker-note",
            FindingKind::Trailer => "trailer",
        }
    }
}

/// One piece of sensitive metadata (D10). Findings name fields, never their
/// values.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Finding {
    /// What it is about.
    pub kind: FindingKind,
    /// The field, e.g. `EXIF GPSLatitude`, `XMP photoshop:City` or
    /// `IPTC 2:90 City`.
    pub field: String,
    /// Where it sits in the file, e.g. `APP1 Exif`, `eXIf` or `XMP item`.
    pub container: String,
}

/// What [`strip`] removes beyond the kinds it always removes (DEC-19).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct StripOptions {
    /// Also remove author credit. Off by default: the author ticks it.
    pub author_credit: bool,
}

impl StripOptions {
    /// Whether [`strip`] removes findings of this kind with these options.
    pub fn removes(self, kind: FindingKind) -> bool {
        match kind {
            FindingKind::AuthorCredit => self.author_credit,
            FindingKind::Location
            | FindingKind::Owner
            | FindingKind::Serial
            | FindingKind::MakerNote
            | FindingKind::Trailer => true,
        }
    }
}

/// The display orientation stored in a file, which [`strip`] keeps
/// (DEC-19).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Orientation {
    /// EXIF IFD0 `Orientation` (1 to 8), from the first EXIF payload the
    /// format defines (JPEG APP1, PNG `eXIf`, WebP `EXIF`, the HEIC Exif
    /// item).
    pub exif: Option<u16>,
    /// HEIF `irot` on the primary item: anticlockwise turns of 90°.
    pub heif_rotation: Option<u8>,
    /// HEIF `imir` on the primary item: the mirror axis.
    pub heif_mirror: Option<u8>,
}

/// Lists the location and camera metadata in an image (D10, 04 M12(b)):
/// sorted, without duplicates.
pub fn scan(bytes: &[u8]) -> Result<Vec<Finding>, MetaError> {
    let format = Format::sniff(bytes).ok_or(MetaError::UnknownFormat)?;
    scan_format(format, bytes)
}

fn scan_format(format: Format, bytes: &[u8]) -> Result<Vec<Finding>, MetaError> {
    let mut out = Vec::new();
    match format {
        Format::Jpeg => jpeg::scan(bytes, &mut out)?,
        Format::Png => png::scan(bytes, &mut out)?,
        Format::Webp => webp::scan(bytes, &mut out)?,
        Format::Heic => heif::scan(bytes, &mut out)?,
    }
    out.sort();
    out.dedup();
    Ok(out)
}

/// "Strip location and camera data" (D10, DEC-19, 04 M12(b)): the image
/// without the findings `opts` removes, losslessly. See the crate
/// documentation for what each format keeps.
pub fn strip(bytes: &[u8], opts: StripOptions) -> Result<Vec<u8>, MetaError> {
    let format = Format::sniff(bytes).ok_or(MetaError::UnknownFormat)?;
    let findings = scan_format(format, bytes)?;
    if !findings.iter().any(|f| opts.removes(f.kind)) {
        return Ok(bytes.to_vec());
    }
    // Read first, so an input whose orientation can't be read fails with
    // its own error rather than as a failed check.
    let o_before = orientation_format(format, bytes)?;
    let out = match format {
        Format::Jpeg => jpeg::strip(bytes, opts)?,
        Format::Png => png::strip(bytes, opts)?,
        Format::Webp => webp::strip(bytes, opts)?,
        Format::Heic => heif::strip(bytes, opts)?,
    };
    check(format, bytes, o_before, &out, opts)?;
    Ok(out)
}

/// The strip's check of its own output (fail closed): same format, nothing
/// left that `opts` removes, the same orientation, and for HEIC the same
/// length.
fn check(
    format: Format,
    before: &[u8],
    o_before: Orientation,
    after: &[u8],
    opts: StripOptions,
) -> Result<(), MetaError> {
    if Format::sniff(after) != Some(format) {
        return Err(MetaError::StripCheck("output format"));
    }
    if format == Format::Heic && after.len() != before.len() {
        return Err(MetaError::StripCheck("HEIC length changed"));
    }
    let left =
        scan_format(format, after).map_err(|_| MetaError::StripCheck("output does not parse"))?;
    if left.iter().any(|f| opts.removes(f.kind)) {
        return Err(MetaError::StripCheck("metadata left after the strip"));
    }
    let o_after = orientation_format(format, after)
        .map_err(|_| MetaError::StripCheck("output orientation"))?;
    if o_before != o_after {
        return Err(MetaError::StripCheck("orientation changed"));
    }
    Ok(())
}

/// The display orientation stored in an image (DEC-19), which [`strip`]
/// keeps.
pub fn orientation(bytes: &[u8]) -> Result<Orientation, MetaError> {
    let format = Format::sniff(bytes).ok_or(MetaError::UnknownFormat)?;
    orientation_format(format, bytes)
}

fn orientation_format(format: Format, bytes: &[u8]) -> Result<Orientation, MetaError> {
    match format {
        Format::Jpeg => jpeg::orientation(bytes),
        Format::Png => png::orientation(bytes),
        Format::Webp => webp::orientation(bytes),
        Format::Heic => heif::orientation(bytes),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn d10_sniff_knows_the_four_formats_and_nothing_else() {
        assert_eq!(Format::sniff(b"\xFF\xD8\xFF\xE0"), Some(Format::Jpeg));
        assert_eq!(Format::sniff(b"\x89PNG\r\n\x1a\n"), Some(Format::Png));
        assert_eq!(Format::sniff(b"RIFF\0\0\0\0WEBPVP8 "), Some(Format::Webp));
        let heic = b"\0\0\0\x18ftypmif1\0\0\0\0mif1heic";
        assert_eq!(Format::sniff(heic), Some(Format::Heic));
        let avif = b"\0\0\0\x18ftypavif\0\0\0\0mif1miaf";
        assert_eq!(Format::sniff(avif), None);
        assert_eq!(Format::sniff(b"GIF89a"), None);
        assert_eq!(Format::sniff(b""), None);
        assert_eq!(scan(b"GIF89a"), Err(MetaError::UnknownFormat));
        assert_eq!(
            strip(b"GIF89a", StripOptions::default()),
            Err(MetaError::UnknownFormat)
        );
    }

    #[test]
    fn dec19_strip_options_always_remove_all_but_author_credit() {
        let d = StripOptions::default();
        assert!(!d.removes(FindingKind::AuthorCredit));
        for k in [
            FindingKind::Location,
            FindingKind::Owner,
            FindingKind::Serial,
            FindingKind::MakerNote,
            FindingKind::Trailer,
        ] {
            assert!(d.removes(k));
        }
        assert!(
            StripOptions {
                author_credit: true
            }
            .removes(FindingKind::AuthorCredit)
        );
    }
}
