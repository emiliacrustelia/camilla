//! The S12 fixtures (04 M12(b) verification, DEC-19): detection matches
//! S12's Detection table, and the strip is lossless in each format: coded
//! image data byte-identical, orientation kept, no location, owner, serial,
//! MakerNote or trailer finding left, author credit kept unless ticked.
//! Clean controls come back byte-identical.
//!
//! The fixtures are byte-exact copies of `spikes/04-metadata/fixtures/`.
//! Their values are fake: "Test Owner", SN-TEST-0001, a GPS point in the
//! open Atlantic.
#![allow(clippy::expect_used)]

mod common;

use common::*;
use media_meta::{FindingKind, Format, StripOptions, orientation, scan, strip};

/// The fake values the fixtures carry in location, owner and serial
/// fields. None may survive a default strip in the raw bytes (compressed
/// chunks excepted, which the rescan covers).
const CANARIES: &[&str] = &[
    "SN-TEST-0001",
    "LENS-TEST-0002",
    "Test Owner",
    "Testville",
    "Testland",
    "Test State",
    "Test Sublocation",
];

/// The author-credit values.
const AUTHOR: &[&str] = &["Test Artist", "Test Copyright Holder"];

const ALL: StripOptions = StripOptions {
    author_credit: true,
};

/// The checks every format shares after a default strip.
fn assert_stripped(src: &[u8], out: &[u8]) {
    assert_eq!(Format::sniff(out), Format::sniff(src));
    let left = scan(out).expect("rescan");
    for f in &left {
        assert_eq!(f.kind, FindingKind::AuthorCredit, "{f:?} left");
    }
    let before = scan(src).expect("scan");
    assert_eq!(
        left,
        of_kind(&before, FindingKind::AuthorCredit)
            .into_iter()
            .cloned()
            .collect::<Vec<_>>(),
        "author credit is kept by default"
    );
    for c in CANARIES {
        assert!(!contains(out, c.as_bytes()), "{c} left");
    }
    assert_eq!(orientation(out), orientation(src));
    // Idempotent: nothing left to strip.
    assert_eq!(strip(out, StripOptions::default()).expect("again"), out);
}

/// With author credit ticked, nothing at all is left.
fn assert_stripped_all(src: &[u8]) -> Vec<u8> {
    let out = strip(src, ALL).expect("strip");
    assert!(scan(&out).expect("rescan").is_empty());
    for c in CANARIES.iter().chain(AUTHOR) {
        assert!(!contains(&out, c.as_bytes()), "{c} left");
    }
    assert_eq!(orientation(&out), orientation(src));
    out
}

#[test]
fn m12b_jpeg_detection_matches_s12() {
    let f = scan(&fixture("sensitive.jpg")).expect("scan");
    assert_eq!(s12_counts(&f), [10, 11, 3, 6, 6]);
    assert!(of_kind(&f, FindingKind::MakerNote).is_empty());
    assert!(of_kind(&f, FindingKind::Trailer).is_empty());
    let containers: Vec<&str> = f.iter().map(|x| x.container.as_str()).collect();
    for c in ["APP1 Exif", "APP1 XMP", "APP13 IPTC"] {
        assert!(containers.contains(&c), "{c}");
    }
}

#[test]
fn m12b_jpeg_gps_stripped_losslessly() {
    let src = fixture("sensitive.jpg");
    let out = strip(&src, StripOptions::default()).expect("strip");
    assert_stripped(&src, &out);
    assert_eq!(jpeg_coded(&out), jpeg_coded(&src));
    assert_eq!(orientation(&out).expect("o").exif, Some(6));
    // Every segment keeps its place and length but APP13, whose IPTC block
    // is rebuilt without the location datasets (S12: 7110 -> 7040).
    let (a, b) = (jpeg_segments(&src), jpeg_segments(&out));
    assert_eq!(a.len(), b.len());
    for ((ma, pa), (mb, pb)) in a.iter().zip(&b) {
        assert_eq!(ma, mb);
        if *ma == 0xED {
            assert!(pb.len() < pa.len());
        } else {
            assert_eq!(pa.len(), pb.len());
        }
        // ICC and JFIF are untouched.
        if *ma == 0xE0 || *ma == 0xE2 {
            assert_eq!(pa, pb);
        }
    }
    assert_eq!(out.len(), 7040);
}

#[test]
fn d10_jpeg_author_credit_kept_by_default_removed_when_ticked() {
    let src = fixture("sensitive.jpg");
    let out = strip(&src, StripOptions::default()).expect("strip");
    assert_eq!(
        of_kind(&scan(&out).expect("rescan"), FindingKind::AuthorCredit).len(),
        6
    );
    let all = assert_stripped_all(&src);
    assert_eq!(jpeg_coded(&all), jpeg_coded(&src));
}

