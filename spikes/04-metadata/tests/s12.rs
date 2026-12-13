//! Spike S12 fixture tests (01 §3.4, DEC-14 D10, 04 T6.5 and M12(b): "a
//! GPS JPEG raises the warning and strips losslessly"). They read the
//! committed fixtures and need neither exiftool nor sips.

use std::path::PathBuf;

use meta_spike::crates_eval::CrateStrip;
use meta_spike::{Approach, Format, Kind, Policy, detect, heif, orientation, strip, verify};

const APPROACHES: [Approach; 2] = [Approach::Scrub, Approach::Replace];

fn fixture(name: &str) -> Vec<u8> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(name);
    std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

fn kinds(b: &[u8]) -> Vec<Kind> {
    let mut k: Vec<Kind> = detect(b).expect("detect").iter().map(|f| f.kind).collect();
    k.dedup();
    k
}

fn fields(b: &[u8]) -> Vec<String> {
    detect(b)
        .expect("detect")
        .into_iter()
        .map(|f| f.field)
        .collect()
}

/// The checks every strip of a sensitive fixture must pass: pixels and
/// coded data identical, orientation unchanged, nothing sensitive left,
/// none of the fake values left in the bytes.
fn assert_lossless_strip(name: &str, fmt: Format, approach: Approach) -> Vec<u8> {
    let src = fixture(name);
    let out = strip(&src, approach, &Policy::default()).expect("strip");
    assert_ne!(out, src, "{name} {approach:?}: nothing was stripped");

    if fmt != Format::Heif {
        assert_eq!(
            verify::rgba_sha256(&src, fmt).expect("decode before"),
            verify::rgba_sha256(&out, fmt).expect("decode after"),
            "{name} {approach:?}: decoded pixels differ"
        );
    }
    assert_eq!(
        verify::coded_sha256(&src, fmt).expect("coded before"),
        verify::coded_sha256(&out, fmt).expect("coded after"),
        "{name} {approach:?}: coded image data differs"
    );
    assert_eq!(
        orientation(&src).expect("orientation before"),
        orientation(&out).expect("orientation after"),
        "{name} {approach:?}: orientation changed"
    );
    let policy = Policy::default();
    let left: Vec<_> = detect(&out)
        .expect("detect after")
        .into_iter()
        .filter(|f| policy.removes(f.kind))
        .collect();
    assert!(left.is_empty(), "{name} {approach:?}: left {left:?}");
    assert_eq!(
        verify::canaries_present(&out),
        Vec::<&str>::new(),
        "{name} {approach:?}: fake values still in the bytes"
    );
    // Idempotent: a second strip finds nothing and changes nothing.
    assert_eq!(strip(&out, approach, &policy).expect("restrip"), out);
    out
}

// ---------- JPEG ----------

#[test]
fn s12_jpeg_gps_and_serial_detected() {
    let b = fixture("sensitive.jpg");
    let k = kinds(&b);
    for want in [Kind::Gps, Kind::Location, Kind::Owner, Kind::Serial] {
        assert!(k.contains(&want), "missing {want:?} in {k:?}");
    }
    let f = fields(&b);
    for want in [
        "EXIF:GPS:GPSLatitude",
        "EXIF:ExifIFD:BodySerialNumber",
        "EXIF:ExifIFD:LensSerialNumber",
        "EXIF:ExifIFD:CameraOwnerName",
        "XMP-exif:GPSLatitude",
        "XMP-photoshop:City",
        "XMP-iptcExt:LocationCreated",
        "XMP-aux:SerialNumber",
        "IPTC:City",
        "IPTC:Country-PrimaryLocationName",
    ] {
        assert!(f.iter().any(|x| x == want), "missing {want}");
    }
}

#[test]
fn s12_jpeg_strip_lossless_keeps_orientation() {
    for a in APPROACHES {
        let out = assert_lossless_strip("sensitive.jpg", Format::Jpeg, a);
        assert_eq!(orientation(&out).expect("o").exif, Some(6));
    }
}

#[test]
fn s12_jpeg_scrub_keeps_icc_and_unrelated_tags() {
    let src = fixture("sensitive.jpg");
    let out = strip(&src, Approach::Scrub, &Policy::default()).expect("strip");
    let has = |b: &[u8], s: &[u8]| b.windows(s.len()).any(|w| w == s);
    // ICC profile, Make, LensModel and the XMP title survive (a); Artist
    // and Copyright stay under the default policy (decision pending).
    for kept in [
        &b"S12 test profile"[..],
        b"TestMake",
        b"TestLens 50mm",
        b"Synthetic S12 fixture",
        b"Test Artist",
    ] {
        assert!(has(&out, kept), "lost {}", String::from_utf8_lossy(kept));
    }
    // The EXIF and XMP segments keep their length (in-place edit).
    let seg = |b: &[u8]| meta_spike::jpeg::segment_kinds(b).expect("segments");
    let (before, after) = (seg(&src), seg(&out));
    assert!(before.iter().any(|s| s.contains("Exif")));
    for s in before
        .iter()
        .filter(|s| s.contains("Exif") || s.contains("XMP"))
    {
        assert!(after.contains(s), "segment {s} changed size");
    }
}

