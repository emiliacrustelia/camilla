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

/// A forward reader over one structure. A short read is
/// [`MetaError::Truncated`] naming the structure.
#[derive(Debug)]
pub(crate) struct Cursor<'a> {
    b: &'a [u8],
    pos: usize,
    what: &'static str,
}

impl<'a> Cursor<'a> {
    pub(crate) fn new(b: &'a [u8], what: &'static str) -> Self {
        Cursor { b, pos: 0, what }
    }

    /// Bytes left to read.
    pub(crate) fn remaining(&self) -> usize {
        self.b.len().saturating_sub(self.pos)
    }

    /// The next `n` bytes.
    pub(crate) fn take(&mut self, n: usize) -> Result<&'a [u8], MetaError> {
        let end = self
            .pos
            .checked_add(n)
            .ok_or(MetaError::Malformed(self.what))?;
        let s = self
            .b
            .get(self.pos..end)
            .ok_or(MetaError::Truncated(self.what))?;
        self.pos = end;
        Ok(s)
    }

    pub(crate) fn skip(&mut self, n: usize) -> Result<(), MetaError> {
        self.take(n).map(|_| ())
    }

    pub(crate) fn u8(&mut self) -> Result<u8, MetaError> {
        Ok(self.take(1)?[0])
    }

    pub(crate) fn be_u16(&mut self) -> Result<u16, MetaError> {
        Ok(u16::from_be_bytes([self.u8()?, self.u8()?]))
    }

    pub(crate) fn be_u32(&mut self) -> Result<u32, MetaError> {
        let s = self.take(4)?;
        Ok(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
    }

    /// A big-endian unsigned integer of `n` bytes, `n` at most 8.
    pub(crate) fn be_uint(&mut self, n: usize) -> Result<u64, MetaError> {
        if n > 8 {
            return Err(MetaError::Malformed(self.what));
        }
        Ok(self
            .take(n)?
            .iter()
            .fold(0u64, |acc, &x| (acc << 8) | u64::from(x)))
    }

    /// A NUL-terminated string, without the NUL. A string that runs to the
    /// end of the structure is taken whole, as HEIF readers do.
    pub(crate) fn cstr(&mut self) -> &'a [u8] {
        let rest = self.b.get(self.pos..).unwrap_or_default();
        match rest.iter().position(|&x| x == 0) {
            Some(n) => {
                self.pos += n + 1;
                &rest[..n]
            }
            None => {
                self.pos = self.b.len();
                rest
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn m9_reads_past_the_end_are_none() {
        assert_eq!(be_u16_at(&[1, 2], 0), Some(0x0102));
        assert_eq!(be_u16_at(&[1, 2], 1), None);
        assert_eq!(le_u32_at(&[1, 0, 0, 0], 0), Some(1));
        assert_eq!(be_u32_at(&[0; 4], usize::MAX), None);
        assert_eq!(to_usize(7u32, "t"), Ok(7));
    }

    #[test]
    fn m9_cursor_short_reads_are_errors() {
        let mut c = Cursor::new(&[1, 2, 3], "t");
        assert_eq!(c.be_u16(), Ok(0x0102));
        assert_eq!(c.be_u32(), Err(MetaError::Truncated("t")));
        assert_eq!(c.take(usize::MAX), Err(MetaError::Malformed("t")));
        assert_eq!(c.be_uint(9), Err(MetaError::Malformed("t")));
        assert_eq!(be_u32_at(&[0; 4], usize::MAX), None);
        assert_eq!(c.cstr(), &[3]);
        assert_eq!(c.remaining(), 0);
    }
}
