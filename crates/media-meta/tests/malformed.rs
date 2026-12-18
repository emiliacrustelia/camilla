//! Malformed input is an error, never a panic or an endless loop (04 M9
//! spirit, 04 M12(b)): truncations and byte mutations of every fixture,
//! and absurd lengths and loops per container.
#![allow(clippy::expect_used)]

mod common;

use common::*;
use media_meta::{FindingKind, MetaError, StripOptions, orientation, scan, strip};

const FIXTURES: &[&str] = &[
    "sensitive.jpg",
    "clean.jpg",
    "sensitive.png",
    "clean.png",
    "rawprofile.png",
    "sensitive.webp",
    "clean.webp",
    "sensitive.heic",
    "clean.heic",
];

const ALL: StripOptions = StripOptions {
    author_credit: true,
};

/// Runs everything on `b`. A strip that succeeds must leave nothing it
/// removes and keep the orientation (the crate checks this itself; this
/// checks it again from outside).
fn exercise(b: &[u8]) {
    let scanned = scan(b);
    let before = orientation(b);
    for opts in [StripOptions::default(), ALL] {
        match strip(b, opts) {
            Ok(out) => {
                let left = scan(&out).expect("a strip's output scans");
                assert!(left.iter().all(|f| !opts.removes(f.kind)), "{left:?} left");
                assert_eq!(orientation(&out), before);
                assert!(scanned.is_ok());
            }
            Err(e) => assert!(
                !matches!(e, MetaError::StripCheck(_)),
                "the strip missed something: {e}"
            ),
        }
    }
}

#[test]
fn m9_every_truncation_of_every_fixture_is_an_error() {
    for name in FIXTURES {
        let b = fixture(name);
        // A JPEG cut inside its scan data is read as is (a partial
        // download still displays); every segment before it was read.
        let scan_data = if name.ends_with(".jpg") {
            2 + jpeg_segments(&b)
                .iter()
                .map(|(_, p)| 4 + p.len())
                .sum::<usize>()
        } else {
            usize::MAX
        };
        for n in 0..b.len() {
            let cut = &b[..n];
            if n > scan_data {
                exercise(cut);
                continue;
            }
            assert!(scan(cut).is_err(), "{name} cut at {n} scanned");
            assert!(
                strip(cut, StripOptions::default()).is_err(),
                "{name} cut at {n} stripped"
            );
            let _ = orientation(cut);
        }
    }
}

#[test]
fn m9_byte_mutations_never_panic_and_strips_stay_clean() {
    for name in FIXTURES {
        let b = fixture(name);
        // Every header byte, then a stride through the rest.
        let positions = (0..b.len().min(700)).chain((700..b.len()).step_by(11));
        for at in positions {
            for v in [0x00, 0xFF, b[at] ^ 0x01] {
                if v == b[at] {
                    continue;
                }
                let mut m = b.clone();
                m[at] = v;
                exercise(&m);
            }
        }
    }
}

#[test]
fn m9_jpeg_absurd_lengths_are_errors() {
    // A segment longer than the file, and one shorter than its own length
    // field.
    let app0 = segment(0xE0, b"JFIF\0");
    let src = jpeg(std::slice::from_ref(&app0), &[]);
    let mut long = src.clone();
    long[4..6].copy_from_slice(&0xFFFFu16.to_be_bytes());
    assert_eq!(scan(&long), Err(MetaError::Truncated("JPEG segment")));
    let mut short = src.clone();
    short[4..6].copy_from_slice(&1u16.to_be_bytes());
    assert_eq!(
        scan(&short),
        Err(MetaError::Malformed("JPEG segment length"))
    );
    // Cut before the scan: an error. Cut inside the scan data: read as is.
    let header = 2 + app0.len();
    assert_eq!(
        scan(&src[..header]),
        Err(MetaError::Truncated("JPEG header"))
    );
    let partial = &src[..src.len() - 2];
    assert_eq!(scan(partial), Ok(Vec::new()));
    assert_eq!(
        strip(partial, StripOptions::default()).as_deref(),
        Ok(partial)
    );
    // Garbage where a marker should be.
    let mut garbage = src.clone();
    garbage[header] = 0x12;
    assert_eq!(scan(&garbage), Err(MetaError::Malformed("JPEG marker")));
}

