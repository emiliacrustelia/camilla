//! WebP (RIFF) chunk reader and rewriter (S12). Metadata lives in the
//! `EXIF` and `XMP ` chunks of the extended format; their presence is
//! flagged in `VP8X`.

use std::ops::Range;

use crate::{Approach, Edit, Error, Finding, Kind, Orientation, Policy, Result, tiff};

const FLAG_XMP: u8 = 0x04;
const FLAG_EXIF: u8 = 0x08;

#[derive(Debug, Clone)]
pub struct Chunk {
    pub id: [u8; 4],
    pub start: usize,
    pub data: Range<usize>,
    /// End including the pad byte.
    pub end: usize,
}

/// Returns the chunks and the end of the RIFF data.
pub fn parse(b: &[u8]) -> Result<(Vec<Chunk>, usize)> {
    if b.len() < 12 || &b[0..4] != b"RIFF" || &b[8..12] != b"WEBP" {
        return Err(Error("WebP: bad header".into()));
    }
    let riff_len = u32::from_le_bytes([b[4], b[5], b[6], b[7]]) as usize;
    let riff_end = 8usize
        .checked_add(riff_len)
        .filter(|&e| e <= b.len())
        .ok_or(Error("WebP: RIFF size past end of file".into()))?;
    let mut chunks = Vec::new();
    let mut p = 12;
    while p < riff_end {
        let h = b
            .get(p..p + 8)
            .ok_or(Error("WebP: truncated chunk header".into()))?;
        let id = [h[0], h[1], h[2], h[3]];
        let len = u32::from_le_bytes([h[4], h[5], h[6], h[7]]) as usize;
        let data = p + 8
            ..(p + 8)
                .checked_add(len)
                .ok_or(Error("WebP: overflow".into()))?;
        if data.end > riff_end {
            return Err(Error("WebP: chunk past RIFF end".into()));
        }
        let end = (data.end + (len & 1)).min(riff_end);
        chunks.push(Chunk {
            id,
            start: p,
            data,
            end,
        });
        p = end;
    }
    Ok((chunks, riff_end))
}

pub fn detect(b: &[u8]) -> Result<Vec<Finding>> {
    let (chunks, end) = parse(b)?;
    let mut out = Vec::new();
    for c in &chunks {
        let d = &b[c.data.clone()];
        match &c.id {
            b"EXIF" => out.extend(crate::scan_exif_payload(d, "WebP EXIF")),
            b"XMP " => out.extend(crate::scan_xmp_payload(d, "WebP XMP")),
            _ => {}
        }
    }
    if end < b.len() {
        out.push(Finding {
            kind: Kind::Trailer,
            field: format!("{} bytes after RIFF", b.len() - end),
            container: "WebP trailer".into(),
        });
    }
    Ok(out)
}

pub fn orientation(b: &[u8]) -> Result<Orientation> {
    let (chunks, _) = parse(b)?;
    let exif = chunks
        .iter()
        .find(|c| &c.id == b"EXIF")
        .and_then(|c| crate::exif_payload_orientation(&b[c.data.clone()]));
    Ok(Orientation {
        exif,
        ..Orientation::default()
    })
}

/// The image bitstream chunks (`VP8 `, `VP8L`, `ALPH`, `ANMF`), in order.
pub fn bitstream(b: &[u8]) -> Result<Vec<u8>> {
    let (chunks, _) = parse(b)?;
    let mut v = Vec::new();
    for c in chunks
        .iter()
        .filter(|c| matches!(&c.id, b"VP8 " | b"VP8L" | b"ALPH" | b"ANMF"))
    {
        v.extend_from_slice(&c.id);
        v.extend_from_slice(&b[c.data.clone()]);
    }
    Ok(v)
}

fn push_chunk(out: &mut Vec<u8>, id: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(id);
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(data);
    if data.len() % 2 == 1 {
        out.push(0);
    }
}

