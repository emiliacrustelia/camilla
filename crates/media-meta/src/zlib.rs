//! zlib streams in PNG text chunks and HEIC XMP items, inflated under caps
//! (04 M9 spirit): a small stream can't make the crate allocate or work
//! without bound.

use std::io::{Read, Write};

use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;

use crate::MetaError;

/// At most this many bytes inflated from one stream: 16 MiB.
const MAX_INFLATED: usize = 16 << 20;
/// At most this many bytes inflated in one call of `scan` or `strip`:
/// 64 MiB.
const MAX_TOTAL: usize = 64 << 20;

/// What is left to inflate in one call.
#[derive(Debug)]
pub(crate) struct Budget {
    left: usize,
}

impl Budget {
    pub(crate) fn new() -> Self {
        Budget { left: MAX_TOTAL }
    }

    /// Inflates a whole zlib stream. Data after the stream's end is
    /// ignored; a stream cut short is an error.
    pub(crate) fn inflate(&mut self, data: &[u8]) -> Result<Vec<u8>, MetaError> {
        let cap = MAX_INFLATED.min(self.left);
        let mut out = Vec::new();
        ZlibDecoder::new(data)
            .take(u64::try_from(cap).unwrap_or(u64::MAX).saturating_add(1))
            .read_to_end(&mut out)
            .map_err(|_| MetaError::Malformed("zlib stream"))?;
        if out.len() > cap {
            return Err(MetaError::Limit("inflated metadata"));
        }
        self.left -= out.len();
        Ok(out)
    }
}

/// Compresses `data` as a zlib stream.
pub(crate) fn deflate(data: &[u8]) -> Result<Vec<u8>, MetaError> {
    let mut e = ZlibEncoder::new(Vec::new(), Compression::default());
    e.write_all(data)
        .and_then(|()| e.finish())
        .map_err(|_| MetaError::Malformed("zlib stream"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn m9_inflate_roundtrip_truncation_and_caps() {
        let text = b"<x:xmpmeta/> ".repeat(100);
        let z = deflate(&text).expect("deflate");
        let mut budget = Budget::new();
        assert_eq!(budget.inflate(&z), Ok(text.clone()));
        assert_eq!(
            budget.inflate(&z[..z.len() / 2]),
            Err(MetaError::Malformed("zlib stream"))
        );
        assert_eq!(
            budget.inflate(b"not zlib"),
            Err(MetaError::Malformed("zlib stream"))
        );
        // A small bomb: 17 MiB of zeros.
        let bomb = deflate(&vec![0u8; MAX_INFLATED + (1 << 20)]).expect("deflate");
        assert!(bomb.len() < 100_000);
        assert_eq!(
            budget.inflate(&bomb),
            Err(MetaError::Limit("inflated metadata"))
        );
        // The per-call total, scaled down: what is left caps each stream.
        let mut budget = Budget {
            left: 2 * text.len() + 10,
        };
        assert_eq!(budget.inflate(&z), Ok(text.clone()));
        assert_eq!(budget.inflate(&z), Ok(text.clone()));
        assert_eq!(budget.left, 10);
        assert_eq!(
            budget.inflate(&z),
            Err(MetaError::Limit("inflated metadata"))
        );
    }
}
