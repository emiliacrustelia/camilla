//! Spike S12: detect and losslessly strip location and camera metadata
//! (01 §3.4, DEC-14 D10, 04 T6.5 and M12(b)). Throwaway code.
//!
//! Containers: JPEG ([`jpeg`]), PNG ([`png`]), WebP ([`webp`]) and HEIC
//! ([`heif`]). Payloads: EXIF ([`tiff`]), XMP ([`xmp`]) and IPTC-IIM
//! ([`iptc`]).

pub mod crates_eval;
pub mod fixture_gen;
pub mod heif;
pub mod iptc;
pub mod jpeg;
pub mod png;
pub mod report;
pub mod tiff;
pub mod verify;
pub mod webp;
pub mod xmp;

/// What a finding is about. `Gps`, `Location`, `Owner` and `Serial` are
/// the classes 01 §3.4 names. `Author` (Artist, Copyright, dc:creator,
/// IPTC By-line) and `MakerNote` are reported but kept by default: whether
/// they count as "owner names" is a decision for the user (S12 report).
/// `Unparsed` is a metadata container that could not be inspected (for
/// example a compressed PNG raw profile); the strip removes it whole.
/// `Trailer` is data after the end of the image, which is not inspected or
/// stripped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Gps,
    Location,
    Owner,
    Serial,
    Author,
    MakerNote,
    Unparsed,
    Trailer,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Gps => "gps",
            Kind::Location => "location",
            Kind::Owner => "owner",
            Kind::Serial => "serial",
            Kind::Author => "author",
            Kind::MakerNote => "makernote",
            Kind::Unparsed => "unparsed",
            Kind::Trailer => "trailer",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Finding {
    pub kind: Kind,
    pub field: String,
    pub container: String,
}

/// What the strip removes beyond the four classes of 01 §3.4.
#[derive(Debug, Clone, Copy, Default)]
pub struct Policy {
    /// Also remove Artist, Copyright, dc:creator/rights, IPTC By-line etc.
    pub author: bool,
    /// Also remove the EXIF MakerNote (vendor blob that may hold serials).
    pub makernote: bool,
}

impl Policy {
    pub fn removes(&self, kind: Kind) -> bool {
        match kind {
            Kind::Gps | Kind::Location | Kind::Owner | Kind::Serial | Kind::Unparsed => true,
            Kind::Author => self.author,
            Kind::MakerNote => self.makernote,
            Kind::Trailer => false,
        }
    }
}

/// How the strip edits the metadata.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Approach {
    /// (a) Remove only the sensitive entries and properties; keep every
    /// other tag. EXIF and XMP are edited in place at the same length.
    Scrub,
    /// (b) Drop the EXIF, XMP and IPTC containers and insert a minimal EXIF
    /// that holds only Orientation. For HEIC this is (c): the item payloads
    /// are overwritten in place with same-length minimal data, so no
    /// `iloc` offset moves.
    Replace,
}

