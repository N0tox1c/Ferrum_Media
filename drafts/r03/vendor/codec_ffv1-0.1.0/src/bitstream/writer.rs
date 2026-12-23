#[derive(Debug, Default, Clone)]
pub(crate) struct BitWriter {
    bytes: Vec<u8>,
    cur: u8,
    nbits: u8,
}

impl BitWriter {
    pub(crate) fn new() -> Self {
        BitWriter::default()
    }

    #[cfg(test)]
    #[inline]
    pub(crate) fn len_bits(&self) -> usize {
        self.bytes.len() * 8 + self.nbits as usize
    }

    #[cfg(test)]
    #[inline]
    pub(crate) fn byte_aligned(&self) -> bool {
        self.nbits == 0
    }

    #[inline]
    pub(crate) fn put_bit(&mut self, bit: u32) {
        self.cur |= ((bit & 1) as u8) << (7 - self.nbits);
        self.nbits += 1;
        if self.nbits == 8 {
            self.bytes.push(self.cur);
            self.cur = 0;
            self.nbits = 0;
        }
    }

    #[inline]
    pub(crate) fn put_bits(&mut self, value: u32, n: u32) {
        debug_assert!(n <= 32, "put_bits supports at most 32 bits");
        for i in (0..n).rev() {
            self.put_bit((value >> i) & 1);
        }
    }

    #[inline]
    pub(crate) fn align_to_byte(&mut self) {
        if self.nbits != 0 {
            self.bytes.push(self.cur);
            self.cur = 0;
            self.nbits = 0;
        }
    }

    #[cfg(test)]
    #[inline]
    pub(crate) fn put_bytes(&mut self, bytes: &[u8]) {
        debug_assert!(self.byte_aligned(), "put_bytes requires byte alignment");
        self.bytes.extend_from_slice(bytes);
    }

    pub(crate) fn finish(mut self) -> Vec<u8> {
        self.align_to_byte();
        self.bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bitstream::reader::BitReader;

    #[test]
    fn writes_msb_first() {
        let mut w = BitWriter::new();
        w.put_bits(0b1, 1);
        w.put_bits(0b01, 2);
        w.put_bits(0b10010, 5);
        let bytes = w.finish();
        assert_eq!(bytes, vec![0b1011_0010]);
    }

    #[test]
    fn round_trips_through_reader() {
        let values: &[(u32, u32)] = &[
            (0xDEAD_BEEF, 32),
            (0, 1),
            (1, 1),
            (0b101, 3),
            (0x1FF, 9),
            (0, 7),
            (0xFFFF, 16),
            (0x7A8C_4079, 32),
        ];
        let mut w = BitWriter::new();
        for &(v, n) in values {
            w.put_bits(v, n);
        }
        let total_bits = w.len_bits();
        let bytes = w.finish();
        let mut r = BitReader::new(&bytes);
        for &(v, n) in values {
            assert_eq!(r.get_bits(n), v, "value {v:#x} width {n}");
        }
        assert_eq!(r.position_bits(), total_bits);
    }

    #[test]
    fn alignment_pads_with_zero() {
        let mut w = BitWriter::new();
        w.put_bits(0b111, 3);
        assert!(!w.byte_aligned());
        w.align_to_byte();
        assert!(w.byte_aligned());
        w.put_bits(0xFF, 8);
        let bytes = w.finish();
        assert_eq!(bytes, vec![0b1110_0000, 0xFF]);
    }

    #[test]
    fn put_bytes_after_alignment() {
        let mut w = BitWriter::new();
        w.put_bits(0xAB, 8);
        w.put_bytes(&[0xCD, 0xEF]);
        assert_eq!(w.finish(), vec![0xAB, 0xCD, 0xEF]);
    }

    #[test]
    fn empty_writer() {
        let w = BitWriter::new();
        assert_eq!(w.len_bits(), 0);
        assert!(w.byte_aligned());
        assert_eq!(w.finish(), Vec::<u8>::new());
    }
}
