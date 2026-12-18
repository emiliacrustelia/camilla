//! Bounds-checked reads (04 M9 spirit): every read of a length or offset
//! taken from the file is checked against the buffer, so malformed input is
//! an error, never a panic.

use crate::MetaError;

/// Reads `N` bytes at `at`, or `None` past the end.
pub(crate) fn array_at<const N: usize>(b: &[u8], at: usize) -> Option<[u8; N]> {
    b.get(at..at.checked_add(N)?)?.try_into().ok()
}

/// A big-endian `u16` at `at`.
pub(crate) fn be_u16_at(b: &[u8], at: usize) -> Option<u16> {
    array_at(b, at).map(u16::from_be_bytes)
}

/// A big-endian `u32` at `at`.
pub(crate) fn be_u32_at(b: &[u8], at: usize) -> Option<u32> {
    array_at(b, at).map(u32::from_be_bytes)
}

/// A little-endian `u32` at `at`.
pub(crate) fn le_u32_at(b: &[u8], at: usize) -> Option<u32> {
    array_at(b, at).map(u32::from_le_bytes)
}

/// Converts a length or offset read from the file. On 64-bit targets this
/// never fails; on smaller ones a value that does not fit is out of range
/// for any buffer anyway.
pub(crate) fn to_usize(v: impl TryInto<usize>, what: &'static str) -> Result<usize, MetaError> {
    v.try_into().map_err(|_| MetaError::Malformed(what))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn m9_reads_past_the_end_are_none() {
        assert_eq!(be_u16_at(&[1, 2], 0), Some(0x0102));
        assert_eq!(be_u16_at(&[1, 2], 1), None);
        assert_eq!(be_u32_at(&[0; 4], usize::MAX), None);
        assert_eq!(to_usize(7u32, "t"), Ok(7));
    }
}
