//! Files published next to a page: the media allowlist, MIME types,
//! dimensions and size limits (R6, R7, DEC-15; 02 §2.6; 04 M8; plan-13 C).

use model::Diagnostic;

use crate::codes::{E_MEDIA_SIZE, W_MEDIA_LARGE, W_MEDIA_VERY_LARGE};

/// Extension → MIME type for every type that may be copied into `site/`
/// (plan-13 C). Anything else is never published as media: an `.html`,
/// `.js` or `.xml` file would run on the site's origin.
const MEDIA_TYPES: [(&str, &str); 16] = [
    ("avif", "image/avif"),
    ("gif", "image/gif"),
    ("heic", "image/heic"),
    ("heif", "image/heif"),
    ("jpeg", "image/jpeg"),
    ("jpg", "image/jpeg"),
    ("m4a", "audio/mp4"),
    ("mp3", "audio/mpeg"),
    ("mp4", "video/mp4"),
    ("ogg", "audio/ogg"),
    ("pdf", "application/pdf"),
    ("png", "image/png"),
    ("svg", "image/svg+xml"),
    ("wav", "audio/wav"),
    ("webm", "video/webm"),
    ("webp", "image/webp"),
];

/// A file at or over this size is refused: GitHub's per-file limit
/// (02 §2.6).
pub const REFUSE_BYTES: u64 = 100 << 20;
/// A file over this size gets a warning: where GitHub starts warning
/// (02 §2.6).
pub const VERY_LARGE_BYTES: u64 = 50 << 20;
/// An image over this size gets a warning (R7, DEC-15).
pub const LARGE_IMAGE_BYTES: u64 = 1 << 20;
/// `site/` must stay under GitHub Pages' 1 GB, read as 10⁹ bytes, the
/// safe reading (02 §2.6).
pub const SITE_LIMIT_BYTES: u64 = 1_000_000_000;

/// The MIME type of a media file name, or `None` when the name is not on
/// the allowlist (plan-13 C). The extension is compared case-insensitively.
pub fn mime(name: &str) -> Option<&'static str> {
    let (_, ext) = name.rsplit_once('.')?;
    let ext = ext.to_ascii_lowercase();
    MEDIA_TYPES.iter().find(|(e, _)| *e == ext).map(|&(_, m)| m)
}

/// What the snapshot says about a media file (01 §3.4: "the browser reads
/// them from the snapshot").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MediaInfo {
    /// Its size in bytes.
    pub bytes: u64,
    /// Its MIME type, from the extension.
    pub mime: &'static str,
    /// Width and height as displayed (after EXIF or HEIF rotation), when
    /// the file says.
    pub size: Option<(u32, u32)>,
}

/// The [`MediaInfo`] of a file, or `None` when `name` isn't media.
pub fn info(name: &str, data: &[u8]) -> Option<MediaInfo> {
    let mime = mime(name)?;
    let size = if mime == "image/svg+xml" {
        svg_size(data)
    } else if mime.starts_with("image/") {
        raster_size(data)
    } else {
        None
    };
    Some(MediaInfo {
        bytes: u64::try_from(data.len()).unwrap_or(u64::MAX),
        mime,
        size,
    })
}

/// A raster image's displayed size: the header's width and height
/// (`imagesize`), swapped when EXIF orientation 5–8 or a HEIF quarter turn
/// rotates it, as browsers do (R7, DEC-15).
fn raster_size(data: &[u8]) -> Option<(u32, u32)> {
    let s = imagesize::blob_size(data).ok()?;
    let (w, h) = (u32::try_from(s.width).ok()?, u32::try_from(s.height).ok()?);
    if w == 0 || h == 0 {
        return None;
    }
    let turned = media_meta::orientation(data)
        .is_ok_and(|o| matches!(o.exif, Some(5..=8)) || matches!(o.heif_rotation, Some(1 | 3)));
    Some(if turned { (h, w) } else { (w, h) })
}

/// An SVG's size: the root's `width` and `height` in plain numbers or `px`,
/// else its `viewBox`. Other units, a percentage or an unreadable file give
/// none. Read with the DTD off, as the `svg` profile reads it.
fn svg_size(data: &[u8]) -> Option<(u32, u32)> {
    let text = std::str::from_utf8(data).ok()?;
    let doc = roxmltree::Document::parse(text).ok()?;
    let root = doc.root_element();
    let attr = |n: &str| root.attribute(n).and_then(length);
    if let (Some(w), Some(h)) = (attr("width"), attr("height")) {
        return Some((w, h));
    }
    let view: Vec<f64> = root
        .attribute("viewBox")?
        .split(|c: char| c.is_ascii_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    match view.as_slice() {
        [_, _, w, h] => Some((pixels(*w)?, pixels(*h)?)),
        _ => None,
    }
}

/// A CSS length in plain numbers or `px`, rounded to whole pixels.
fn length(v: &str) -> Option<u32> {
    let v = v.trim();
    pixels(v.strip_suffix("px").unwrap_or(v).trim().parse().ok()?)
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "checked finite, positive and below u32::MAX first"
)]
fn pixels(n: f64) -> Option<u32> {
    let r = n.round();
    (r.is_finite() && r >= 1.0 && r <= f64::from(u32::MAX)).then_some(r as u32)
}

