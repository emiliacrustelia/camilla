//! Synthetic inputs for what no S12 fixture has: a MakerNote, a JPEG
//! trailer and an MPF index, metadata between scans, Extended XMP (DEC-19,
//! D10, 04 M12(b), S12 follow-ups).

mod common;

use common::*;
use media_meta::{FindingKind, StripOptions, orientation, scan, strip};

/// EXIF with Orientation 6, Make, Artist, a MakerNote holding a fake
/// serial, a body serial and a GPS position.
fn camera_tiff(le: bool) -> Vec<u8> {
    tiff(
        le,
        vec![
            ascii(0x010F, "TestMake"),
            short(0x0112, 6, le),
            ascii(0x013B, "Test Artist"),
        ],
        vec![
            undefined(0x927C, b"Nikon\0\x02\x10\0\0MKN-SERIAL-77"),
            ascii(0xA431, "SN-TEST-0001"),
        ],
        vec![
            ascii(0x0001, "N"),
            rationals(0x0002, &[(0, 1), (30, 1), (0, 1)], le),
        ],
    )
}

#[test]
fn dec19_makernote_found_and_always_stripped() {
    for le in [false, true] {
        let src = jpeg(&[app1_exif(&camera_tiff(le))], &[]);
        let found = scan(&src).expect("scan");
        assert_eq!(of_kind(&found, FindingKind::MakerNote).len(), 1);
        assert_eq!(found.iter().filter(|f| is_gps(f)).count(), 2);

        let out = strip(&src, StripOptions::default()).expect("strip");
        let left = scan(&out).expect("rescan");
        assert!(of_kind(&left, FindingKind::MakerNote).is_empty());
        assert!(!contains(&out, b"MKN-SERIAL-77"));
        assert!(!contains(&out, b"SN-TEST-0001"));
        // Same length, same coded data, same orientation; author credit and
        // Make are kept.
        assert_eq!(out.len(), src.len());
        assert_eq!(jpeg_coded(&out), jpeg_coded(&src));
        assert_eq!(orientation(&out).expect("o").exif, Some(6));
        assert_eq!(of_kind(&left, FindingKind::AuthorCredit).len(), 1);
        assert!(contains(&out, b"TestMake"));
        assert_eq!(left.len(), 1);
    }
}

#[test]
fn d10_author_credit_kept_by_default_and_removed_when_ticked() {
    let src = jpeg(&[app1_exif(&camera_tiff(false))], &[]);
    let kept = strip(&src, StripOptions::default()).expect("strip");
    assert!(contains(&kept, b"Test Artist"));
    let gone = strip(
        &src,
        StripOptions {
            author_credit: true,
        },
    )
    .expect("strip");
    assert!(!contains(&gone, b"Test Artist"));
    assert!(scan(&gone).expect("rescan").is_empty());
    assert_eq!(orientation(&gone).expect("o").exif, Some(6));
}

#[test]
fn dec19_jpeg_trailer_found_and_stripped_with_its_mpf_index() {
    // A second image after EOI, with its own EXIF GPS, as MPF and
    // motion-photo files have; and the MPF index in APP2.
    let second = jpeg(
        &[app1_exif(&tiff(
            false,
            vec![],
            vec![],
            vec![ascii(0x0001, "S")],
        ))],
        &[],
    );
    let mpf = segment(0xE2, b"MPF\0MM\0\x2a\0\0\0\x08\0\0\0\0\0\0");
    let icc = segment(0xE2, b"ICC_PROFILE\0\x01\x01fake");
    let src = jpeg(&[mpf, icc.clone()], &second);
    let found = scan(&src).expect("scan");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].kind, FindingKind::Trailer);
    assert_eq!(found[0].field, "Trailer");

    let out = strip(&src, StripOptions::default()).expect("strip");
    assert_eq!(out, jpeg(&[icc], &[]));
    assert!(scan(&out).expect("rescan").is_empty());
}

#[test]
fn dec19_zero_padding_after_eoi_is_not_a_finding() {
    let src = jpeg(&[], &[0; 64]);
    assert!(scan(&src).expect("scan").is_empty());
    assert_eq!(strip(&src, StripOptions::default()).expect("strip"), src);
}

#[test]
fn m12b_jpeg_exif_between_scans_is_found_and_stripped() {
    // An APP1 Exif segment after the first scan, before a second one.
    let exif = app1_exif(&tiff(false, vec![], vec![], vec![ascii(0x0001, "N")]));
    let mut src = vec![0xFF, 0xD8];
    src.extend_from_slice(&JPEG_SCAN[..JPEG_SCAN.len() - 2]);
    src.extend_from_slice(&exif);
    src.extend_from_slice(JPEG_SCAN);
    assert_eq!(scan(&src).expect("scan").len(), 1);
    let out = strip(&src, StripOptions::default()).expect("strip");
    assert_eq!(out.len(), src.len());
    assert!(scan(&out).expect("rescan").is_empty());
    // Only the Exif segment's payload changed.
    let at = 2 + JPEG_SCAN.len() - 2;
    assert_eq!(out[..at + 10], src[..at + 10]);
    assert_eq!(out[at + exif.len()..], src[at + exif.len()..]);
}

#[test]
fn dec19_extended_xmp_found_and_blanked_at_the_same_length() {
    let guid = *b"0123456789ABCDEF0123456789ABCDEF";
    let mut main = XMP_SIG.to_vec();
    main.extend(xmp_packet(&[
        (
            NS_XMP_NOTE,
            "xmpNote",
            "HasExtendedXMP",
            "0123456789ABCDEF0123456789ABCDEF",
        ),
        (NS_DC, "dc", "format", "image/jpeg"),
    ]));
    let ext = xmp_packet(&[
        (NS_EXIF, "exif", "GPSLatitude", "0,30.0N"),
        (NS_AUX, "aux", "SerialNumber", "SN-TEST-0001"),
        (NS_GCAMERA, "GCamera", "MicroVideo", "1"),
    ]);
    // Two chunks, the second one first in the file.
    let cut = ext.len() / 2;
    let src = jpeg(
        &[
            segment(0xE1, &main),
            ext_xmp_chunk(&guid, ext.len(), cut, &ext[cut..]),
            ext_xmp_chunk(&guid, ext.len(), 0, &ext[..cut]),
        ],
        &[],
    );
    let found = scan(&src).expect("scan");
    assert_eq!(found.len(), 2);
    assert!(found.iter().all(|f| f.container == "APP1 Extended XMP"));

    let out = strip(&src, StripOptions::default()).expect("strip");
    assert_eq!(out.len(), src.len());
    assert!(scan(&out).expect("rescan").is_empty());
    assert!(!contains(&out, b"0,30.0N") && !contains(&out, b"SN-TEST-0001"));
    assert!(contains(&out, b"GCamera:MicroVideo"));
    // The main packet and the chunk headers are unchanged.
    let (a, b) = (jpeg_segments(&src), jpeg_segments(&out));
    assert_eq!(a[0], b[0]);
    for i in [1, 2] {
        assert_eq!(
            a[i].1[..EXT_XMP_SIG.len() + 40],
            b[i].1[..EXT_XMP_SIG.len() + 40]
        );
    }
}
