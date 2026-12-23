use crate::bitstream::reader::BitReader;
use crate::bitstream::writer::BitWriter;

const ESC_PREFIX: u32 = 12;

pub(crate) fn get_ur_golomb(r: &mut BitReader, k: u32, bits: u32) -> u32 {
    for prefix in 0..ESC_PREFIX {
        if r.get_bits(1) != 0 {
            return r.get_bits(k).wrapping_add(prefix << k);
        }
    }
    r.get_bits(bits).wrapping_add(11)
}

pub(crate) fn get_sr_golomb(r: &mut BitReader, k: u32, bits: u32) -> i32 {
    let v = get_ur_golomb(r, k, bits);
    if v & 1 != 0 {
        -((v >> 1) as i32) - 1
    } else {
        (v >> 1) as i32
    }
}

pub(crate) fn put_ur_golomb(w: &mut BitWriter, v: u32, k: u32, bits: u32) {
    let quotient = v >> k;
    if quotient < ESC_PREFIX {
        for _ in 0..quotient {
            w.put_bit(0);
        }
        w.put_bit(1);
        if k > 0 {
            w.put_bits(v & ((1 << k) - 1), k);
        }
    } else {
        for _ in 0..ESC_PREFIX {
            w.put_bit(0);
        }
        w.put_bits(v - 11, bits);
    }
}

pub(crate) fn put_sr_golomb(w: &mut BitWriter, v: i32, k: u32, bits: u32) {
    let v = i64::from(v);
    let u = if v >= 0 { 2 * v } else { -2 * v - 1 } as u32;
    put_ur_golomb(w, u, k, bits);
}

pub(crate) fn sign_extend(value: i32, bits: u32) -> i32 {
    debug_assert!((1..=32).contains(&bits));
    if bits >= 32 {
        return value;
    }
    let negative_bias = 1i32 << (bits - 1);
    let mask = negative_bias - 1;
    let mut output = value & mask;
    if value & negative_bias != 0 {
        output -= negative_bias;
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ur_round_trip(values: &[u32], k: u32, bits: u32) {
        let mut w = BitWriter::new();
        for &v in values {
            put_ur_golomb(&mut w, v, k, bits);
        }
        let bytes = w.finish();
        let mut r = BitReader::new(&bytes);
        for &v in values {
            assert_eq!(
                get_ur_golomb(&mut r, k, bits),
                v,
                "ur v={v} k={k} bits={bits}"
            );
        }
    }

    fn sr_round_trip(values: &[i32], k: u32, bits: u32) {
        let mut w = BitWriter::new();
        for &v in values {
            put_sr_golomb(&mut w, v, k, bits);
        }
        let bytes = w.finish();
        let mut r = BitReader::new(&bytes);
        for &v in values {
            assert_eq!(
                get_sr_golomb(&mut r, k, bits),
                v,
                "sr v={v} k={k} bits={bits}"
            );
        }
    }

    #[test]
    fn spec_decode_examples() {
        let cases: &[(u32, &[u8], u32)] = &[
            (0, &[0b1000_0000], 0),
            (0, &[0b0010_0000], 2),
            (2, &[0b1000_0000], 0),
            (2, &[0b1100_0000], 2),
            (2, &[0b0101_0000], 5),
        ];
        for &(k, bytes, expected) in cases {
            let mut r = BitReader::new(bytes);
            assert_eq!(
                get_ur_golomb(&mut r, k, 8),
                expected,
                "k={k} expected {expected}"
            );
        }
        let esc = [0x00u8, 0x08, 0x00];
        let mut r = BitReader::new(&esc);
        assert_eq!(get_ur_golomb(&mut r, 0, 8), 139);
    }

    #[test]
    fn ur_various_k_and_values() {
        for k in 0..=8 {
            ur_round_trip(&[0, 1, 2, 10, 11, 12, 100, 255, 256, 1000, 4095], k, 16);
        }
    }

    #[test]
    fn ur_esc_boundary() {
        ur_round_trip(&[11, 12, 13, 50, 1000], 0, 12);
        ur_round_trip(&[47, 48, 49, 200], 2, 12);
    }

    #[test]
    fn sr_signed_round_trip() {
        for k in 0..=6 {
            sr_round_trip(&[0, 1, -1, 2, -2, 5, -5, 63, -64, 1000, -1000], k, 16);
        }
    }

    #[test]
    fn sign_extend_basics() {
        assert_eq!(sign_extend(0xFF, 8), -1);
        assert_eq!(sign_extend(0x7F, 8), 127);
        assert_eq!(sign_extend(0x80, 8), -128);
        assert_eq!(sign_extend(0x01, 8), 1);
        assert_eq!(sign_extend(0x1FF, 9), -1);
        assert_eq!(sign_extend(0x0FF, 9), 255);
    }
}