impl Approach {
    pub fn as_str(self) -> &'static str {
        match self {
            Approach::Scrub => "a-scrub",
            Approach::Replace => "b-replace",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Jpeg,
    Png,
    WebP,
    Heif,
}

impl Format {
    pub fn sniff(b: &[u8]) -> Option<Format> {
        if b.starts_with(&[0xFF, 0xD8, 0xFF]) {
            Some(Format::Jpeg)
        } else if b.starts_with(b"\x89PNG\r\n\x1a\n") {
            Some(Format::Png)
        } else if b.len() >= 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WEBP" {
            Some(Format::WebP)
        } else if b.len() >= 12 && &b[4..8] == b"ftyp" {
            Some(Format::Heif)
        } else {
            None
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Format::Jpeg => "jpeg",
            Format::Png => "png",
            Format::WebP => "webp",
            Format::Heif => "heic",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(pub String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

impl From<tiff::TiffError> for Error {
    fn from(e: tiff::TiffError) -> Self {
        Error(format!("EXIF: {e}"))
    }
}
impl From<xmp::XmpError> for Error {
    fn from(e: xmp::XmpError) -> Self {
        Error(e.to_string())
    }
}
impl From<iptc::IptcError> for Error {
    fn from(e: iptc::IptcError) -> Self {
        Error(e.to_string())
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// Display orientation as stored in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Orientation {
    /// EXIF IFD0 Orientation (1–8).
    pub exif: Option<u16>,
    /// HEIF `irot` angle (units of 90° anticlockwise) on the primary item.
    pub irot: Option<u8>,
    /// HEIF `imir` axis on the primary item.
    pub imir: Option<u8>,
}

/// Lists the sensitive metadata in an image (01 §3.4 scan at upload and
/// pre-flight).
pub fn detect(b: &[u8]) -> Result<Vec<Finding>> {
    let mut f = match Format::sniff(b) {
        Some(Format::Jpeg) => jpeg::detect(b)?,
        Some(Format::Png) => png::detect(b)?,
        Some(Format::WebP) => webp::detect(b)?,
        Some(Format::Heif) => heif::detect(b)?,
        None => return Err(Error("unknown image format".into())),
    };
    f.sort();
    f.dedup();
    Ok(f)
}

/// "Strip location and camera data" (01 §3.4). Returns the input unchanged
/// when nothing the policy removes is present, so clean files are never
/// rewritten.
pub fn strip(b: &[u8], approach: Approach, policy: &Policy) -> Result<Vec<u8>> {
    let findings = detect(b)?;
    if !findings.iter().any(|f| policy.removes(f.kind)) {
        return Ok(b.to_vec());
    }
    match Format::sniff(b) {
        Some(Format::Jpeg) => jpeg::strip(b, approach, policy),
        Some(Format::Png) => png::strip(b, approach, policy),
        Some(Format::WebP) => webp::strip(b, approach, policy),
        Some(Format::Heif) => heif::strip(b, approach, policy),
        None => Err(Error("unknown image format".into())),
    }
}

pub fn orientation(b: &[u8]) -> Result<Orientation> {
    match Format::sniff(b) {
        Some(Format::Jpeg) => jpeg::orientation(b),
        Some(Format::Png) => png::orientation(b),
        Some(Format::WebP) => webp::orientation(b),
        Some(Format::Heif) => heif::orientation(b),
        None => Err(Error("unknown image format".into())),
    }
}

/// Splits an EXIF payload that may start with the "Exif\0\0" marker (JPEG
/// always; PNG eXIf and WebP EXIF sometimes, against their specs).
pub fn exif_tiff_start(payload: &[u8]) -> usize {
    if payload.starts_with(b"Exif\0") && payload.len() >= 6 {
        6
    } else {
        0
    }
}

/// The result of scrubbing one metadata payload.
#[derive(Debug)]
pub enum Edit {
    Keep,
    Replace(Vec<u8>),
    Remove,
}

/// Approach (a) on an EXIF payload (with or without the "Exif\0\0" marker).
/// An unparsable payload is removed: it was reported as `Unparsed`.
pub fn scrub_exif_payload(payload: &[u8], policy: &Policy) -> Edit {
    let s = exif_tiff_start(payload);
    match tiff::scrub(&payload[s..], policy) {
        Ok(None) => Edit::Keep,
        Ok(Some(t)) => {
            let mut v = payload[..s].to_vec();
            v.extend_from_slice(&t);
            Edit::Replace(v)
        }
        Err(_) => Edit::Remove,
    }
}

/// Approach (a) on an XMP packet.
pub fn scrub_xmp_payload(payload: &[u8], policy: &Policy) -> Edit {
    match xmp::scrub(payload, policy) {
        Ok(None) => Edit::Keep,
        Ok(Some(v)) => Edit::Replace(v),
        Err(_) => Edit::Remove,
    }
}

/// Scans an EXIF payload; a parse failure becomes an `Unparsed` finding.
pub fn scan_exif_payload(payload: &[u8], container: &str) -> Vec<Finding> {
    let s = exif_tiff_start(payload);
    match tiff::scan(&payload[s..], container) {
        Ok(f) => f,
        Err(e) => vec![Finding {
            kind: Kind::Unparsed,
            field: format!("EXIF ({e})"),
            container: container.to_string(),
        }],
    }
}

/// Scans an XMP packet; a parse failure becomes an `Unparsed` finding.
pub fn scan_xmp_payload(payload: &[u8], container: &str) -> Vec<Finding> {
    match xmp::scan(payload, container) {
        Ok(f) => f,
        Err(e) => vec![Finding {
            kind: Kind::Unparsed,
            field: format!("XMP ({e})"),
            container: container.to_string(),
        }],
    }
}

/// EXIF Orientation from an EXIF payload.
pub fn exif_payload_orientation(payload: &[u8]) -> Option<u16> {
    tiff::orientation(&payload[exif_tiff_start(payload)..])
}

/// Byte order of an EXIF payload, defaulting to big-endian.
pub fn exif_payload_little_endian(payload: &[u8]) -> bool {
    payload[exif_tiff_start(payload)..].starts_with(b"II")
}
