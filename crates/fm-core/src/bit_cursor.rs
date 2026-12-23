//! Allocation-free cursor over an immutable, finite media payload.
//! Bit positions are absolute within the original slice, including in child windows.
//! This is not a streaming parser: reaching the window boundary never reads padding.
use crate::{ErrorKind, MediaError, Result};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BitOrder {
    /// Bit 7 is consumed first; the first bit becomes the most significant result bit.
    MsbFirst,
    /// Bit 0 is consumed first; the first bit becomes the least significant result bit.
    LsbFirst,
}

#[derive(Clone, Copy)]
pub struct BitCursor<'a> {
    bytes: &'a [u8],
    pos: usize,
    end: usize,
    order: BitOrder,
}

fn truncated() -> MediaError {
    MediaError::new(ErrorKind::InvalidData, "field exceeds bit window")
}

impl<'a> BitCursor<'a> {
    pub fn new(bytes: &'a [u8], order: BitOrder) -> Result<Self> {
        let end = bytes.len().checked_mul(8).ok_or_else(||
            MediaError::new(ErrorKind::Overflow, "payload bit length exceeds usize"))?;
        Ok(Self { bytes, pos: 0, end, order })
    }
    pub fn position_bits(&self) -> usize { self.pos }
    pub fn remaining_bits(&self) -> usize { self.end - self.pos }

    fn advanced(&self, n: usize) -> Result<usize> {
        if n > self.remaining_bits() { return Err(truncated()); }
        Ok(self.pos + n) // bounded above by self.end
    }

    /// Does not advance on success or error. Reading zero bits yields zero.
    pub fn peek_bits(&self, width: u8) -> Result<u64> {
        if width > 64 {
            return Err(MediaError::new(ErrorKind::InvalidData, "bit field wider than u64"));
        }
        let end = self.advanced(usize::from(width))?;
        let mut v = 0u64;
        for i in self.pos..end {
            let b = self.bytes[i / 8];
            match self.order {
                BitOrder::MsbFirst => v = (v << 1) | u64::from((b >> (7 - i % 8)) & 1),
                BitOrder::LsbFirst => v |= u64::from((b >> (i % 8)) & 1) << (i - self.pos),
            }
        }
        Ok(v)
    }
    pub fn read_bits(&mut self, width: u8) -> Result<u64> {
        let v = self.peek_bits(width)?;
        self.pos += usize::from(width);
        Ok(v)
    }
    pub fn skip_bits(&mut self, count: usize) -> Result<()> {
        self.pos = self.advanced(count)?;
        Ok(())
    }
    /// Reserve exactly count bits in the parent. Failed reservation consumes nothing.
    /// The child keeps physical byte alignment and cannot consume later parent data.
    pub fn take_window(&mut self, count: usize) -> Result<Self> {
        let end = self.advanced(count)?;
        let child = Self { end, ..*self };
        self.pos = end;
        Ok(child)
    }
    /// Consume raw bytes without copying. Unaligned positions are errors, never rounded.
    pub fn take_bytes(&mut self, count: usize) -> Result<&'a [u8]> {
        if self.pos % 8 != 0 {
            return Err(MediaError::new(ErrorKind::InvalidState, "bit cursor is not byte aligned"));
        }
        if count > self.remaining_bits() / 8 { return Err(truncated()); }
        let start = self.pos / 8;
        self.pos += count * 8;
        Ok(&self.bytes[start..start + count])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn crossing_byte_boundaries_in_both_orders() {
        let data = [0x93, 0x6a];
        for (order, a, b) in [(BitOrder::MsbFirst, 4, 0x136),
                               (BitOrder::LsbFirst, 3, 0x152)] {
            let mut r = BitCursor::new(&data, order).unwrap();
            assert_eq!(r.read_bits(3).unwrap(), a);
            assert_eq!(r.peek_bits(9).unwrap(), b);
            assert_eq!(r.position_bits(), 3);
            assert_eq!(r.read_bits(9).unwrap(), b);
            assert_eq!(r.remaining_bits(), 4);
        }
    }

    #[test]
    fn bounded_windows_never_consume_parent_padding() {
        let mut r = BitCursor::new(&[0xff, 0xff], BitOrder::MsbFirst).unwrap();
        r.skip_bits(3).unwrap();
        let mut w = r.take_window(8).unwrap();
        assert_eq!(r.position_bits(), 11);
        assert!(w.take_bytes(1).is_err());
        assert_eq!(w.position_bits(), 3);
        w.skip_bits(5).unwrap();
        assert!(w.take_bytes(1).is_err());
        assert!(w.take_window(usize::MAX).is_err());
        assert_eq!(w.read_bits(3).unwrap(), 7);
        assert!(w.read_bits(1).is_err());
        assert_eq!(r.remaining_bits(), 5);
    }

    #[test]
    fn raw_views_are_zero_copy_and_failure_is_atomic() {
        let bytes = [0, 9, 3];
        let mut r = BitCursor::new(&bytes, BitOrder::LsbFirst).unwrap();
        r.skip_bits(8).unwrap();
        assert!(r.take_bytes(usize::MAX).is_err());
        assert!(r.skip_bits(usize::MAX).is_err());
        let view = r.take_bytes(2).unwrap();
        assert_eq!(view, &bytes[1..]);
        assert_eq!(view.as_ptr(), bytes[1..].as_ptr());
        assert!(r.take_bytes(0).unwrap().is_empty());
        assert_eq!(r.read_bits(0).unwrap(), 0);
    }

    #[test]
    fn full_width_unaligned_and_invalid_width() {
        for order in [BitOrder::MsbFirst, BitOrder::LsbFirst] {
            let mut r = BitCursor::new(&[0xff; 9], order).unwrap();
            r.skip_bits(1).unwrap();
            assert!(r.read_bits(65).is_err());
            assert_eq!(r.position_bits(), 1);
            assert_eq!(r.read_bits(64).unwrap(), u64::MAX);
            assert_eq!(r.remaining_bits(), 7);
        }
    }
}
