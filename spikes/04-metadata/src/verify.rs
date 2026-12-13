//! Verification of a strip (S12): pixel identity, orientation, residual
//! fields, and the no-op on clean files. The in-process checks need no
//! external tool; [`exiftool`] and [`sips_rgba_sha256`] shell out and
//! return `None` when the tool is missing.

use std::path::{Path, PathBuf};
use std::process::Command;

use sha2::{Digest, Sha256};

use crate::{Format, Orientation, Result, heif, jpeg, png, webp};

pub fn sha256_hex(b: &[u8]) -> String {
    heif::hex(&Sha256::digest(b))
}

/// SHA-256 of the decoded RGBA8 pixels, through the `image` crate (JPEG,
/// PNG, WebP). Orientation is not applied, so this compares stored pixels.
pub fn rgba_sha256(b: &[u8], fmt: Format) -> Result<String> {
    let f = match fmt {
        Format::Jpeg => image::ImageFormat::Jpeg,
        Format::Png => image::ImageFormat::Png,
        Format::WebP => image::ImageFormat::WebP,
        Format::Heif => return Err(crate::Error("no pure-Rust HEIC decoder".into())),
    };
    let img = image::load_from_memory_with_format(b, f)
        .map_err(|e| crate::Error(format!("decode: {e}")))?;
    let rgba = img.to_rgba8();
    let mut h = Sha256::new();
    h.update(rgba.width().to_be_bytes());
    h.update(rgba.height().to_be_bytes());
    h.update(rgba.as_raw());
    Ok(heif::hex(&h.finalize()))
}

/// The coded image data, per format: JPEG entropy-coded scans (first SOS to
/// EOI), PNG IDAT payloads, WebP bitstream chunks, HEIC coded items with
/// their properties. Returns (what, sha256).
pub fn coded_sha256(b: &[u8], fmt: Format) -> Result<(&'static str, String)> {
    Ok(match fmt {
        Format::Jpeg => {
            let l = jpeg::parse(b)?;
            ("JPEG scans (SOS..EOI)", sha256_hex(l.scan_bytes(b)))
        }
        Format::Png => ("PNG IDAT", sha256_hex(&png::idat(b)?)),
        Format::WebP => ("WebP VP8/VP8L/ALPH", sha256_hex(&webp::bitstream(b)?)),
        Format::Heif => ("HEIC coded items + properties", heif::coded_digest(b)?),
    })
}

/// For in-place HEIC edits: same length, and every byte outside the
/// metadata item extents identical.
pub fn heif_outside_metadata_identical(orig: &[u8], out: &[u8]) -> Result<bool> {
    if orig.len() != out.len() {
        return Ok(false);
    }
    let mut mask = vec![false; orig.len()];
    for r in heif::metadata_ranges(orig)? {
        for m in &mut mask[r] {
            *m = true;
        }
    }
    Ok(orig
        .iter()
        .zip(out)
        .zip(&mask)
        .all(|((a, b), &m)| m || a == b))
}

/// The fake values written into the fixtures. None may survive a strip in
/// the raw bytes (compressed chunks excepted, which exiftool covers).
pub const CANARIES: &[&str] = &[
    "SN-TEST-0001",
    "LENS-TEST-0002",
    "Test Owner",
    "Testville",
    "Testland",
    "Test State",
    "Test Sublocation",
];

pub fn canaries_present(b: &[u8]) -> Vec<&'static str> {
    CANARIES
        .iter()
        .copied()
        .filter(|c| b.windows(c.len()).any(|w| w == c.as_bytes()))
        .collect()
}

/// One exiftool line: (group, tag, value).
pub type Line = (String, String, String);

/// `exiftool -a -G1 -s -n`, without the System and ExifTool groups.
pub fn exiftool(path: &Path) -> Option<Vec<Line>> {
    let out = Command::new("exiftool")
        .args(["-a", "-G1", "-s", "-n", "--System:all", "--ExifTool:all"])
        .arg(path)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(parse_exiftool(&String::from_utf8_lossy(&out.stdout)))
}

pub fn parse_exiftool(s: &str) -> Vec<Line> {
    s.lines()
        .filter_map(|l| {
            let l = l.strip_prefix('[')?;
            let (group, rest) = l.split_once(']')?;
            let (tag, value) = rest.split_once(':')?;
            Some((
                group.trim().to_string(),
                tag.trim().to_string(),
                value.trim().to_string(),
            ))
        })
        .collect()
}

