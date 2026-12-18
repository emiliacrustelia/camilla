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