#[test]
fn s12_jpeg_replace_leaves_only_orientation_exif() {
    let out = strip(
        &fixture("sensitive.jpg"),
        Approach::Replace,
        &Policy::default(),
    )
    .expect("strip");
    let seg = meta_spike::jpeg::segment_kinds(&out).expect("segments");
    assert!(seg.iter().any(|s| s == "FFE1 Exif (32 bytes)"), "{seg:?}");
    assert!(
        !seg.iter()
            .any(|s| s.contains("XMP") || s.contains("Photoshop"))
    );
    assert!(
        seg.iter().any(|s| s.contains("ICC")),
        "ICC must stay: {seg:?}"
    );
}

#[test]
fn s12_author_policy_removes_artist_and_creator() {
    let src = fixture("sensitive.jpg");
    let policy = Policy {
        author: true,
        makernote: false,
    };
    let out = strip(&src, Approach::Scrub, &policy).expect("strip");
    assert!(!kinds(&out).contains(&Kind::Author));
    assert!(!out.windows(11).any(|w| w == b"Test Artist"));
    // Default policy keeps them and reports them.
    let out = strip(&src, Approach::Scrub, &Policy::default()).expect("strip");
    assert!(kinds(&out).contains(&Kind::Author));
}

// ---------- PNG ----------

#[test]
fn s12_png_gps_serial_and_iptc_detected() {
    let b = fixture("sensitive.png");
    let f = detect(&b).expect("detect");
    let has = |field: &str, container: &str| {
        f.iter()
            .any(|x| x.field == field && x.container.contains(container))
    };
    assert!(has("EXIF:GPS:GPSLatitude", "eXIf"));
    assert!(has("EXIF:ExifIFD:BodySerialNumber", "eXIf"));
    assert!(has("XMP-photoshop:City", "iTXt"));
    // IPTC in a compressed zTXt raw profile, inflated through `image`.
    assert!(has("IPTC:City", "zTXt Raw profile type iptc"));
}

#[test]
fn s12_png_strip_lossless_keeps_orientation() {
    for a in APPROACHES {
        let out = assert_lossless_strip("sensitive.png", Format::Png, a);
        assert_eq!(orientation(&out).expect("o").exif, Some(6));
        // Every chunk still has a valid CRC.
        let (chunks, _) = meta_spike::png::parse(&out).expect("parse");
        for c in chunks {
            let crc = u32::from_be_bytes(out[c.data.end..c.end].try_into().expect("4 bytes"));
            assert_eq!(crc, meta_spike::png::crc32(&[&c.typ, &out[c.data.clone()]]));
        }
    }
}

#[test]
fn s12_png_raw_profile_exif_detected_and_stripped() {
    let b = fixture("rawprofile.png");
    let f = detect(&b).expect("detect");
    assert!(
        f.iter()
            .any(|x| x.field == "EXIF:GPS:GPSLatitude" && x.container.contains("tEXt Raw profile"))
    );
    assert!(f.iter().any(|x| x.field == "EXIF:ExifIFD:BodySerialNumber"));
    for a in APPROACHES {
        assert_lossless_strip("rawprofile.png", Format::Png, a);
    }
}

// ---------- WebP ----------

#[test]
fn s12_webp_gps_and_serial_detected() {
    let f = fields(&fixture("sensitive.webp"));
    for want in [
        "EXIF:GPS:GPSLatitude",
        "EXIF:ExifIFD:BodySerialNumber",
        "XMP-exif:GPSLongitude",
        "XMP-photoshop:Country",
    ] {
        assert!(f.iter().any(|x| x == want), "missing {want}");
    }
}

#[test]
fn s12_webp_strip_lossless_keeps_orientation() {
    for a in APPROACHES {
        let out = assert_lossless_strip("sensitive.webp", Format::WebP, a);
        assert_eq!(orientation(&out).expect("o").exif, Some(6));
        // VP8X flags match the chunks present.
        let kinds = meta_spike::webp::chunk_kinds(&out).expect("chunks");
        let flags = &kinds[0];
        let has_xmp = kinds.iter().any(|k| k.starts_with("XMP "));
        assert_eq!(flags.contains("flags=0x2C"), has_xmp, "{kinds:?}");
    }
}

// ---------- HEIC ----------

#[test]
fn s12_heic_gps_and_serial_detected() {
    let f = detect(&fixture("sensitive.heic")).expect("detect");
    let has = |field: &str, container: &str| {
        f.iter()
            .any(|x| x.field == field && x.container == container)
    };
    assert!(has("EXIF:GPS:GPSLatitude", "HEIF Exif item"));
    assert!(has("EXIF:ExifIFD:BodySerialNumber", "HEIF Exif item"));
    assert!(has("XMP-exif:GPSLatitude", "HEIF XMP item"));
    assert!(has("XMP-aux:SerialNumber", "HEIF XMP item"));
}

