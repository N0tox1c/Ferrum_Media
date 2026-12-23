use codec_ffv1::{Decoder, Encoder, Frame, Plane};

const CONFIG: [u8; 42] = [
    0x56, 0x2b, 0x84, 0xd1, 0x9c, 0x05, 0x2f, 0x41, 0x3c, 0x60, 0x26, 0xe9, 0x5c, 0x37, 0x6f, 0x5d,
    0x1b, 0x76, 0x97, 0x9d, 0x3a, 0xc9, 0xc4, 0x20, 0x43, 0x1e, 0x8b, 0x9f, 0x55, 0x20, 0x51, 0x2f,
    0x4e, 0xf8, 0xa1, 0x68, 0x3b, 0x9b, 0x17, 0x13, 0x7c, 0x03,
];
const W: u32 = 64;
const H: u32 = 48;

fn valid_frame() -> Vec<u8> {
    let enc = Encoder::from_configuration_record(&CONFIG).expect("encoder");
    let plane = |w: u32, h: u32| Plane {
        width: w,
        height: h,
        data: (0..w * h).map(|i| (i % 251) as u16).collect(),
    };
    let frame = Frame {
        keyframe: true,
        width: W,
        height: H,
        sample_aspect_ratio: (0, 0),
        planes: vec![plane(64, 48), plane(32, 24), plane(32, 24)],
    };
    enc.encode_frame(&frame, true, W, H).expect("encode")
}

fn xorshift_bytes(seed: u32, len: usize) -> Vec<u8> {
    let mut s = seed | 1;
    (0..len)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            (s >> 24) as u8
        })
        .collect()
}

#[test]
fn truncated_config_record_never_panics() {
    for len in 0..=CONFIG.len() {
        let _ = Decoder::from_configuration_record(&CONFIG[..len]);
    }
}

#[test]
fn truncated_frame_never_panics() {
    let frame = valid_frame();
    for len in 0..=frame.len() {
        let mut dec = Decoder::from_configuration_record(&CONFIG).expect("decoder");
        let _ = dec.decode_frame(&frame[..len], W, H);
    }
}

#[test]
fn garbage_config_records_never_panic() {
    for seed in 0..256u32 {
        for len in [0usize, 1, 4, 8, 16, 41, 42, 43, 64, 200] {
            let bytes = xorshift_bytes(seed.wrapping_mul(2654435761), len);
            let _ = Decoder::from_configuration_record(&bytes);
        }
    }
}

#[test]
fn garbage_frames_never_panic() {
    for seed in 0..256u32 {
        for len in [0usize, 1, 3, 8, 32, 128, 512] {
            let bytes = xorshift_bytes(seed.wrapping_add(9), len);
            let mut dec = Decoder::from_configuration_record(&CONFIG).expect("decoder");
            let _ = dec.decode_frame(&bytes, W, H);
            let mut dec01 = Decoder::new();
            let _ = dec01.decode_frame(&bytes, W, H);
        }
    }
}

#[test]
fn hostile_dimensions_never_panic() {
    let frame = valid_frame();
    let dims = [
        (0, 0),
        (0, 48),
        (64, 0),
        (1, 1),
        (63, 47),
        (65, 49),
        (u32::MAX, 1),
        (1, u32::MAX),
        (65535, 65535),
    ];
    for (w, h) in dims {
        let mut dec = Decoder::from_configuration_record(&CONFIG).expect("decoder");
        let _ = dec.decode_frame(&frame, w, h);
        let mut dec01 = Decoder::new();
        let _ = dec01.decode_frame(&frame, w, h);
    }
}
