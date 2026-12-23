use crate::error::{Error, Result};
use crate::range::coder::{RangeDecoder, RangeEncoder};
use crate::range::symbol::CONTEXT_SIZE;

pub(crate) const MAX_CONTEXT_INPUTS: usize = 5;

pub(crate) const MAX_CONTEXT_COUNT: usize = 32768;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct QuantTableSet {
    tables: [[i16; 256]; MAX_CONTEXT_INPUTS],
    context_count: usize,
}

impl QuantTableSet {
    pub(crate) fn context_count(&self) -> usize {
        self.context_count
    }

    #[inline]
    pub(crate) fn quant(&self, j: usize, diff: i32) -> i32 {
        i32::from(self.tables[j][(diff & 0xFF) as usize])
    }

    #[inline]
    pub(crate) fn context(
        &self,
        l: i32,
        t: i32,
        tr: i32,
        tl: i32,
        left2: i32,
        top2: i32,
    ) -> (usize, bool) {
        let raw = self.quant(0, l - tl)
            + self.quant(1, tl - t)
            + self.quant(2, t - tr)
            + self.quant(3, left2 - l)
            + self.quant(4, top2 - t);
        if raw >= 0 {
            (raw as usize, false)
        } else {
            ((-raw) as usize, true)
        }
    }

    pub(crate) fn read(dec: &mut RangeDecoder) -> Result<Self> {
        let mut tables = [[0i16; 256]; MAX_CONTEXT_INPUTS];
        let mut scale: i64 = 1;
        for table in &mut tables {
            let len_count = read_table(dec, table, scale)?;
            scale *= 2 * len_count - 1;
            if scale > (2 * MAX_CONTEXT_COUNT - 1) as i64 {
                return Err(Error::InvalidBitstream("quant context_count exceeds 32768"));
            }
        }
        let context_count = ((scale + 1) / 2) as usize;
        if context_count > MAX_CONTEXT_COUNT {
            return Err(Error::InvalidBitstream("quant context_count exceeds 32768"));
        }
        Ok(QuantTableSet {
            tables,
            context_count,
        })
    }

    pub(crate) fn default_set() -> Self {
        const RUNS: [&[usize]; MAX_CONTEXT_INPUTS] = [
            &[1, 2, 4, 8, 16, 97],
            &[1, 2, 4, 8, 16, 97],
            &[1, 2, 4, 8, 16, 97],
            &[1, 127],
            &[1, 127],
        ];
        Self::from_bucket_runs(&RUNS)
    }

    fn from_bucket_runs(runs: &[&[usize]; MAX_CONTEXT_INPUTS]) -> Self {
        let mut tables = [[0i16; 256]; MAX_CONTEXT_INPUTS];
        let mut scale: i64 = 1;
        for (table, run) in tables.iter_mut().zip(runs.iter()) {
            let mut i = 0usize;
            for (v, &len) in run.iter().enumerate() {
                for _ in 0..len {
                    table[i] = (scale * v as i64) as i16;
                    i += 1;
                }
            }
            debug_assert_eq!(i, 128, "bucket run lengths must sum to 128");
            for k in 1..128 {
                table[256 - k] = -table[k];
            }
            table[128] = -table[127];
            scale *= 2 * run.len() as i64 - 1;
        }
        let context_count = ((scale + 1) / 2) as usize;
        QuantTableSet {
            tables,
            context_count,
        }
    }

    pub(crate) fn write(&self, enc: &mut RangeEncoder) {
        for table in &self.tables {
            write_table(enc, table);
        }
    }
}

fn read_table(dec: &mut RangeDecoder, table: &mut [i16; 256], scale: i64) -> Result<i64> {
    let mut states = [128u8; CONTEXT_SIZE];
    let mut i = 0usize;
    let mut v = 0i64;
    while i < 128 {
        let len = dec.get_symbol(&mut states, false) as i64 + 1;
        if len < 1 || len > (128 - i) as i64 {
            return Err(Error::InvalidBitstream(
                "quant table run length out of range",
            ));
        }
        for _ in 0..len {
            let q = scale * v;
            if q > i64::from(i16::MAX) {
                return Err(Error::InvalidBitstream("quant table value overflow"));
            }
            table[i] = q as i16;
            i += 1;
        }
        v += 1;
    }
    for k in 1..128 {
        table[256 - k] = -table[k];
    }
    table[128] = -table[127];
    Ok(v)
}