pub fn strip(b: &[u8], approach: Approach, policy: &Policy) -> Result<Vec<u8>> {
    let (chunks, end) = parse(b)?;
    let mut plan: Vec<Option<Vec<u8>>> = chunks
        .iter()
        .map(|c| Some(b[c.data.clone()].to_vec()))
        .collect();
    let mut has_exif = false;
    let mut has_xmp = false;
    for (i, c) in chunks.iter().enumerate() {
        let d = &b[c.data.clone()];
        let edit = match (&c.id, approach) {
            (b"EXIF", Approach::Scrub) => crate::scrub_exif_payload(d, policy),
            (b"XMP ", Approach::Scrub) => crate::scrub_xmp_payload(d, policy),
            (b"EXIF", Approach::Replace) => match crate::exif_payload_orientation(d) {
                Some(o) => {
                    Edit::Replace(tiff::minimal_exif(o, crate::exif_payload_little_endian(d)))
                }
                None => Edit::Remove,
            },
            (b"XMP ", Approach::Replace) => Edit::Remove,
            _ => Edit::Keep,
        };
        match edit {
            Edit::Keep => {}
            Edit::Replace(v) => plan[i] = Some(v),
            Edit::Remove => plan[i] = None,
        }
        if plan[i].is_some() {
            has_exif |= &c.id == b"EXIF";
            has_xmp |= &c.id == b"XMP ";
        }
    }

    let mut body = Vec::with_capacity(b.len());
    body.extend_from_slice(b"WEBP");
    for (c, p) in chunks.iter().zip(plan) {
        match p {
            None => {}
            Some(p) if p == b[c.data.clone()] => {
                if &c.id == b"VP8X" && !p.is_empty() {
                    // Keep the flags in step with the chunks that remain.
                    let mut v = p.clone();
                    v[0] &= !(FLAG_EXIF | FLAG_XMP);
                    if has_exif {
                        v[0] |= FLAG_EXIF;
                    }
                    if has_xmp {
                        v[0] |= FLAG_XMP;
                    }
                    if v == p {
                        body.extend_from_slice(&b[c.start..c.end]);
                    } else {
                        push_chunk(&mut body, &c.id, &v);
                    }
                } else {
                    body.extend_from_slice(&b[c.start..c.end]);
                }
            }
            Some(p) => push_chunk(&mut body, &c.id, &p),
        }
    }
    let mut out = Vec::with_capacity(body.len() + 8 + b.len() - end);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend(body);
    out.extend_from_slice(&b[end..]);
    Ok(out)
}

/// Replaces the TIFF part of the EXIF chunk with `f(tiff)`, for the crate
/// comparison (kamadak-exif rebuild).
pub fn map_exif(b: &[u8], f: &dyn Fn(&[u8]) -> Option<Vec<u8>>) -> Result<Vec<u8>> {
    let (chunks, end) = parse(b)?;
    let mut body = b"WEBP".to_vec();
    for c in &chunks {
        let d = &b[c.data.clone()];
        if &c.id == b"EXIF" {
            let ts = crate::exif_tiff_start(d);
            if let Some(t) = f(&d[ts..]) {
                let mut p = d[..ts].to_vec();
                p.extend(t);
                push_chunk(&mut body, b"EXIF", &p);
                continue;
            }
        }
        body.extend_from_slice(&b[c.start..c.end]);
    }
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend(body);
    out.extend_from_slice(&b[end..]);
    Ok(out)
}

pub fn chunk_kinds(b: &[u8]) -> Result<Vec<String>> {
    let (chunks, _) = parse(b)?;
    Ok(chunks
        .iter()
        .map(|c| {
            let flags = if &c.id == b"VP8X" {
                format!(" flags=0x{:02X}", b.get(c.data.start).copied().unwrap_or(0))
            } else {
                String::new()
            };
            format!(
                "{}{} ({} bytes)",
                String::from_utf8_lossy(&c.id),
                flags,
                c.data.len()
            )
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn s12_webp_rejects_garbage_without_panicking() {
        assert!(parse(b"RIFF\xff\xff\xff\x7fWEBP").is_err());
        assert!(parse(b"RIFF\x10\x00\x00\x00WEBPEXIF\xff\xff\x00\x00").is_err());
    }
}