#[test]
fn dec19_jpeg_clean_control_is_byte_identical() {
    let src = fixture("clean.jpg");
    assert!(scan(&src).expect("scan").is_empty());
    assert_eq!(orientation(&src).expect("o").exif, Some(6));
    assert_eq!(strip(&src, StripOptions::default()).expect("strip"), src);
    assert_eq!(strip(&src, ALL).expect("strip"), src);
}

/// The PNG chunk types in order.
fn png_types(b: &[u8]) -> Vec<[u8; 4]> {
    png_chunks(b).into_iter().map(|(t, _)| t).collect()
}

#[test]
fn m12b_png_detection_matches_s12() {
    let f = scan(&fixture("sensitive.png")).expect("scan");
    assert_eq!(s12_counts(&f), [10, 11, 3, 6, 6]);
    let containers: Vec<&str> = f.iter().map(|x| x.container.as_str()).collect();
    for c in ["eXIf", "iTXt XMP", "zTXt Raw profile type iptc"] {
        assert!(containers.contains(&c), "{c}");
    }
}

#[test]
fn m12b_png_raw_profile_detection_matches_s12() {
    let f = scan(&fixture("rawprofile.png")).expect("scan");
    assert_eq!(s12_counts(&f), [7, 0, 1, 2, 2]);
    assert!(
        f.iter()
            .all(|x| x.container == "tEXt Raw profile type exif")
    );
}

#[test]
fn m12b_png_gps_stripped_losslessly() {
    let src = fixture("sensitive.png");
    let out = strip(&src, StripOptions::default()).expect("strip");
    assert_stripped(&src, &out);
    // Every CRC checks out (png_chunks asserts it), the chunk order is
    // kept, and IDAT, IHDR and the ICC profile are byte-identical.
    assert_eq!(png_types(&out), png_types(&src));
    for typ in [b"IHDR", b"iCCP", b"IDAT", b"IEND"] {
        assert_eq!(png_data(&out, typ), png_data(&src, typ));
    }
    // eXIf and the uncompressed XMP keep their length; the IPTC zTXt is
    // compressed again, so its size may change.
    assert_eq!(
        png_data(&out, b"eXIf")[0].len(),
        png_data(&src, b"eXIf")[0].len()
    );
    assert_eq!(
        png_data(&out, b"iTXt")[0].len(),
        png_data(&src, b"iTXt")[0].len()
    );
    assert_eq!(orientation(&out).expect("o").exif, Some(6));
}

#[test]
fn d10_png_author_credit_kept_by_default_removed_when_ticked() {
    let src = fixture("sensitive.png");
    let out = strip(&src, StripOptions::default()).expect("strip");
    assert_eq!(
        of_kind(&scan(&out).expect("rescan"), FindingKind::AuthorCredit).len(),
        6
    );
    let all = assert_stripped_all(&src);
    assert_eq!(png_data(&all, b"IDAT"), png_data(&src, b"IDAT"));
}

#[test]
fn m12b_png_raw_profile_stripped_in_place() {
    let src = fixture("rawprofile.png");
    let out = strip(&src, StripOptions::default()).expect("strip");
    assert_stripped(&src, &out);
    // S12: 1641 -> 1641; the profile is rewritten digit by digit.
    assert_eq!(out.len(), src.len());
    assert_eq!(png_data(&out, b"IDAT"), png_data(&src, b"IDAT"));
    assert_eq!(orientation(&out).expect("o").exif, None);
    let all = assert_stripped_all(&src);
    assert_eq!(all.len(), src.len());
}

#[test]
fn dec19_png_clean_control_is_byte_identical() {
    let src = fixture("clean.png");
    assert!(scan(&src).expect("scan").is_empty());
    assert_eq!(orientation(&src).expect("o").exif, Some(6));
    assert_eq!(strip(&src, StripOptions::default()).expect("strip"), src);
    assert_eq!(strip(&src, ALL).expect("strip"), src);
}

/// Checks that only bytes inside `EXIF` and `XMP ` chunk data differ, and
/// every other chunk (VP8X, ICCP, VP8L) is byte-identical.
fn assert_webp_in_place(src: &[u8], out: &[u8]) {
    assert_eq!(out.len(), src.len());
    let (a, b) = (webp_chunks(src), webp_chunks(out));
    assert_eq!(a.len(), b.len());
    for ((fa, ra), (fb, rb)) in a.iter().zip(&b) {
        assert_eq!((fa, ra), (fb, rb), "chunk layout");
        if fa != b"EXIF" && fa != b"XMP " {
            assert_eq!(src[ra.clone()], out[rb.clone()], "{fa:?}");
        }
    }
    // Outside the chunk data (RIFF and chunk headers) nothing changed.
    let mut outside_a = src.to_vec();
    let mut outside_b = out.to_vec();
    for (_, r) in &a {
        outside_a[r.clone()].fill(0);
        outside_b[r.clone()].fill(0);
    }
    assert_eq!(outside_a, outside_b);
}

