use crate::error::{Error, Result};
use crate::geometry;
use crate::quant::{MAX_CONTEXT_COUNT, QuantTableSet};
use crate::range::coder::{RangeDecoder, RangeEncoder};
use crate::range::state::StateTransition;
use crate::range::symbol::CONTEXT_SIZE;

const MAX_QUANT_TABLE_SETS: u32 = 8;

pub type InitialStates = Option<Vec<[u8; CONTEXT_SIZE]>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Format {
    pub version: u32,
    pub coder_type: u32,
    pub colorspace_type: u32,
    pub bits_per_raw_sample: u32,
    pub chroma_planes: bool,
    pub log2_h_chroma_subsample: u32,
    pub log2_v_chroma_subsample: u32,
    pub extra_plane: bool,
    pub num_h_slices: u32,
    pub num_v_slices: u32,
    pub ec: u32,
    pub intra: u32,
}

impl Default for Format {
    fn default() -> Self {
        Format {
            version: 3,
            coder_type: 1,
            colorspace_type: 0,
            bits_per_raw_sample: 8,
            chroma_planes: true,
            log2_h_chroma_subsample: 1,
            log2_v_chroma_subsample: 1,
            extra_plane: false,
            num_h_slices: 1,
            num_v_slices: 1,
            ec: 1,
            intra: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parameters {
    pub version: u32,
    pub micro_version: u32,
    pub coder_type: u32,
    pub(crate) state_transition_delta: [i32; 256],
    pub colorspace_type: u32,
    pub bits_per_raw_sample: u32,
    pub chroma_planes: bool,
    pub log2_h_chroma_subsample: u32,
    pub log2_v_chroma_subsample: u32,
    pub extra_plane: bool,
    pub num_h_slices: u32,
    pub num_v_slices: u32,
    pub(crate) quant_table_sets: Vec<QuantTableSet>,
    pub(crate) initial_states: Vec<InitialStates>,
    pub ec: u32,
    pub intra: u32,
    pub flt: u32,
}

impl Parameters {
    pub fn from_format(format: &Format) -> Result<Self> {
        let micro_version = match format.version {
            3 => 4,
            4 => 2,
            _ => 0,
        };
        let params = Parameters {
            version: format.version,
            micro_version,
            coder_type: format.coder_type,
            state_transition_delta: [0i32; 256],
            colorspace_type: format.colorspace_type,
            bits_per_raw_sample: format.bits_per_raw_sample,
            chroma_planes: format.chroma_planes,
            log2_h_chroma_subsample: format.log2_h_chroma_subsample,
            log2_v_chroma_subsample: format.log2_v_chroma_subsample,
            extra_plane: format.extra_plane,
            num_h_slices: format.num_h_slices,
            num_v_slices: format.num_v_slices,
            quant_table_sets: vec![QuantTableSet::default_set()],
            initial_states: vec![None],
            ec: format.ec,
            intra: format.intra,
            flt: 0,
        };
        params.validate()?;
        Ok(params)
    }

    pub fn validate(&self) -> Result<()> {
        match self.version {
            0 | 1 | 3 => {}
            2 => {
                return Err(Error::Unsupported(
                    "FFV1 version 2 is not a stable bitstream",
                ));
            }
            4 => {
                #[cfg(not(feature = "v4"))]
                return Err(Error::Unsupported(
                    "FFV1 version 4 (enable the `v4` feature)",
                ));
            }
            _ => return Err(Error::Unsupported("unknown FFV1 version")),
        }
        if self.coder_type > 2 {
            return Err(Error::InvalidArgument("coder_type must be 0, 1, or 2"));
        }
        if self.colorspace_type > 1 {
            return Err(Error::Unsupported("unknown colorspace_type"));
        }
        if !(1..=16).contains(&self.bits_per_raw_sample) {
            return Err(Error::InvalidArgument(
                "bits_per_raw_sample must be within 1..=16",
            ));
        }
        if self.num_h_slices == 0 || self.num_v_slices == 0 {
            return Err(Error::InvalidArgument("slice counts must be >= 1"));
        }
        if self.version < 3 && (self.num_h_slices != 1 || self.num_v_slices != 1) {
            return Err(Error::InvalidArgument(
                "versions 0/1 support only a single slice",
            ));
        }
        let n = self.quant_table_sets.len();
        if n == 0 || n > MAX_QUANT_TABLE_SETS as usize {
            return Err(Error::InvalidArgument(
                "quant_table_set count must be within 1..=8",
            ));
        }
        if self.version < 3 && n != 1 {
            return Err(Error::InvalidArgument(
                "versions 0/1 use exactly one quant table set",
            ));
        }
        if self.initial_states.len() != n {
            return Err(Error::InvalidArgument(
                "initial_states length must match the quant table set count",
            ));
        }
        for set in &self.quant_table_sets {
            if set.context_count() == 0 || set.context_count() > MAX_CONTEXT_COUNT {
                return Err(Error::InvalidArgument(
                    "quant table context_count must be within 1..=32768",
                ));
            }
        }
        if self.ec > 2 {
            return Err(Error::InvalidArgument("ec must be 0, 1, or 2"));
        }
        Ok(())
    }

    pub(crate) fn primary_color_count(&self) -> usize {
        geometry::primary_color_count(self.chroma_planes, self.extra_plane)
    }

    pub(crate) fn state_transition(&self) -> StateTransition {
        if self.coder_type > 1 {
            StateTransition::from_delta(&self.state_transition_delta)
        } else {
            StateTransition::default_tables()
        }
    }

    pub(crate) fn initial_state(&self, set: usize, context: usize) -> [u8; CONTEXT_SIZE] {
        match &self.initial_states[set] {
            Some(states) => states[context],
            None => [128u8; CONTEXT_SIZE],
        }
    }

    pub(crate) fn read(dec: &mut RangeDecoder) -> Result<Self> {
        Self::read_profile(dec, false)
    }

    pub(crate) fn read_profile(dec: &mut RangeDecoder, strict_420p8: bool) -> Result<Self> {
        let mut s = [128u8; CONTEXT_SIZE];

        let version = read_u(dec, &mut s);
        if strict_420p8 && version > 1 { return Err(Error::Unsupported("Ferrum FFV1 v0/v1 only")); }
        let micro_version = if version >= 3 { read_u(dec, &mut s) } else { 0 };

        let coder_type = read_u(dec, &mut s);
        if strict_420p8 && coder_type != 1 { return Err(Error::Unsupported("Ferrum FFV1 range coder type 1 only")); }
        let mut state_transition_delta = [0i32; 256];
        if coder_type > 1 {
            for delta in state_transition_delta.iter_mut().skip(1) {
                *delta = dec.get_symbol(&mut s, true);
            }
        }

        let colorspace_type = read_u(dec, &mut s);
        let mut bits_per_raw_sample = if version >= 1 { read_u(dec, &mut s) } else { 8 };
        if bits_per_raw_sample == 0 {
            bits_per_raw_sample = 8;
        }

        let chroma_planes = dec.get_rac(&mut s[0]);
        let log2_h_chroma_subsample = read_u(dec, &mut s);
        let log2_v_chroma_subsample = read_u(dec, &mut s);
        let extra_plane = dec.get_rac(&mut s[0]);
        if strict_420p8 && (colorspace_type != 0 || bits_per_raw_sample != 8 || !chroma_planes ||
            log2_h_chroma_subsample != 1 || log2_v_chroma_subsample != 1 || extra_plane) {
            return Err(Error::Unsupported("Ferrum FFV1 YUV420p8 only"));
        }

        let (num_h_slices, num_v_slices, quant_table_set_count) = if version >= 3 {
            let h = read_u(dec, &mut s) + 1;
            let v = read_u(dec, &mut s) + 1;
            let count = read_u(dec, &mut s);
            (h, v, count)
        } else {
            (1, 1, 1)
        };

        if quant_table_set_count == 0 || quant_table_set_count > MAX_QUANT_TABLE_SETS {
            return Err(Error::InvalidBitstream(
                "quant_table_set_count out of range",
            ));
        }

        let mut quant_table_sets = Vec::with_capacity(quant_table_set_count as usize);
        for _ in 0..quant_table_set_count {
            quant_table_sets.push(QuantTableSet::read(dec)?);
        }

        let mut initial_states = vec![None; quant_table_set_count as usize];
        let mut ec = 0;
        let mut intra = 0;
        let mut flt = 0;
        if version >= 3 {
            for (set_idx, states) in initial_states.iter_mut().enumerate() {
                let states_coded = dec.get_rac(&mut s[0]);
                if states_coded {
                    let context_count = quant_table_sets[set_idx].context_count();
                    let mut set_states: Vec<[u8; CONTEXT_SIZE]> = Vec::with_capacity(context_count);
                    for j in 0..context_count {
                        let mut ctx = [0u8; CONTEXT_SIZE];
                        for (k, slot) in ctx.iter_mut().enumerate() {
                            let pred = if j > 0 {
                                i32::from(set_states[j - 1][k])
                            } else {
                                128
                            };
                            let delta = dec.get_symbol(&mut s, true);
                            *slot = ((pred + delta) & 0xFF) as u8;
                        }
                        set_states.push(ctx);
                    }
                    *states = Some(set_states);
                }
            }
            ec = read_u(dec, &mut s);
            intra = read_u(dec, &mut s);
            if version >= 4 {
                flt = read_u(dec, &mut s);
            }
        }

        Ok(Parameters {
            version,
            micro_version,
            coder_type,
            state_transition_delta,
            colorspace_type,
            bits_per_raw_sample,
            chroma_planes,
            log2_h_chroma_subsample,
            log2_v_chroma_subsample,
            extra_plane,
            num_h_slices,
            num_v_slices,
            quant_table_sets,
            initial_states,
            ec,
            intra,
            flt,
        })
    }

    pub(crate) fn write(&self, enc: &mut RangeEncoder) {
        let mut s = [128u8; CONTEXT_SIZE];

        write_u(enc, &mut s, self.version);
        if self.version >= 3 {
            write_u(enc, &mut s, self.micro_version);
        }
        write_u(enc, &mut s, self.coder_type);
        if self.coder_type > 1 {
            for &delta in self.state_transition_delta.iter().skip(1) {
                enc.put_symbol(&mut s, delta, true);
            }
        }
        write_u(enc, &mut s, self.colorspace_type);
        if self.version >= 1 {
            write_u(enc, &mut s, self.bits_per_raw_sample);
        }
        enc.put_rac(&mut s[0], self.chroma_planes);
        write_u(enc, &mut s, self.log2_h_chroma_subsample);
        write_u(enc, &mut s, self.log2_v_chroma_subsample);
        enc.put_rac(&mut s[0], self.extra_plane);

        if self.version >= 3 {
            write_u(enc, &mut s, self.num_h_slices - 1);
            write_u(enc, &mut s, self.num_v_slices - 1);
            write_u(enc, &mut s, self.quant_table_sets.len() as u32);
        }

        for set in &self.quant_table_sets {
            set.write(enc);
        }

        if self.version >= 3 {
            for states in &self.initial_states {
                match states {
                    None => enc.put_rac(&mut s[0], false),
                    Some(set_states) => {
                        enc.put_rac(&mut s[0], true);
                        for (j, ctx) in set_states.iter().enumerate() {
                            for (k, &value) in ctx.iter().enumerate() {
                                let pred = if j > 0 {
                                    i32::from(set_states[j - 1][k])
                                } else {
                                    128
                                };
                                enc.put_symbol(&mut s, i32::from(value) - pred, true);
                            }
                        }
                    }
                }
            }
            write_u(enc, &mut s, self.ec);
            write_u(enc, &mut s, self.intra);
            if self.version >= 4 {
                write_u(enc, &mut s, self.flt);
            }
        }
    }
}

#[inline]
fn read_u(dec: &mut RangeDecoder, s: &mut [u8; CONTEXT_SIZE]) -> u32 {
    dec.get_symbol(s, false) as u32
}

#[inline]
fn write_u(enc: &mut RangeEncoder, s: &mut [u8; CONTEXT_SIZE], v: u32) {
    enc.put_symbol(s, v as i32, false);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::range::coder::Termination;

    const FFMPEG_CONFIG: [u8; 42] = [
        0x56, 0x2b, 0x84, 0xd1, 0x9c, 0x05, 0x2f, 0x41, 0x3c, 0x60, 0x26, 0xe9, 0x5c, 0x37, 0x6f,
        0x5d, 0x1b, 0x76, 0x97, 0x9d, 0x3a, 0xc9, 0xc4, 0x20, 0x43, 0x1e, 0x8b, 0x9f, 0x55, 0x20,
        0x51, 0x2f, 0x4e, 0xf8, 0xa1, 0x68, 0x3b, 0x9b, 0x17, 0x13, 0x7c, 0x03,
    ];

    #[test]
    fn parses_real_ffmpeg_parameters() {
        let mut dec = RangeDecoder::new(&FFMPEG_CONFIG, StateTransition::default_tables());
        let p = Parameters::read(&mut dec).expect("parse");
        assert_eq!(p.version, 3);
        assert_eq!(p.micro_version, 4);
        assert_eq!(p.coder_type, 0);
        assert_eq!(p.colorspace_type, 0);
        assert_eq!(p.bits_per_raw_sample, 8);
        assert!(p.chroma_planes);
        assert_eq!(p.log2_h_chroma_subsample, 1);
        assert_eq!(p.log2_v_chroma_subsample, 1);
        assert!(!p.extra_plane);
        assert_eq!(p.num_h_slices, 2);
        assert_eq!(p.num_v_slices, 2);
        assert_eq!(p.quant_table_sets.len(), 2);
        assert_eq!(p.quant_table_sets[0].context_count(), 666);
        assert_eq!(p.quant_table_sets[1].context_count(), 7563);
        assert_eq!(p.ec, 1);
        assert_eq!(p.intra, 0);
        assert!(p.initial_states.iter().all(|s| s.is_none()));
    }

    fn round_trip(p: &Parameters) {
        let mut enc = RangeEncoder::new(StateTransition::default_tables());
        p.write(&mut enc);
        let bytes = enc.terminate(Termination::Closed);
        let mut dec = RangeDecoder::new(&bytes, StateTransition::default_tables());
        let decoded = Parameters::read(&mut dec).expect("read back");
        assert_eq!(&decoded, p);
    }

    #[test]
    fn round_trips_parsed_parameters() {
        let mut dec = RangeDecoder::new(&FFMPEG_CONFIG, StateTransition::default_tables());
        let p = Parameters::read(&mut dec).expect("parse");
        round_trip(&p);
    }

    #[test]
    fn round_trips_with_custom_state_transition_and_initial_states() {
        let mut dec = RangeDecoder::new(&FFMPEG_CONFIG, StateTransition::default_tables());
        let mut p = Parameters::read(&mut dec).expect("parse");

        p.coder_type = 2;
        for (i, d) in p.state_transition_delta.iter_mut().enumerate() {
            *d = ((i as i32 * 7) % 17) - 8;
        }
        p.state_transition_delta[0] = 0;

        let cc = p.quant_table_sets[0].context_count();
        let states: Vec<[u8; CONTEXT_SIZE]> = (0..cc)
            .map(|j| std::array::from_fn(|k| ((j * 3 + k * 5 + 7) & 0xFF) as u8))
            .collect();
        p.initial_states[0] = Some(states);

        round_trip(&p);
    }

    #[test]
    fn rejects_zero_quant_table_set_count() {
        let mut enc = RangeEncoder::new(StateTransition::default_tables());
        let mut s = [128u8; CONTEXT_SIZE];
        write_u(&mut enc, &mut s, 3);
        write_u(&mut enc, &mut s, 4);
        write_u(&mut enc, &mut s, 1);
        write_u(&mut enc, &mut s, 0);
        write_u(&mut enc, &mut s, 8);
        enc.put_rac(&mut s[0], true);
        write_u(&mut enc, &mut s, 1);
        write_u(&mut enc, &mut s, 1);
        enc.put_rac(&mut s[0], false);
        write_u(&mut enc, &mut s, 0);
        write_u(&mut enc, &mut s, 0);
        write_u(&mut enc, &mut s, 0);
        let bytes = enc.terminate(Termination::Closed);

        let mut dec = RangeDecoder::new(&bytes, StateTransition::default_tables());
        assert_eq!(
            Parameters::read(&mut dec),
            Err(Error::InvalidBitstream(
                "quant_table_set_count out of range"
            ))
        );
    }
}
