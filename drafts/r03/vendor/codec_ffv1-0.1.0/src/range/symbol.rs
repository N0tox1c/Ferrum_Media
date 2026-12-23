use crate::range::coder::{RangeDecoder, RangeEncoder};

pub(crate) const CONTEXT_SIZE: usize = 32;

const MAX_EXPONENT: usize = 31;

impl<'a> RangeDecoder<'a> {
    pub(crate) fn get_symbol(&mut self, states: &mut [u8], is_signed: bool) -> i32 {
        debug_assert!(states.len() >= CONTEXT_SIZE);

        if self.get_rac(&mut states[0]) {
            return 0;
        }

        let mut e = 0usize;
        while self.get_rac(&mut states[1 + e.min(9)]) {
            e += 1;
            if e >= MAX_EXPONENT {
                break;
            }
        }

        let mut a: i64 = 1;
        for i in (0..e).rev() {
            a = a * 2 + i64::from(self.get_rac(&mut states[22 + i.min(9)]));
        }

        if !is_signed {
            return a as i32;
        }

        if self.get_rac(&mut states[11 + e.min(10)]) {
            (-a) as i32
        } else {
            a as i32
        }
    }
}

impl RangeEncoder {
    pub(crate) fn put_symbol(&mut self, states: &mut [u8], v: i32, is_signed: bool) {
        debug_assert!(states.len() >= CONTEXT_SIZE);

        if v == 0 {
            self.put_rac(&mut states[0], true);
            return;
        }
        self.put_rac(&mut states[0], false);

        let a: u64 = i64::from(v).unsigned_abs();
        let e = (63 - a.leading_zeros()) as usize;

        for i in 0..e {
            self.put_rac(&mut states[1 + i.min(9)], true);
        }
        self.put_rac(&mut states[1 + e.min(9)], false);

        for i in (0..e).rev() {
            self.put_rac(&mut states[22 + i.min(9)], (a >> i) & 1 == 1);
        }

        if is_signed {
            self.put_rac(&mut states[11 + e.min(10)], v < 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::range::coder::Termination;
    use crate::range::state::StateTransition;

    fn round_trip(values: &[i32], is_signed: bool) {
        let mut enc_states = vec![128u8; CONTEXT_SIZE];
        let mut enc = RangeEncoder::new(StateTransition::default_tables());
        for &v in values {
            enc.put_symbol(&mut enc_states, v, is_signed);
        }
        let bytes = enc.terminate(Termination::Closed);

        let mut dec_states = vec![128u8; CONTEXT_SIZE];
        let mut dec = RangeDecoder::new(&bytes, StateTransition::default_tables());
        for (i, &v) in values.iter().enumerate() {
            assert_eq!(
                dec.get_symbol(&mut dec_states, is_signed),
                v,
                "value {i} = {v}"
            );
        }
    }

    #[test]
    fn unsigned_small_values() {
        round_trip(&[0, 1, 2, 3, 4, 5, 7, 8, 15, 16, 255, 256, 1000], false);
    }

    #[test]
    fn signed_values_including_negatives() {
        round_trip(
            &[
                0, 1, -1, 2, -2, 5, -5, 127, -128, 1000, -1000, 32767, -32768,
            ],
            true,
        );
    }

    #[test]
    fn unsigned_boundaries() {
        round_trip(&[0, 1, 0xFFFF, 0x1_0000, 0x7FFF_FFFF], false);
    }

    #[test]
    fn signed_extremes() {
        round_trip(&[i32::MAX, -(1 << 30), (1 << 30), -123456, 123456], true);
    }

    #[test]
    fn many_pseudorandom_values() {
        let mut s = 0xABCD_1234u32;
        let mut next = || {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            s
        };
        let unsigned: Vec<i32> = (0..3000).map(|_| (next() % 70000) as i32).collect();
        round_trip(&unsigned, false);
        let signed: Vec<i32> = (0..3000)
            .map(|_| (next() % 131072) as i32 - 65536)
            .collect();
        round_trip(&signed, true);
    }

    #[test]
    fn malformed_input_does_not_hang_or_panic() {
        let data = [0xFFu8; 8];
        let mut states = vec![128u8; CONTEXT_SIZE];
        let mut dec = RangeDecoder::new(&data, StateTransition::default_tables());
        for _ in 0..100 {
            let _ = dec.get_symbol(&mut states, true);
        }
    }
}