/// exiftool's warnings (`-validate -warning`), minus the summary line.
pub fn exiftool_warnings(path: &Path) -> Option<Vec<String>> {
    let out = Command::new("exiftool")
        .args(["-validate", "-warning", "-error", "-a", "-G1", "-s"])
        .arg(path)
        .output()
        .ok()?;
    Some(
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter(|l| !l.contains("Validate"))
            // "[ExifTool]   Warning   : text" -> "Warning: text"
            .map(
                |l| match l.split_once(']').and_then(|(_, r)| r.split_once(':')) {
                    Some((kind, text)) => format!("{}: {}", kind.trim(), text.trim()),
                    None => l.trim().to_string(),
                },
            )
            .filter(|l| !l.is_empty())
            .collect(),
    )
}

/// Classifies an exiftool tag the way 01 §3.4 does: Some("gps" |
/// "location" | "owner" | "serial" | "author").
pub fn exiftool_class(group: &str, tag: &str) -> Option<&'static str> {
    if group == "GPS" || tag.starts_with("GPS") {
        return Some("gps");
    }
    match tag {
        "SerialNumber"
        | "LensSerialNumber"
        | "BodySerialNumber"
        | "CameraSerialNumber"
        | "InternalSerialNumber" => Some("serial"),
        "OwnerName" | "CameraOwnerName" => Some("owner"),
        "City"
        | "State"
        | "Country"
        | "Sub-location"
        | "Province-State"
        | "Country-PrimaryLocationName"
        | "Country-PrimaryLocationCode"
        | "Location"
        | "CountryCode"
        | "ContentLocationName"
        | "ContentLocationCode" => Some("location"),
        t if t.starts_with("LocationCreated") || t.starts_with("LocationShown") => Some("location"),
        "Artist" | "Copyright" | "Creator" | "Rights" | "By-line" | "CopyrightNotice"
        | "XPAuthor" => Some("author"),
        _ => None,
    }
}

/// Groups that describe the file rather than metadata it carries.
fn is_structural(group: &str) -> bool {
    matches!(
        group,
        "File" | "Composite" | "PNG" | "RIFF" | "QuickTime" | "Meta"
    ) || group.starts_with("ICC")
}

#[derive(Debug, Clone, Default)]
pub struct Exiftool {
    pub sensitive: Vec<String>,
    pub author: Vec<String>,
    /// Metadata fields that remain (not structural, not sensitive).
    pub kept: Vec<String>,
    pub orientation: Option<String>,
    pub heif_rotation: Option<String>,
    pub icc_description: Option<String>,
}

pub fn summarize(lines: &[Line]) -> Exiftool {
    let mut e = Exiftool::default();
    for (g, t, v) in lines {
        let name = format!("{g}:{t}");
        match exiftool_class(g, t) {
            Some("author") => e.author.push(name),
            Some(_) => e.sensitive.push(name),
            None if !is_structural(g) => e.kept.push(name),
            None => {}
        }
        if t == "Orientation" && g == "IFD0" {
            e.orientation = Some(v.clone());
        }
        if t == "Rotation" && g == "QuickTime" {
            e.heif_rotation = Some(v.clone());
        }
        if t == "ProfileDescription" {
            e.icc_description = Some(v.clone());
        }
    }
    e
}

/// Decodes a HEIC with macOS `sips` to PNG, then hashes the RGBA8 pixels.
pub fn sips_rgba_sha256(path: &Path, scratch: &Path) -> Option<String> {
    let name = path.file_name()?.to_string_lossy().to_string();
    let parent = path
        .parent()
        .and_then(|p| p.file_name())
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    let png: PathBuf = scratch.join(format!("{parent}-{name}.sips.png"));
    std::fs::create_dir_all(scratch).ok()?;
    let st = Command::new("sips")
        .args(["-s", "format", "png"])
        .arg(path)
        .arg("--out")
        .arg(&png)
        .output()
        .ok()?;
    if !st.status.success() {
        return None;
    }
    let b = std::fs::read(&png).ok()?;
    rgba_sha256(&b, Format::Png).ok()
}

pub fn orientation_str(o: &Orientation) -> String {
    let f = |x: Option<u16>| x.map_or("-".to_string(), |v| v.to_string());
    let g = |x: Option<u8>| x.map_or("-".to_string(), |v| v.to_string());
    format!("exif={} irot={} imir={}", f(o.exif), g(o.irot), g(o.imir))
}
