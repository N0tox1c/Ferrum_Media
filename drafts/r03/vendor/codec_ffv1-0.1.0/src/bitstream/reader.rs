use crate::error::{Error, Result};

#[derive(Debug, Clone)]
pub(crate) struct BitReader<'a> {
    data: &'a [u8],
    bit_pos: usize,
}

impl<'a> BitReader<'a> {
    pub(crate) fn new(data: &'a [u8]) -> Self {
        BitReader { data, bit_pos: 0 }
    }

    #[inline]
    pub(crate) fn len_bits(&self) -> usize {
        self.data.len() * 8
    }

    #[inline]
    pub(crate) fn position_bits(&self) -> usize {
        self.bit_pos
    }

    #[inline]
    pub(crate) fn remaining_bits(&self) -> usize {
        self.len_bits().saturating_sub(self.bit_pos)
    }

    #[cfg(test)]
    #[inline]
    pub(crate) fn byte_aligned(&self) -> bool {
        self.bit_pos.is_multiple_of(8)
    }

    #[inline]
    pub(crate) fn get_bits(&mut self, n: u32) -> u32 {
        debug_assert!(n <= 32, "get_bits supports at most 32 bits");
        let mut result: u32 = 0;
        for _ in 0..n {
            let byte_index = self.bit_pos >> 3;
            let bit_index = 7 - (self.bit_pos & 7);
            let bit = match self.data.get(byte_index) {
                Some(&byte) => (byte >> bit_index) & 1,
                None => 0,
            };
            result = (result << 1) | u32::from(bit);
            self.bit_pos += 1;
        }
        result
    }

    #[inline]
    pub(crate) fn try_get_bits(&mut self, n: u32) -> Result<u32> {
        if n as usize > self.remaining_bits() {
            return Err(Error::Truncated);
        }
        Ok(self.get_bits(n))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_msb_first() {
        let data = [0b1011_0010, 0b0100_1110];
        let mut r = BitReader::new(&data);
        assert_eq!(r.get_bits(1), 1);
        assert_eq!(r.get_bits(2), 0b01);
        assert_eq!(r.get_bits(5), 0b10010);
        assert_eq!(r.get_bits(8), 0b0100_1110);
    }

    #[test]
    fn full_byte_values() {
        let data = [0xDE, 0xAD, 0xBE, 0xEF];
        let mut r = BitReader::new(&data);
        assert_eq!(r.get_bits(32), 0xDEAD_BEEF);
        assert_eq!(r.remaining_bits(), 0);
    }

    #[test]
    fn n_zero_is_noop() {
        let data = [0xFF];
        let mut r = BitReader::new(&data);
        assert_eq!(r.get_bits(0), 0);
        assert_eq!(r.position_bits(), 0);
    }

    #[test]
    fn remaining_and_alignment() {
        let data = [0x00, 0x00];
        let mut r = BitReader::new(&data);
        assert_eq!(r.remaining_bits(), 16);
        assert!(r.byte_aligned());
        r.get_bits(3);
        assert_eq!(r.remaining_bits(), 13);
        assert!(!r.byte_aligned());
        r.get_bits(5);
        assert!(r.byte_aligned());
        assert_eq!(r.remaining_bits(), 8);
    }

    #[test]
    fn past_end_reads_zero_no_panic() {
        let data = [0xFF];
        let mut r = BitReader::new(&data);
        assert_eq!(r.get_bits(8), 0xFF);
        assert_eq!(r.get_bits(8), 0x00);
        assert_eq!(r.get_bits(16), 0x0000);
        assert_eq!(r.remaining_bits(), 0);
    }

    #[test]
    fn straddle_past_end_mixes_real_and_zero() {
        let data = [0xFF];
        let mut r = BitReader::new(&data);
        assert_eq!(r.get_bits(4), 0b1111);
        assert_eq!(r.get_bits(4), 0b1111);
        assert_eq!(r.get_bits(4), 0b0000);
    }

    #[test]
    fn try_get_bits_detects_truncation() {
        let data = [0xAB];
        let mut r = BitReader::new(&data);
        assert_eq!(r.try_get_bits(4).unwrap(), 0xA);
        assert_eq!(r.try_get_bits(5), Err(Error::Truncated));
        assert_eq!(r.position_bits(), 4);
        assert_eq!(r.try_get_bits(4).unwrap(), 0xB);
    }

    #[test]
    fn empty_region() {
        let data: [u8; 0] = [];
        let mut r = BitReader::new(&data);
        assert_eq!(r.remaining_bits(), 0);
        assert!(r.byte_aligned());
        assert_eq!(r.get_bits(8), 0);
        assert_eq!(r.try_get_bits(1), Err(Error::Truncated));
    }
}
