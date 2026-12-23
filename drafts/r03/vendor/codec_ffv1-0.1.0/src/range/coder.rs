use crate::bitstream::reader::BitReader;
use crate::range::state::StateTransition;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Termination {
    Closed,
    Sentinel,
}

#[derive(Debug, Clone)]
pub(crate) struct RangeDecoder<'a> {
    reader: BitReader<'a>,
    transition: StateTransition,
    low: u32,
    range: u32,
    end: bool,
    read_pos: usize,
}

impl<'a> RangeDecoder<'a> {
    pub(crate) fn new(data: &'a [u8], transition: StateTransition) -> Self {
        let mut reader = BitReader::new(data);
        let range = 0xFF00;
        let mut low = reader.get_bits(16);
        let mut end = false;
        if low >= range {
            low = range;
            end = true;
        }
        RangeDecoder {
            reader,
            transition,
            low,
            range,
            end,
            read_pos: 2,
        }
    }

    #[inline]
    fn refill(&mut self) {
        if self.range < 0x100 {
            self.read_pos += 1;
            self.range <<= 8;
            self.low <<= 8;
            if !self.end {
                self.low += self.reader.get_bits(8);
                if self.reader.remaining_bits() == 0 {
                    self.end = true;
                }
            }
        }
    }

    #[inline]
    pub(crate) fn get_rac(&mut self, state: &mut u8) -> bool {
        let rangeoff = (self.range * u32::from(*state)) >> 8;
        self.range -= rangeoff;
        if self.low < self.range {
            *state = self.transition.zero_state[*state as usize];
            self.refill();
            false
        } else {
            self.low -= self.range;
            *state = self.transition.one_state[*state as usize];
            self.range = rangeoff;
            self.refill();
            true
        }
    }

    pub(crate) fn set_transition(&mut self, transition: StateTransition) {
        self.transition = transition;
    }

    pub(crate) fn bytes_consumed(&self) -> usize {
        self.reader.position_bits() / 8
    }

    pub(crate) fn read_pos(&self) -> usize {
        self.read_pos
    }
}

#[derive(Debug, Clone)]
pub(crate) struct RangeEncoder {
    transition: StateTransition,
    out: Vec<u8>,
    low: u32,
    range: u32,
    outstanding_count: u32,
    outstanding_byte: i32,
}

impl RangeEncoder {
    pub(crate) fn new(transition: StateTransition) -> Self {
        RangeEncoder {
            transition,
            out: Vec::new(),
            low: 0,
            range: 0xFF00,
            outstanding_count: 0,
            outstanding_byte: -1,
        }
    }

    pub(crate) fn set_transition(&mut self, transition: StateTransition) {
        self.transition = transition;
    }

    #[inline]
    fn renorm(&mut self) {
        while self.range < 0x100 {
            if self.outstanding_byte < 0 {
                self.outstanding_byte = (self.low >> 8) as i32;
            } else if self.low <= 0xFF00 {
                self.out.push(self.outstanding_byte as u8);
                for _ in 0..self.outstanding_count {
                    self.out.push(0xFF);
                }
                self.outstanding_count = 0;
                self.outstanding_byte = (self.low >> 8) as i32;
            } else if self.low >= 0x10000 {
                self.out.push((self.outstanding_byte + 1) as u8);
                for _ in 0..self.outstanding_count {
                    self.out.push(0x00);
                }
                self.outstanding_count = 0;
                self.outstanding_byte = ((self.low >> 8) & 0xFF) as i32;
            } else {
                self.outstanding_count += 1;
            }
            self.low = (self.low & 0xFF) << 8;
            self.range <<= 8;
        }
    }

    #[inline]
    pub(crate) fn put_rac(&mut self, state: &mut u8, bit: bool) {
        let range1 = (self.range * u32::from(*state)) >> 8;
        if bit {
            self.low += self.range - range1;
            self.range = range1;
            *state = self.transition.one_state[*state as usize];
        } else {
            self.range -= range1;
            *state = self.transition.zero_state[*state as usize];
        }
        self.renorm();
    }

    fn flush_outstanding(&mut self) {
        if self.outstanding_byte >= 0 {
            self.out.push(self.outstanding_byte as u8);
            self.outstanding_byte = -1;
        }
        for _ in 0..self.outstanding_count {
            self.out.push(0xFF);
        }
        self.outstanding_count = 0;
    }

