//! WebP: the `EXIF` and `XMP ` chunks of the extended format (S12, DEC-19,
//! 04 M12(b)).
//!
//! Both are edited in place at the same length, so no chunk size, RIFF size
//! or `VP8X` flag changes, and `VP8`, `VP8L`, `ALPH` and animation frames
//! are copied byte for byte. Data after the RIFF end is copied as is.

use std::ops::Range;

use crate::bytes::{le_u32_at, to_usize};
use crate::{Finding, MetaError, Orientation, StripOptions, tiff, xmp};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Exif,
    Xmp,
    Other,
}

/// At most this many chunks, far above a real file's (04 M9).
const MAX_CHUNKS: usize = 1 << 20;

/// The chunks inside the RIFF, as (kind, data range).
fn chunks(b: &[u8]) -> Result<Vec<(Kind, Range<usize>)>, MetaError> {
    if b.len() < 12 {
        return Err(MetaError::Truncated("WebP header"));
    }
    if &b[0..4] != b"RIFF" || &b[8..12] != b"WEBP" {
        return Err(MetaError::Malformed("WebP header"));
    }
    let riff = to_usize(
        le_u32_at(b, 4).ok_or(MetaError::Truncated("WebP header"))?,
        "WebP RIFF size",
    )?;
    let end = riff
        .checked_add(8)
        .filter(|&e| e <= b.len())
        .ok_or(MetaError::Truncated("WebP RIFF"))?;
    if riff < 4 {
        return Err(MetaError::Malformed("WebP RIFF size"));
    }
    let mut out = Vec::new();
    let mut p = 12;
    while p < end {
        if out.len() >= MAX_CHUNKS {
            return Err(MetaError::Malformed("WebP chunk count"));
        }
        let fourcc = b.get(p..p + 4).ok_or(MetaError::Truncated("WebP chunk"))?;
        let size = le_u32_at(b, p + 4).ok_or(MetaError::Truncated("WebP chunk"))?;
        let size = to_usize(size, "WebP chunk size")?;
        let data = p + 8
            ..(p + 8)
                .checked_add(size)
                .filter(|&e| e <= end)
                .ok_or(MetaError::Truncated("WebP chunk"))?;
        let kind = match fourcc {
            b"EXIF" => Kind::Exif,
            b"XMP " => Kind::Xmp,
            _ => Kind::Other,
        };
        // Chunks are padded to an even size; the RIFF size is even too.
        p = data.end + size % 2;
        out.push((kind, data));
    }
    Ok(out)
}

pub(crate) fn scan(b: &[u8], out: &mut Vec<Finding>) -> Result<(), MetaError> {
    for (kind, r) in chunks(b)? {
        let d = &b[r];
        match kind {
            Kind::Exif => tiff::scan(&d[tiff::marker_len(d)..], "EXIF chunk", out)?,
            Kind::Xmp => xmp::scan(d, "XMP chunk", out)?,
            Kind::Other => {}
        }
    }
    Ok(())
}

/// The first `EXIF` chunk's orientation.
pub(crate) fn orientation(b: &[u8]) -> Result<Orientation, MetaError> {
    let Some((_, r)) = chunks(b)?.into_iter().find(|(k, _)| *k == Kind::Exif) else {
        return Ok(Orientation::default());
    };
    let d = &b[r];
    Ok(Orientation {
        exif: tiff::orientation(&d[tiff::marker_len(d)..])?,
        ..Orientation::default()
    })
}

pub(crate) fn strip(b: &[u8], opts: StripOptions) -> Result<Vec<u8>, MetaError> {
    let mut out = b.to_vec();
    for (kind, r) in chunks(b)? {
        let d = &b[r.clone()];
        let (at, new) = match kind {
            Kind::Exif => {
                let n = tiff::marker_len(d);
                (r.start + n, tiff::scrub(&d[n..], opts)?)
            }
            Kind::Xmp => (r.start, xmp::scrub(d, opts)?),
            Kind::Other => continue,
        };
        if let Some(new) = new {
            let dst = out
                .get_mut(at..at + new.len())
                .filter(|_| at + new.len() == r.end)
                .ok_or(MetaError::StripCheck("WebP payload length"))?;
            dst.copy_from_slice(&new);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn riff(chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
        let mut body = b"WEBP".to_vec();
        for (fourcc, data) in chunks {
            body.extend_from_slice(*fourcc);
            body.extend_from_slice(&(data.len() as u32).to_le_bytes());
            body.extend_from_slice(data);
            if data.len() % 2 == 1 {
                body.push(0);
            }
        }
        let mut b = b"RIFF".to_vec();
        b.extend_from_slice(&(body.len() as u32).to_le_bytes());
        b.extend(body);
        b
    }

    /// 04 M9 (phase 13 security review): more empty chunks than the cap
    /// are refused.
    #[test]
    fn m9_webp_chunk_count_is_capped() {
        let empty: Vec<(&[u8; 4], &[u8])> = vec![(b"JUNK", &[]); MAX_CHUNKS + 1];
        assert_eq!(
            chunks(&riff(&empty)).err(),
            Some(MetaError::Malformed("WebP chunk count"))
        );
    }

    #[test]
    fn d10_webp_chunks_are_walked_with_padding() {
        let b = riff(&[
            (b"VP8L", &[1, 2, 3]),
            (b"EXIF", &[4; 5]),
            (b"XMP ", b"<x/>"),
        ]);
        let c = chunks(&b).expect("parse");
        let kinds: Vec<Kind> = c.iter().map(|(k, _)| *k).collect();
        assert_eq!(kinds, vec![Kind::Other, Kind::Exif, Kind::Xmp]);
        assert_eq!(c[1].1, 32..37);
        // Data after the RIFF end is not a chunk.
        let mut tail = b.clone();
        tail.extend_from_slice(b"EXIF\x04\0\0\0abcd");
        assert_eq!(chunks(&tail).expect("parse").len(), 3);
    }

    #[test]
    fn m9_webp_garbage_is_an_error() {
        assert_eq!(
            chunks(b"RIFF").err(),
            Some(MetaError::Truncated("WebP header"))
        );
        assert_eq!(
            chunks(b"RIFF\x04\0\0\0WEBQ").err(),
            Some(MetaError::Malformed("WebP header"))
        );
        assert_eq!(
            chunks(b"RIFF\xff\xff\xff\xffWEBP").err(),
            Some(MetaError::Truncated("WebP RIFF"))
        );
        assert_eq!(
            chunks(b"RIFF\x02\0\0\0WEBP").err(),
            Some(MetaError::Malformed("WebP RIFF size"))
        );
        assert_eq!(
            chunks(b"RIFF\x0c\0\0\0WEBPEXIF\xff\0\0\0").err(),
            Some(MetaError::Truncated("WebP chunk"))
        );
        assert_eq!(
            chunks(b"RIFF\x08\0\0\0WEBPEXIF").err(),
            Some(MetaError::Truncated("WebP chunk"))
        );
    }
}
