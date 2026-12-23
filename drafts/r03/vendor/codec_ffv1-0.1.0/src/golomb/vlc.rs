use crate::bitstream::reader::BitReader;
use crate::bitstream::writer::BitWriter;
use crate::golomb::rice::{get_sr_golomb, put_sr_golomb, sign_extend};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct VlcState {
    pub(crate) drift: i32,
    pub(crate) error_sum: i32,
    pub(crate) bias: i32,
    pub(crate) count: i32,
}

impl Default for VlcState {
    fn default() -> Self {
        VlcState {
            drift: 0,
            error_sum: 4,
            bias: 0,
            count: 1,
        }
    }
}

impl VlcState {
    #[inline]
    fn compute_k(&self) -> u32 {
        let mut i = self.count;
        let mut k = 0u32;
        while i < self.error_sum {
            k += 1;
            i += i;
        }
        k
    }

    #[inline]
    fn update(&mut self, v: i32) {
        self.error_sum += v.abs();
        self.drift += v;

        if self.count == 128 {
            self.count >>= 1;
            self.drift >>= 1;
            self.error_sum >>= 1;
        }
        self.count += 1;

        if self.drift <= -self.count {
            self.bias = (self.bias - 1).max(-128);
            self.drift = (self.drift + self.count).max(-self.count + 1);
        } else if self.drift > 0 {
            self.bias = (self.bias + 1).min(127);
            self.drift = (self.drift - self.count).min(0);
        }
    }

    pub(crate) fn get_symbol(&mut self, r: &mut BitReader, bits: u32) -> i32 {
        let k = self.compute_k();
        let mut v = get_sr_golomb(r, k, bits);

        if 2 * self.drift < -self.count {
            v = -1 - v;
        }

        let ret = sign_extend(v.wrapping_add(self.bias), bits);
        self.update(v);
        ret
    }

    pub(crate) fn put_symbol(&mut self, w: &mut BitWriter, diff: i32, bits: u32) {
        let v = sign_extend(diff.wrapping_sub(self.bias), bits);
        let k = self.compute_k();

        let code = if 2 * self.drift < -self.count {
            -1 - v
        } else {
            v
        };
        put_sr_golomb(w, code, k, bits);

        self.update(v);
    }
}

pub(crate) const LOG2_RUN: [u8; 41] = [
    0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 9, 10, 11, 12, 13,
    14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24,
];

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(values: &[i32], bits: u32) {
        let mut enc_state = VlcState::default();
        let mut w = BitWriter::new();
        for &v in values {
            enc_state.put_symbol(&mut w, v, bits);
        }
        let bytes = w.finish();

        let mut dec_state = VlcState::default();
        let mut r = BitReader::new(&bytes);
        for (i, &v) in values.iter().enumerate() {
            assert_eq!(
                dec_state.get_symbol(&mut r, bits),
                v,
                "symbol {i} expected {v}"
            );
        }
        assert_eq!(dec_state, enc_state, "final state mismatch");
    }

    #[test]
    fn zeros_round_trip() {
        round_trip(&[0; 64], 8);
    }

    #[test]
    fn small_signed_values() {
        round_trip(&[0, 1, -1, 2, -2, 3, -3, 1, 1, 1, -1, -1, 0, 0, 5, -5], 8);
    }

    #[test]
    fn ramps_and_extremes_8bit() {
        let mut vals = Vec::new();
        for v in -128..128 {
            vals.push(v);
        }
        round_trip(&vals, 8);
    }

    #[test]
    fn higher_bit_depths() {
        for bits in [9u32, 10, 12, 16] {
            let half = 1i32 << (bits - 1);
            round_trip(&[0, 1, -1, half - 1, -half, 7, -7, 100, -100], bits);
        }
    }

    #[test]
    fn pseudorandom_adaptation() {
        let mut s = 0x1357_9BDFu32;
        let mut next = || {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            s
        };
        let vals: Vec<i32> = (0..4000).map(|_| (next() % 511) as i32 - 255).collect();
        round_trip(&vals, 9);
    }

    #[test]
    fn count_halving_boundary() {
        let vals: Vec<i32> = (0..500).map(|i| (i % 7) - 3).collect();
        round_trip(&vals, 8);
    }

    #[test]
    fn log2_run_table_matches_spec() {
        assert_eq!(LOG2_RUN[0], 0);
        assert_eq!(LOG2_RUN[4], 1);
        assert_eq!(LOG2_RUN[16], 4);
        assert_eq!(LOG2_RUN[24], 8);
        assert_eq!(LOG2_RUN[40], 24);
    }
}