fn write_table(enc: &mut RangeEncoder, table: &[i16; 256]) {
    let mut states = [128u8; CONTEXT_SIZE];
    let mut k = 0usize;
    while k < 128 {
        let val = table[k];
        let start = k;
        while k < 128 && table[k] == val {
            k += 1;
        }
        let len = (k - start) as i32;
        enc.put_symbol(&mut states, len - 1, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::range::coder::Termination;
    use crate::range::state::StateTransition;

    fn table_from_lengths(lens: &[usize], scale: i64) -> [i16; 256] {
        let mut t = [0i16; 256];
        let mut i = 0usize;
        for (v, &len) in lens.iter().enumerate() {
            for _ in 0..len {
                t[i] = (scale * v as i64) as i16;
                i += 1;
            }
        }
        assert_eq!(i, 128, "lengths must sum to 128");
        for k in 1..128 {
            t[256 - k] = -t[k];
        }
        t[128] = -t[127];
        t
    }

    #[test]
    fn mirror_rule_holds() {
        let mut lens = vec![2usize, 4, 2];
        lens.push(128 - 8);
        let t = table_from_lengths(&lens, 1);
        assert_eq!(&t[0..8], &[0, 0, 1, 1, 1, 1, 2, 2]);
        for k in 1..128 {
            assert_eq!(t[256 - k], -t[k], "mirror at k={k}");
        }
        assert_eq!(t[128], -t[127]);
    }

    fn canonical_set(lens_per_table: &[&[usize]]) -> QuantTableSet {
        assert_eq!(lens_per_table.len(), MAX_CONTEXT_INPUTS);
        let mut enc = RangeEncoder::new(StateTransition::default_tables());
        for lens in lens_per_table {
            let mut states = [128u8; CONTEXT_SIZE];
            assert_eq!(lens.iter().sum::<usize>(), 128, "lengths must sum to 128");
            for &len in *lens {
                enc.put_symbol(&mut states, len as i32 - 1, false);
            }
        }
        let bytes = enc.terminate(Termination::Closed);
        let mut dec = RangeDecoder::new(&bytes, StateTransition::default_tables());
        QuantTableSet::read(&mut dec).expect("read canonical set")
    }

    fn round_trip_set(set: &QuantTableSet) {
        let mut enc = RangeEncoder::new(StateTransition::default_tables());
        set.write(&mut enc);
        let bytes = enc.terminate(Termination::Closed);
        let mut dec = RangeDecoder::new(&bytes, StateTransition::default_tables());
        let decoded = QuantTableSet::read(&mut dec).expect("read");
        assert_eq!(&decoded, set, "quant table set round trip");
    }

    #[test]
    fn round_trips_simple_set() {
        let one: &[usize] = &[60, 8, 60];
        let set = canonical_set(&[one; MAX_CONTEXT_INPUTS]);
        round_trip_set(&set);
    }

    #[test]
    fn round_trips_varied_set() {
        let t0: &[usize] = &[64, 64];
        let t1: &[usize] = &[40, 24, 24, 40];
        let t2: &[usize] = &[128];
        let t3: &[usize] = &[30, 10, 16, 16, 10, 46];
        let t4: &[usize] = &[50, 28, 50];
        let set = canonical_set(&[t0, t1, t2, t3, t4]);
        round_trip_set(&set);
    }

    #[test]
    fn context_is_zero_for_flat_neighbors() {
        let fine: &[usize] = &[1, 1, 126];
        let set = canonical_set(&[fine; MAX_CONTEXT_INPUTS]);
        assert_eq!(set.context(50, 50, 50, 50, 50, 50), (0, false));
    }

    #[test]
    fn context_sign_flip_is_antisymmetric() {
        let fine: &[usize] = &[1, 1, 126];
        let set = canonical_set(&[fine; MAX_CONTEXT_INPUTS]);
        let (mag_a, flip_a) = set.context(10, 20, 30, 15, 5, 25);
        let (mag_b, flip_b) = set.context(20, 10, 0, 15, 25, 5);
        assert_ne!(mag_a, 0, "context should be nonzero for this gradient");
        assert_eq!(mag_a, mag_b);
        assert_ne!(flip_a, flip_b);
    }

    #[test]
    fn default_set_is_valid_and_round_trips() {
        let set = QuantTableSet::default_set();
        assert_eq!(set.context_count(), 5990);
        assert!(set.context_count() <= MAX_CONTEXT_COUNT);
        assert_eq!(set.context(80, 80, 80, 80, 80, 80), (0, false));
        round_trip_set(&set);
    }

    #[test]
    fn rejects_oversized_context_count() {
        let t = table_from_lengths(&[1; 128], 1);
        let mut enc = RangeEncoder::new(StateTransition::default_tables());
        for _ in 0..MAX_CONTEXT_INPUTS {
            write_table(&mut enc, &t);
        }
        let bytes = enc.terminate(Termination::Closed);
        let mut dec = RangeDecoder::new(&bytes, StateTransition::default_tables());
        assert_eq!(
            QuantTableSet::read(&mut dec),
            Err(Error::InvalidBitstream("quant context_count exceeds 32768"))
        );
    }
}