    pub(crate) fn terminate(mut self, mode: Termination) -> Vec<u8> {
        self.range = 0xFF;
        self.low += 0xFF;
        self.renorm();
        self.range = 0xFF;
        self.renorm();
        if mode == Termination::Closed {
            self.flush_outstanding();
        }
        self.out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st() -> StateTransition {
        StateTransition::default_tables()
    }

    fn round_trip_bits(seq: &[(usize, bool)], n_states: usize) {
        let mut enc_states = vec![128u8; n_states];
        let mut enc = RangeEncoder::new(st());
        for &(ctx, bit) in seq {
            enc.put_rac(&mut enc_states[ctx], bit);
        }
        let bytes = enc.terminate(Termination::Closed);

        let mut dec_states = vec![128u8; n_states];
        let mut dec = RangeDecoder::new(&bytes, st());
        for (i, &(ctx, bit)) in seq.iter().enumerate() {
            let got = dec.get_rac(&mut dec_states[ctx]);
            assert_eq!(got, bit, "mismatch at symbol {i}");
        }
    }

    #[test]
    fn single_bit_round_trips() {
        round_trip_bits(&[(0, true)], 1);
        round_trip_bits(&[(0, false)], 1);
    }

    #[test]
    fn short_sequences_round_trip() {
        round_trip_bits(&[(0, true), (0, false), (0, true), (0, true)], 1);
        round_trip_bits(&[(0, false); 32], 1);
        round_trip_bits(&[(0, true); 32], 1);
    }

    #[test]
    fn multi_context_round_trips() {
        let mut seq = Vec::new();
        let mut s = 0x9E37_79B9u32;
        for _ in 0..5000 {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            let ctx = (s % 8) as usize;
            let bit = (s >> 8) & 1 == 1;
            seq.push((ctx, bit));
        }
        round_trip_bits(&seq, 8);
    }

    #[test]
    fn alternating_long_run_round_trips() {
        let seq: Vec<(usize, bool)> = (0..10_000).map(|i| (0usize, i % 2 == 0)).collect();
        round_trip_bits(&seq, 1);
    }

    #[test]
    fn decodes_real_ffmpeg_config_record_header() {
        use crate::range::symbol::CONTEXT_SIZE;

        const CONFIG: [u8; 42] = [
            0x56, 0x2b, 0x84, 0xd1, 0x9c, 0x05, 0x2f, 0x41, 0x3c, 0x60, 0x26, 0xe9, 0x5c, 0x37,
            0x6f, 0x5d, 0x1b, 0x76, 0x97, 0x9d, 0x3a, 0xc9, 0xc4, 0x20, 0x43, 0x1e, 0x8b, 0x9f,
            0x55, 0x20, 0x51, 0x2f, 0x4e, 0xf8, 0xa1, 0x68, 0x3b, 0x9b, 0x17, 0x13, 0x7c, 0x03,
        ];

        let mut dec = RangeDecoder::new(&CONFIG, st());
        let mut s = [128u8; CONTEXT_SIZE];

        assert_eq!(dec.get_symbol(&mut s, false), 3, "version");
        assert_eq!(
            dec.get_symbol(&mut s, false),
            4,
            "micro_version (first stable v3)"
        );
        let coder_type = dec.get_symbol(&mut s, false);
        assert_eq!(coder_type, 0, "coder_type (Golomb-Rice)");
        assert_eq!(dec.get_symbol(&mut s, false), 0, "colorspace_type (YCbCr)");
        assert_eq!(dec.get_symbol(&mut s, false), 8, "bits_per_raw_sample");
        assert!(dec.get_rac(&mut s[0]), "chroma_planes");
        assert_eq!(
            dec.get_symbol(&mut s, false),
            1,
            "log2_h_chroma_subsample (4:2:0)"
        );
        assert_eq!(
            dec.get_symbol(&mut s, false),
            1,
            "log2_v_chroma_subsample (4:2:0)"
        );
        assert!(!dec.get_rac(&mut s[0]), "extra_plane");
        assert_eq!(dec.get_symbol(&mut s, false), 1, "num_h_slices - 1 (=> 2)");
        assert_eq!(dec.get_symbol(&mut s, false), 1, "num_v_slices - 1 (=> 2)");
        assert_eq!(dec.get_symbol(&mut s, false), 2, "quant_table_set_count");
    }

    #[test]
    fn carry_propagation_round_trips() {
        let mut seq = Vec::new();
        for _ in 0..2000 {
            seq.push((0usize, true));
        }
        for _ in 0..2000 {
            seq.push((0usize, false));
        }
        round_trip_bits(&seq, 1);
    }
}
