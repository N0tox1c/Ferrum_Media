#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RctVariant {
    Standard,
    Swapped,
}

impl RctVariant {
    pub(crate) fn select(bits_per_raw_sample: u32, extra_plane: bool) -> Self {
        if (9..=15).contains(&bits_per_raw_sample) && !extra_plane {
            RctVariant::Swapped
        } else {
            RctVariant::Standard
        }
    }
}

#[inline]
pub(crate) fn rct_forward(
    r: i32,
    g: i32,
    b: i32,
    bits_per_raw_sample: u32,
    variant: RctVariant,
) -> (i32, i32, i32) {
    let offset = 1i32 << bits_per_raw_sample;
    let (y, cb, cr) = match variant {
        RctVariant::Standard => {
            let cb = b - g;
            let cr = r - g;
            let y = g + ((cb + cr) >> 2);
            (y, cb, cr)
        }
        RctVariant::Swapped => {
            let cb = g - b;
            let cr = r - b;
            let y = b + ((cb + cr) >> 2);
            (y, cb, cr)
        }
    };
    (y, cb + offset, cr + offset)
}

#[inline]
pub(crate) fn rct_inverse(
    y: i32,
    cb: i32,
    cr: i32,
    bits_per_raw_sample: u32,
    variant: RctVariant,
) -> (i32, i32, i32) {
    let offset = 1i32 << bits_per_raw_sample;
    let cb = cb - offset;
    let cr = cr - offset;
    match variant {
        RctVariant::Standard => {
            let g = y - ((cb + cr) >> 2);
            let r = cr + g;
            let b = cb + g;
            (r, g, b)
        }
        RctVariant::Swapped => {
            let b = y - ((cb + cr) >> 2);
            let r = cr + b;
            let g = cb + b;
            (r, g, b)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_round_trips(bits: u32, variant: RctVariant) {
        let max = (1i32 << bits) - 1;
        let step = (max / 17).max(1);
        let mut v = 0;
        for r in (0..=max).step_by(step as usize) {
            for g in (0..=max).step_by(step as usize) {
                for b in (0..=max).step_by(step as usize) {
                    let (y, cb, cr) = rct_forward(r, g, b, bits, variant);
                    let (r2, g2, b2) = rct_inverse(y, cb, cr, bits, variant);
                    assert_eq!((r, g, b), (r2, g2, b2), "bits={bits} variant={variant:?}");
                    v += 1;
                }
            }
        }
        assert!(v > 0);
    }

    #[test]
    fn standard_round_trips_all_depths() {
        for bits in [8u32, 16] {
            assert_round_trips(bits, RctVariant::Standard);
        }
    }

    #[test]
    fn swapped_round_trips_exception_range() {
        for bits in 9..=15 {
            assert_round_trips(bits, RctVariant::Swapped);
        }
    }

    #[test]
    fn variant_selection_matches_spec() {
        assert_eq!(RctVariant::select(8, false), RctVariant::Standard);
        assert_eq!(RctVariant::select(8, true), RctVariant::Standard);
        assert_eq!(RctVariant::select(16, false), RctVariant::Standard);
        for bits in 9..=15 {
            assert_eq!(RctVariant::select(bits, false), RctVariant::Swapped);
            assert_eq!(RctVariant::select(bits, true), RctVariant::Standard);
        }
    }

    #[test]
    fn coded_chroma_is_offset_nonnegative_for_grayscale() {
        let bits = 8;
        let (y, cb, cr) = rct_forward(100, 100, 100, bits, RctVariant::Standard);
        assert_eq!(y, 100);
        assert_eq!(cb, 1 << bits);
        assert_eq!(cr, 1 << bits);
    }
}