#[test]
fn s12_heic_strip_in_place_keeps_coded_data_and_irot() {
    let src = fixture("sensitive.heic");
    for a in APPROACHES {
        let out = assert_lossless_strip("sensitive.heic", Format::Heif, a);
        assert_eq!(out.len(), src.len(), "in-place edit must keep the length");
        assert!(
            verify::heif_outside_metadata_identical(&src, &out).expect("compare"),
            "{a:?}: a byte outside the Exif/XMP item extents changed"
        );
        let o = orientation(&out).expect("o");
        assert_eq!((o.exif, o.irot), (Some(6), Some(3)));
        // The item table is unchanged: same items, same extents.
        assert_eq!(
            heif::item_kinds(&src).expect("items"),
            heif::item_kinds(&out).expect("items")
        );
    }
}

// ---------- clean controls ----------

#[test]
fn s12_clean_file_strip_is_noop() {
    for name in ["clean.jpg", "clean.png", "clean.webp", "clean.heic"] {
        let b = fixture(name);
        assert!(detect(&b).expect("detect").is_empty(), "{name}");
        for a in APPROACHES {
            assert_eq!(
                strip(&b, a, &Policy::default()).expect("strip"),
                b,
                "{name} {a:?}"
            );
        }
    }
}

// ---------- crate evidence (S12 task 5) ----------

#[test]
fn s12_crate_little_exif_webp_write_changes_bitstream() {
    // little_exif 0.6.23 overwrites the last 8 bytes of the VP8L chunk
    // when it writes EXIF into a WebP: the image no longer decodes.
    let src = fixture("clean.webp");
    let out = CrateStrip::LittleExif
        .run(&src, Format::WebP)
        .expect("little_exif writes");
    assert_ne!(
        verify::coded_sha256(&src, Format::WebP).expect("before"),
        verify::coded_sha256(&out, Format::WebP).expect("after")
    );
    assert!(verify::rgba_sha256(&out, Format::WebP).is_err());
}

#[test]
fn s12_crate_little_exif_png_moves_exif_out_of_exif_chunk() {
    // little_exif writes PNG EXIF as a zTXt raw profile (its
    // `as_zTXt_chunk: false` is ignored on write), so the eXIf chunk that
    // browsers read for orientation is gone.
    let src = fixture("clean.png");
    let out = CrateStrip::LittleExif
        .run(&src, Format::Png)
        .expect("little_exif writes");
    assert_eq!(orientation(&src).expect("o").exif, Some(6));
    assert_eq!(orientation(&out).expect("o").exif, None);
}

#[test]
fn s12_crate_img_parts_webp_keeps_stale_xmp_flag() {
    // img-parts 0.4.2 removes the XMP chunk but leaves the VP8X XMP flag
    // set; the `image` WebP decoder then refuses the file (ChunkMissing).
    let out = CrateStrip::ImgPartsReplace
        .run(&fixture("sensitive.webp"), Format::WebP)
        .expect("img-parts writes");
    let kinds = meta_spike::webp::chunk_kinds(&out).expect("chunks");
    assert!(kinds[0].contains("flags=0x2C"), "{kinds:?}");
    assert!(!kinds.iter().any(|k| k.starts_with("XMP ")));
    assert!(verify::rgba_sha256(&out, Format::WebP).is_err());
}

#[test]
fn s12_crate_kamadak_reads_exif_in_all_four_formats() {
    for (name, _) in [
        ("sensitive.jpg", Format::Jpeg),
        ("sensitive.png", Format::Png),
        ("sensitive.webp", Format::WebP),
        ("sensitive.heic", Format::Heif),
    ] {
        let r = meta_spike::crates_eval::read_kamadak(&fixture(name));
        assert_eq!(r.error, None, "{name}");
        assert!(r.found.iter().any(|f| f.starts_with("GPS")), "{name}");
        assert!(r.found.iter().any(|f| f == "BodySerialNumber"), "{name}");
        assert_eq!(r.orientation, Some(6), "{name}");
    }
}

#[test]
fn s12_hostile_input_never_panics() {
    // Truncations and single-byte corruptions of every sensitive fixture:
    // detect, strip and orientation may fail, but must not panic.
    let policy = Policy {
        author: true,
        makernote: true,
    };
    for name in [
        "sensitive.jpg",
        "sensitive.png",
        "rawprofile.png",
        "sensitive.webp",
        "sensitive.heic",
    ] {
        let b = fixture(name);
        let mut cases: Vec<Vec<u8>> = (0..b.len()).step_by(3).map(|n| b[..n].to_vec()).collect();
        for i in (0..b.len()).step_by(5) {
            for x in [0x00, 0xFF, 0x80] {
                let mut c = b.clone();
                c[i] = x;
                cases.push(c);
            }
        }
        for c in cases {
            let _ = detect(&c);
            let _ = orientation(&c);
            for a in APPROACHES {
                let _ = strip(&c, a, &policy);
            }
        }
    }
}
