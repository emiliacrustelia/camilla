//! Synthetic inputs for what no S12 fixture has: a MakerNote, a JPEG
//! trailer and an MPF index, metadata between scans, Extended XMP (DEC-19,
//! D10, 04 M12(b), S12 follow-ups).
#![allow(clippy::expect_used)]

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

/// An ImageMagick raw profile text.
fn raw_profile(name: &str, payload: &[u8]) -> Vec<u8> {
    let mut s = format!("\n{name}\n{:8}\n", payload.len());
    for line in payload.chunks(36) {
        for x in line {
            s.push_str(&format!("{x:02x}"));
        }
        s.push('\n');
    }
    s.into_bytes()
}

fn text_chunk(typ: &[u8; 4], keyword: &str, body: &[u8]) -> ([u8; 4], Vec<u8>) {
    let mut d = keyword.as_bytes().to_vec();
    d.push(0);
    match typ {
        b"zTXt" => d.push(0),
        // Compressed, method 0, no language, no translated keyword.
        b"iTXt" => d.extend_from_slice(&[1, 0, 0, 0]),
        _ => {}
    }
    d.extend_from_slice(body);
    (*typ, d)
}

/// The clean fixture with compressed text chunks after IDAT: XMP in iTXt, a
/// raw EXIF profile in zTXt, and an Author tEXt.
fn png_with_late_text() -> Vec<u8> {
    let mut chunks = png_chunks(&fixture("clean.png"));
    let iend = chunks.pop().expect("IEND");
    let xmp = xmp_packet(&[
        (NS_EXIF, "exif", "GPSLongitude", "30,0.0W"),
        (NS_PHOTOSHOP, "photoshop", "City", "Testville"),
        (NS_DC, "dc", "creator", "Test Artist"),
    ]);
    let exif = [
        b"Exif\0\0".as_slice(),
        &tiff(
            false,
            vec![],
            vec![ascii(0xA431, "SN-TEST-0001")],
            vec![ascii(0x0001, "N")],
        ),
    ]
    .concat();
    chunks.push(text_chunk(b"iTXt", "XML:com.adobe.xmp", &zlib_stored(&xmp)));
    chunks.push(text_chunk(
        b"zTXt",
        "Raw profile type exif",
        &zlib_stored(&raw_profile("exif", &exif)),
    ));
    chunks.push(text_chunk(b"tEXt", "Author", b"Test Artist"));
    chunks.push(iend);
    png(&chunks)
}

#[test]
fn m12b_png_compressed_text_after_idat_is_found_and_stripped() {
    let src = png_with_late_text();
    let found = scan(&src).expect("scan");
    let kinds: Vec<(FindingKind, &str)> = found
        .iter()
        .map(|f| (f.kind, f.container.as_str()))
        .collect();
    for want in [
        (FindingKind::Location, "iTXt XMP"),
        (FindingKind::AuthorCredit, "iTXt XMP"),
        (FindingKind::Location, "zTXt Raw profile type exif"),
        (FindingKind::Serial, "zTXt Raw profile type exif"),
        (FindingKind::AuthorCredit, "tEXt"),
    ] {
        assert!(kinds.contains(&want), "{want:?} in {kinds:?}");
    }

    let out = strip(&src, StripOptions::default()).expect("strip");
    let left = scan(&out).expect("rescan");
    assert!(
        left.iter().all(|f| f.kind == FindingKind::AuthorCredit),
        "{left:?}"
    );
    assert_eq!(left.len(), 2);
    // Every CRC is right (png_chunks checks), IDAT is untouched, and the
    // edited chunks were compressed again.
    assert_eq!(png_data(&out, b"IDAT"), png_data(&src, b"IDAT"));
    assert_eq!(png_data(&out, b"eXIf"), png_data(&src, b"eXIf"));
    assert!(!contains(&out, b"Testville") && !contains(&out, b"SN-TEST-0001"));
    assert_eq!(orientation(&out), orientation(&src));

    let all = strip(
        &src,
        StripOptions {
            author_credit: true,
        },
    )
    .expect("strip");
    assert!(scan(&all).expect("rescan").is_empty());
    assert!(png_data(&all, b"tEXt").is_empty(), "Author chunk dropped");
}

#[test]
fn m9_png_compressed_text_is_capped_and_checked() {
    let mut chunks = png_chunks(&fixture("clean.png"));
    let iend = chunks.pop().expect("IEND");
    // A truncated stream, then an unknown compression method.
    let z = zlib_stored(&xmp_packet(&[(NS_EXIF, "exif", "GPSLatitude", "1")]));
    let cut = text_chunk(b"iTXt", "XML:com.adobe.xmp", &z[..z.len() - 6]);
    let bad = png(&[chunks.clone(), vec![cut, iend.clone()]].concat());
    assert_eq!(
        scan(&bad),
        Err(media_meta::MetaError::Malformed("zlib stream"))
    );
    let (typ, mut d) = text_chunk(b"zTXt", "Raw profile type exif", &z);
    d[22] = 9;
    let bad = png(&[chunks.clone(), vec![(typ, d), iend.clone()]].concat());
    assert_eq!(
        scan(&bad),
        Err(media_meta::MetaError::Unsupported(
            "PNG text compression method"
        ))
    );
    // A raw profile that claims more than it holds.
    let lie = text_chunk(b"tEXt", "Raw profile type exif", b"\nexif\n  999\n00");
    let bad = png(&[chunks, vec![lie, iend]].concat());
    assert_eq!(
        strip(&bad, StripOptions::default()),
        Err(media_meta::MetaError::Truncated("PNG raw profile"))
    );
}