#[test]
fn m12b_webp_detection_matches_s12() {
    let f = scan(&fixture("sensitive.webp")).expect("scan");
    assert_eq!(s12_counts(&f), [10, 6, 3, 6, 4]);
    let containers: Vec<&str> = f.iter().map(|x| x.container.as_str()).collect();
    for c in ["EXIF chunk", "XMP chunk"] {
        assert!(containers.contains(&c), "{c}");
    }
}

#[test]
fn m12b_webp_gps_stripped_losslessly() {
    let src = fixture("sensitive.webp");
    let out = strip(&src, StripOptions::default()).expect("strip");
    assert_stripped(&src, &out);
    assert_webp_in_place(&src, &out);
    assert_eq!(webp_data(&out, b"VP8L"), webp_data(&src, b"VP8L"));
    assert_eq!(orientation(&out).expect("o").exif, Some(6));
}

#[test]
fn d10_webp_author_credit_kept_by_default_removed_when_ticked() {
    let src = fixture("sensitive.webp");
    let out = strip(&src, StripOptions::default()).expect("strip");
    assert_eq!(
        of_kind(&scan(&out).expect("rescan"), FindingKind::AuthorCredit).len(),
        4
    );
    let all = assert_stripped_all(&src);
    assert_webp_in_place(&src, &all);
}

#[test]
fn dec19_webp_clean_control_is_byte_identical() {
    let src = fixture("clean.webp");
    assert!(scan(&src).expect("scan").is_empty());
    assert_eq!(orientation(&src).expect("o").exif, Some(6));
    assert_eq!(strip(&src, StripOptions::default()).expect("strip"), src);
    assert_eq!(strip(&src, ALL).expect("strip"), src);
}

/// Where sensitive.heic keeps its items, from its `iloc` (S12's dump, and
/// `boxes`/`iloc` by hand): item 2 (Exif) at 572, 466 bytes; item 3 (XMP)
/// at 1038, 4748 bytes; item 1 (hvc1, the coded image) at 5786, 513 bytes,
/// to the end of the file. Everything before 572 is boxes: `ftyp`, `meta`
/// with `iloc` and the `irot` property, and the `mdat` header.
const HEIC_EXIF: std::ops::Range<usize> = 572..1038;
const HEIC_XMP: std::ops::Range<usize> = 1038..5786;
const HEIC_HVC1: std::ops::Range<usize> = 5786..6299;

/// Only the Exif and XMP item payloads changed.
fn assert_heic_in_place(src: &[u8], out: &[u8]) {
    assert_eq!(src.len(), 6299);
    assert_eq!(out.len(), src.len(), "HEIC length unchanged");
    assert_eq!(out[..HEIC_EXIF.start], src[..HEIC_EXIF.start], "boxes");
    assert_eq!(out[HEIC_HVC1], src[HEIC_HVC1], "coded image data");
    assert_ne!(out[HEIC_EXIF], src[HEIC_EXIF]);
    assert_ne!(out[HEIC_XMP], src[HEIC_XMP]);
}

#[test]
fn m12b_heic_detection_matches_s12() {
    let f = scan(&fixture("sensitive.heic")).expect("scan");
    assert_eq!(s12_counts(&f), [10, 6, 3, 6, 4]);
    let containers: Vec<&str> = f.iter().map(|x| x.container.as_str()).collect();
    for c in ["Exif item", "XMP item"] {
        assert!(containers.contains(&c), "{c}");
    }
}

#[test]
fn m12b_heic_gps_stripped_in_place() {
    let src = fixture("sensitive.heic");
    let out = strip(&src, StripOptions::default()).expect("strip");
    assert_stripped(&src, &out);
    assert_heic_in_place(&src, &out);
    let o = orientation(&out).expect("o");
    assert_eq!(
        (o.exif, o.heif_rotation, o.heif_mirror),
        (Some(6), Some(3), None)
    );
}

#[test]
fn d10_heic_author_credit_kept_by_default_removed_when_ticked() {
    let src = fixture("sensitive.heic");
    let out = strip(&src, StripOptions::default()).expect("strip");
    assert_eq!(
        of_kind(&scan(&out).expect("rescan"), FindingKind::AuthorCredit).len(),
        4
    );
    let all = assert_stripped_all(&src);
    assert_heic_in_place(&src, &all);
}

#[test]
fn dec19_heic_clean_control_is_byte_identical() {
    let src = fixture("clean.heic");
    assert!(scan(&src).expect("scan").is_empty());
    let o = orientation(&src).expect("o");
    assert_eq!((o.exif, o.heif_rotation), (Some(6), Some(3)));
    assert_eq!(strip(&src, StripOptions::default()).expect("strip"), src);
    assert_eq!(strip(&src, ALL).expect("strip"), src);
}
