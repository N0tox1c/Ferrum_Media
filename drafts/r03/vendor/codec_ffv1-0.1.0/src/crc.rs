const POLY: u32 = 0x04C1_1DB7;

pub(crate) const CRCREF_DEFAULT: u32 = 0;

#[cfg_attr(not(feature = "v4"), allow(dead_code))]
pub(crate) const CRCREF_EC2: u32 = 0x7a8c_4079;

#[inline]
fn step_byte(mut crc: u32, byte: u8) -> u32 {
    crc ^= u32::from(byte) << 24;
    for _ in 0..8 {
        if crc & 0x8000_0000 != 0 {
            crc = (crc << 1) ^ POLY;
        } else {
            crc <<= 1;
        }
    }
    crc
}

pub(crate) fn checksum(data: &[u8], init: u32) -> u32 {
    data.iter().fold(init, |crc, &b| step_byte(crc, b))
}

pub(crate) fn verify(region: &[u8], crcref: u32) -> bool {
    checksum(region, crcref) == crcref
}

#[inline]
fn m_apply(p: u32) -> u32 {
    checksum(&p.to_be_bytes(), 0)
}

fn m_invert(image: u32) -> u32 {
    let mut pivots: [Option<(u32, u32)>; 32] = [None; 32];
    for j in 0..32 {
        let mut img = m_apply(1 << j);
        let mut pre = 1u32 << j;
        while img != 0 {
            let hb = (31 - img.leading_zeros()) as usize;
            match pivots[hb] {
                None => {
                    pivots[hb] = Some((img, pre));
                    break;
                }
                Some((pimg, ppre)) => {
                    img ^= pimg;
                    pre ^= ppre;
                }
            }
        }
    }

    let mut target = image;
    let mut result = 0u32;
    while target != 0 {
        let hb = (31 - target.leading_zeros()) as usize;
        let (pimg, ppre) = pivots[hb].expect("CRC map is invertible");
        target ^= pimg;
        result ^= ppre;
    }
    result
}

pub(crate) fn parity(body: &[u8], crcref: u32) -> [u8; 4] {
    let z = {
        let mut c = checksum(body, crcref);
        for _ in 0..4 {
            c = step_byte(c, 0);
        }
        c
    };
    m_invert(z ^ crcref).to_be_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FFMPEG_CONFIG_RECORD: [u8; 42] = [
        0x56, 0x2b, 0x84, 0xd1, 0x9c, 0x05, 0x2f, 0x41, 0x3c, 0x60, 0x26, 0xe9, 0x5c, 0x37, 0x6f,
        0x5d, 0x1b, 0x76, 0x97, 0x9d, 0x3a, 0xc9, 0xc4, 0x20, 0x43, 0x1e, 0x8b, 0x9f, 0x55, 0x20,
        0x51, 0x2f, 0x4e, 0xf8, 0xa1, 0x68, 0x3b, 0x9b, 0x17, 0x13, 0x7c, 0x03,
    ];

    #[test]
    fn ffmpeg_config_record_verifies() {
        assert!(verify(&FFMPEG_CONFIG_RECORD, CRCREF_DEFAULT));
        assert_eq!(checksum(&FFMPEG_CONFIG_RECORD, CRCREF_DEFAULT), 0);
    }

    #[test]
    fn parity_matches_ffmpeg() {
        let body = &FFMPEG_CONFIG_RECORD[..38];
        let stored = &FFMPEG_CONFIG_RECORD[38..];
        assert_eq!(
            parity(body, CRCREF_DEFAULT),
            [stored[0], stored[1], stored[2], stored[3]]
        );
    }

    #[test]
    fn corruption_is_detected() {
        let mut bad = FFMPEG_CONFIG_RECORD;
        bad[0] ^= 0x01;
        assert!(!verify(&bad, CRCREF_DEFAULT));
    }

    #[test]
    fn parity_round_trips_for_all_crcref() {
        let mut state = 0x1234_5678u32;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state
        };
        for crcref in [CRCREF_DEFAULT, 1, CRCREF_EC2, 0xFFFF_FFFF] {
            for len in [0usize, 1, 4, 5, 17, 64, 256] {
                let body: Vec<u8> = (0..len).map(|_| (next() & 0xFF) as u8).collect();
                let par = parity(&body, crcref);
                let mut region = body.clone();
                region.extend_from_slice(&par);
                assert!(
                    verify(&region, crcref),
                    "crcref={crcref:#x} len={len} failed to verify"
                );
            }
        }
    }

    #[test]
    fn m_invert_is_inverse_of_m_apply() {
        for p in [0u32, 1, 0xDEAD_BEEF, 0x7a8c_4079, 0xFFFF_FFFF, 0x8000_0000] {
            assert_eq!(m_invert(m_apply(p)), p);
        }
    }
}