#[test]
fn m9_exif_ifd_loops_and_counts_are_errors() {
    let le = false;
    let t = tiff(le, vec![short(0x0112, 6, le)], vec![], vec![]);
    // IFD0's next-IFD pointer, after its one entry, points back at IFD0.
    let mut looped = t.clone();
    looped[8 + 2 + 12..8 + 2 + 12 + 4].copy_from_slice(&8u32.to_be_bytes());
    let src = jpeg(&[app1_exif(&looped)], &[]);
    assert_eq!(scan(&src), Err(MetaError::Malformed("EXIF IFD loop")));
    assert_eq!(
        strip(&src, StripOptions::default()),
        Err(MetaError::Malformed("EXIF IFD loop"))
    );
    // An entry count far past the payload.
    let mut many = t.clone();
    many[8..10].copy_from_slice(&0xFFFFu16.to_be_bytes());
    let src = jpeg(&[app1_exif(&many)], &[]);
    assert_eq!(scan(&src), Err(MetaError::Limit("EXIF IFD entries")));
    // An entry whose value lies past the end: the tag is still a finding,
    // and the strip drops the entry (there are no value bytes to zero).
    let big = tiff(le, vec![ascii(0x013B, "Test Artist")], vec![], vec![]);
    let mut past = big.clone();
    past[8 + 2 + 8..8 + 2 + 12].copy_from_slice(&0x7FFF_FFF0u32.to_be_bytes());
    let src = jpeg(&[app1_exif(&past)], &[]);
    assert_eq!(scan(&src).expect("scan").len(), 1);
    let out = strip(&src, ALL).expect("strip");
    assert_eq!(out.len(), src.len());
    assert!(scan(&out).expect("rescan").is_empty());
}

#[test]
fn m9_xmp_with_a_dtd_is_refused() {
    let mut p = XMP_SIG.to_vec();
    p.extend_from_slice(
        b"<!DOCTYPE x [<!ENTITY a 'aaaaaaaaaa'><!ENTITY b '&a;&a;&a;&a;'>]>\
          <x:xmpmeta xmlns:x='adobe:ns:meta/'>&b;</x:xmpmeta>",
    );
    let src = jpeg(&[segment(0xE1, &p)], &[]);
    assert_eq!(scan(&src), Err(MetaError::Malformed("XMP")));
}

#[test]
fn m9_png_absurd_lengths_are_errors() {
    let mut chunks = png_chunks(&fixture("clean.png"));
    let iend = chunks.pop().expect("IEND");
    let src = png(&[chunks.clone(), vec![iend]].concat());
    // The eXIf chunk claims 2 GiB.
    let at = 8 + 12 + 13;
    let mut long = src.clone();
    long[at..at + 4].copy_from_slice(&0x7FFF_FFFFu32.to_be_bytes());
    assert_eq!(scan(&long), Err(MetaError::Truncated("PNG chunk")));
    let mut over = src.clone();
    over[at..at + 4].copy_from_slice(&0xFFFF_FFFFu32.to_be_bytes());
    assert_eq!(scan(&over), Err(MetaError::Malformed("PNG chunk length")));
    // No IEND.
    let no_end = png(&chunks);
    assert_eq!(scan(&no_end), Err(MetaError::Truncated("PNG chunk")));
}

#[test]
fn m9_webp_absurd_lengths_are_errors() {
    let src = fixture("clean.webp");
    let mut riff = src.clone();
    riff[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(scan(&riff), Err(MetaError::Truncated("WebP RIFF")));
    let first = webp_chunks(&src)[0].1.start - 4;
    let mut chunk = src.clone();
    chunk[first..first + 4].copy_from_slice(&0x7FFF_FFF0u32.to_le_bytes());
    assert_eq!(scan(&chunk), Err(MetaError::Truncated("WebP chunk")));
}

#[test]
fn m9_heic_absurd_lengths_are_errors() {
    let src = fixture("clean.heic");
    // The meta box claims to run past the end.
    let mut meta = src.clone();
    meta[36..40].copy_from_slice(&0x7FFF_FFF0u32.to_be_bytes());
    assert_eq!(scan(&meta), Err(MetaError::Truncated("HEIF box")));
    // A largesize mdat of 2^63.
    let mut large = src[..487].to_vec();
    large.extend_from_slice(&1u32.to_be_bytes());
    large.extend_from_slice(b"mdat");
    large.extend_from_slice(&(1u64 << 63).to_be_bytes());
    large.extend_from_slice(&src[503..]);
    assert_eq!(scan(&large), Err(MetaError::Truncated("HEIF box")));
    // An iloc extent past the end of the file.
    let mut exif = HeifItem::exif(2, &[0; 8]);
    exif.claim_at = Some(u32::MAX - 4);
    let bad = heic(
        &[HeifItem::new(1, b"hvc1", vec![1; 9]), exif],
        1,
        None,
        None,
    );
    assert_eq!(scan(&bad), Err(MetaError::Truncated("HEIF item data")));
}

#[test]
fn d10_mutations_that_add_nothing_strip_to_the_same_bytes() {
    // A file with nothing to strip comes back byte-identical, whatever
    // else it holds (here: every clean control).
    for name in ["clean.jpg", "clean.png", "clean.webp", "clean.heic"] {
        let b = fixture(name);
        assert_eq!(strip(&b, ALL).expect("strip"), b);
        assert!(
            scan(&b)
                .expect("scan")
                .iter()
                .all(|f| f.kind != FindingKind::Trailer)
        );
    }
}
