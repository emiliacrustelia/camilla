//! Base images for the fixtures (S12). The `image` crate writes a synthetic
//! 64x48 picture as PNG, JPEG and lossless WebP; `scripts/make-fixtures.sh`
//! then makes the HEIC with `sips` and adds the metadata with exiftool.

use std::fs;
use std::io;
use std::path::Path;

use image::ImageEncoder;
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::codecs::webp::WebPEncoder;

/// Width and height of the synthetic picture: non-square, so a lost or
/// applied orientation shows in the decoded size.
pub const WIDTH: u32 = 64;
pub const HEIGHT: u32 = 48;

/// A gradient with a checkerboard and a red block in the top-left corner,
/// so rotation and mirroring are visible.
pub fn synthetic_rgb() -> Vec<u8> {
    let mut buf = Vec::with_capacity((WIDTH * HEIGHT * 3) as usize);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let corner = x < 12 && y < 8;
            let check = ((x / 8) + (y / 8)) % 2 == 0;
            let r = if corner { 230 } else { (x * 4) as u8 };
            let g = if corner { 20 } else { (y * 5) as u8 };
            let b = if corner {
                20
            } else if check {
                200
            } else {
                40
            };
            buf.extend_from_slice(&[r, g, b]);
        }
    }
    buf
}

/// A small, structurally valid ICC v2 display profile with only a
/// description and a copyright tag. It is not a usable colour profile; it
/// proves that unrelated metadata (the ICC segment or chunk) survives the
/// strip. Hand-built so the fixtures carry no third-party profile.
pub fn test_icc_profile() -> Vec<u8> {
    fn desc_tag(text: &str) -> Vec<u8> {
        let mut t = Vec::new();
        t.extend_from_slice(b"desc");
        t.extend_from_slice(&[0; 4]);
        t.extend_from_slice(&((text.len() + 1) as u32).to_be_bytes());
        t.extend_from_slice(text.as_bytes());
        t.push(0);
        t.extend_from_slice(&[0; 4]); // Unicode language code
        t.extend_from_slice(&[0; 4]); // Unicode count
        t.extend_from_slice(&[0; 2]); // ScriptCode code
        t.push(0); // ScriptCode count
        t.extend_from_slice(&[0; 67]);
        while t.len() % 4 != 0 {
            t.push(0);
        }
        t
    }
    fn text_tag(text: &str) -> Vec<u8> {
        let mut t = Vec::new();
        t.extend_from_slice(b"text");
        t.extend_from_slice(&[0; 4]);
        t.extend_from_slice(text.as_bytes());
        t.push(0);
        while t.len() % 4 != 0 {
            t.push(0);
        }
        t
    }
    let desc = desc_tag("S12 test profile");
    let cprt = text_tag("No copyright, test fixture");
    let table_len = 4 + 2 * 12;
    let desc_off = 128 + table_len;
    let cprt_off = desc_off + desc.len();
    let total = cprt_off + cprt.len();

    let mut p = Vec::with_capacity(total);
    p.extend_from_slice(&(total as u32).to_be_bytes());
    p.extend_from_slice(&[0; 4]); // CMM
    p.extend_from_slice(&[0x02, 0x10, 0, 0]); // version 2.1
    p.extend_from_slice(b"mntr");
    p.extend_from_slice(b"RGB ");
    p.extend_from_slice(b"XYZ ");
    for v in [2026u16, 1, 1, 0, 0, 0] {
        p.extend_from_slice(&v.to_be_bytes());
    }
    p.extend_from_slice(b"acsp");
    p.extend_from_slice(&[0; 4]); // platform
    p.extend_from_slice(&[0; 4]); // flags
    p.extend_from_slice(&[0; 4]); // manufacturer
    p.extend_from_slice(&[0; 4]); // model
    p.extend_from_slice(&[0; 8]); // attributes
    p.extend_from_slice(&[0; 4]); // intent
    for v in [0x0000_F6D6u32, 0x0001_0000, 0x0000_D32D] {
        p.extend_from_slice(&v.to_be_bytes()); // D50 illuminant
    }
    p.extend_from_slice(&[0; 4]); // creator
    p.extend_from_slice(&[0; 16]); // profile id
    p.extend_from_slice(&[0; 28]); // reserved
    debug_assert_eq!(p.len(), 128);
    p.extend_from_slice(&2u32.to_be_bytes());
    for (sig, off, len) in [
        (b"desc", desc_off, desc.len()),
        (b"cprt", cprt_off, cprt.len()),
    ] {
        p.extend_from_slice(sig);
        p.extend_from_slice(&(off as u32).to_be_bytes());
        p.extend_from_slice(&(len as u32).to_be_bytes());
    }
    p.extend_from_slice(&desc);
    p.extend_from_slice(&cprt);
    p
}

/// Writes `base.png`, `base.jpg`, `base.webp` and `test.icc` into `dir`.
pub fn write_base(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let rgb = synthetic_rgb();
    let color = image::ExtendedColorType::Rgb8;

    let mut png = Vec::new();
    PngEncoder::new(&mut png)
        .write_image(&rgb, WIDTH, HEIGHT, color)
        .map_err(io::Error::other)?;
    fs::write(dir.join("base.png"), png)?;

    let mut jpg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpg, 90)
        .write_image(&rgb, WIDTH, HEIGHT, color)
        .map_err(io::Error::other)?;
    fs::write(dir.join("base.jpg"), jpg)?;

    let mut webp = Vec::new();
    WebPEncoder::new_lossless(&mut webp)
        .write_image(&rgb, WIDTH, HEIGHT, color)
        .map_err(io::Error::other)?;
    fs::write(dir.join("base.webp"), webp)?;

    fs::write(dir.join("test.icc"), test_icc_profile())?;
    Ok(())
}

/// Makes the raw-profile fixture: `png` plus a `tEXt` "Raw profile type
/// exif" chunk holding the APP1 Exif payload of `jpeg_with_exif`, the way
/// ImageMagick stores EXIF in PNG.
pub fn write_raw_profile_png(jpeg_with_exif: &Path, png: &Path, out: &Path) -> crate::Result<()> {
    let io = |e: io::Error| crate::Error(e.to_string());
    let j = fs::read(jpeg_with_exif).map_err(io)?;
    let l = crate::jpeg::parse(&j)?;
    let exif = l
        .header
        .iter()
        .map(|s| &j[s.data.clone()])
        .find(|d| d.starts_with(b"Exif\0"))
        .ok_or(crate::Error("no APP1 Exif in the source JPEG".into()))?;
    let p = fs::read(png).map_err(io)?;
    fs::write(out, crate::png::add_raw_profile_exif(&p, exif)?).map_err(io)
}