/// The size warnings and refusals for one file in `site/` or the commit
/// (02 §2.6, R7, DEC-15). `image` adds the 1 MiB warning.
pub fn size_diagnostics(path: &str, bytes: u64, image: bool) -> Option<Diagnostic> {
    let mib = |n: u64| n >> 20;
    if bytes >= REFUSE_BYTES {
        Some(Diagnostic::error(
            E_MEDIA_SIZE,
            format!(
                "{path} is {} MiB; GitHub refuses files of {} MiB or more",
                mib(bytes),
                mib(REFUSE_BYTES)
            ),
        ))
    } else if bytes > VERY_LARGE_BYTES {
        Some(Diagnostic::warning(
            W_MEDIA_VERY_LARGE,
            format!(
                "{path} is {} MiB; GitHub warns about files over {} MiB",
                mib(bytes),
                mib(VERY_LARGE_BYTES)
            ),
        ))
    } else if image && bytes > LARGE_IMAGE_BYTES {
        Some(Diagnostic::warning(
            W_MEDIA_LARGE,
            format!("{path} is over 1 MiB, which makes the page slow to load"),
        ))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn plan13c_only_media_types_have_a_mime_type() {
        assert_eq!(mime("a/Fig.PNG"), Some("image/png"));
        assert_eq!(mime("clip.webm"), Some("video/webm"));
        assert_eq!(mime("paper.pdf"), Some("application/pdf"));
        for bad in [
            "x.html", "x.htm", "x.js", "x.mjs", "x.css", "x.xml", "x.json", "x.wasm", "x.svgz",
            "png", "x.",
        ] {
            assert_eq!(mime(bad), None, "{bad}");
        }
    }

    #[test]
    fn r7_png_size_from_the_header() {
        // A 3x2 PNG: signature, IHDR (width 3, height 2), no pixel data
        // needed for the header.
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend_from_slice(&3u32.to_be_bytes());
        png.extend_from_slice(&2u32.to_be_bytes());
        png.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
        let i = info("f.png", &png).unwrap();
        assert_eq!((i.mime, i.size, i.bytes), ("image/png", Some((3, 2)), 33));
    }

    #[test]
    fn r7_svg_size_from_attributes_or_viewbox() {
        let svg = |s: &str| info("i.svg", s.as_bytes()).unwrap().size;
        let ns = r#"xmlns="http://www.w3.org/2000/svg""#;
        assert_eq!(
            svg(&format!(r#"<svg {ns} width="40" height="20px"/>"#)),
            Some((40, 20))
        );
        assert_eq!(
            svg(&format!(r#"<svg {ns} viewBox="0 0 16.4 8"/>"#)),
            Some((16, 8))
        );
        assert_eq!(
            svg(&format!(r#"<svg {ns} width="50%" height="1em"/>"#)),
            None
        );
        assert_eq!(svg("<!DOCTYPE svg [<!ENTITY x 'y'>]><svg/>"), None);
        assert_eq!(svg("not xml"), None);
    }

    #[test]
    fn r7_video_and_audio_have_no_size() {
        assert_eq!(info("c.mp4", b"....ftypisom").unwrap().size, None);
    }

    #[test]
    fn r7_size_thresholds() {
        let code = |b: u64, img: bool| size_diagnostics("p", b, img).map(|d| d.code);
        assert_eq!(code(LARGE_IMAGE_BYTES, true), None);
        assert_eq!(
            code(LARGE_IMAGE_BYTES + 1, true).as_deref(),
            Some(W_MEDIA_LARGE)
        );
        assert_eq!(code(LARGE_IMAGE_BYTES + 1, false), None);
        assert_eq!(
            code(VERY_LARGE_BYTES + 1, false).as_deref(),
            Some(W_MEDIA_VERY_LARGE)
        );
        assert_eq!(
            code(REFUSE_BYTES - 1, false).as_deref(),
            Some(W_MEDIA_VERY_LARGE)
        );
        assert_eq!(code(REFUSE_BYTES, false).as_deref(), Some(E_MEDIA_SIZE));
    }
}
