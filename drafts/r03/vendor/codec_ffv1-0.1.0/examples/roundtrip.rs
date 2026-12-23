//! Encode a synthetic frame and decode it back
//!
//! Run with: `cargo run --example roundtrip`
//!
//! The crate is container-agnostic: it works purely on a `Configuration Record`
//! (for version 3+) and per-frame byte slices. Here we start from a real FFV1 v3
//! Configuration Record (yuv420p, 64x48) so we have a valid `Parameters` set
//! without pulling in a container; in a real application that record comes from
//! your container's codec-private / extradata field.

use codec_ffv1::{Decoder, Encoder, Frame, Plane};

const CONFIG_RECORD: [u8; 42] = [
    0x56, 0x2b, 0x84, 0xd1, 0x9c, 0x05, 0x2f, 0x41, 0x3c, 0x60, 0x26, 0xe9, 0x5c, 0x37, 0x6f, 0x5d,
    0x1b, 0x76, 0x97, 0x9d, 0x3a, 0xc9, 0xc4, 0x20, 0x43, 0x1e, 0x8b, 0x9f, 0x55, 0x20, 0x51, 0x2f,
    0x4e, 0xf8, 0xa1, 0x68, 0x3b, 0x9b, 0x17, 0x13, 0x7c, 0x03,
];

fn main() {
    let (width, height) = (64u32, 48u32);

    let plane = |w: u32, h: u32, base: u16| Plane {
        width: w,
        height: h,
        data: (0..w * h)
            .map(|i| (base + (i % 64) as u16) & 0xff)
            .collect(),
    };
    let frame = Frame {
        keyframe: true,
        width,
        height,
        sample_aspect_ratio: (0, 0),
        planes: vec![plane(64, 48, 16), plane(32, 24, 128), plane(32, 24, 200)],
    };

    let encoder = Encoder::from_configuration_record(&CONFIG_RECORD).expect("build encoder");
    let config_record = encoder
        .configuration_record()
        .expect("v3 has a config record");
    let packet = encoder
        .encode_frame(&frame, true, width, height)
        .expect("encode frame");
    println!(
        "encoded 1 frame: {} bytes (config record: {} bytes)",
        packet.len(),
        config_record.len()
    );

    let mut decoder = Decoder::from_configuration_record(&config_record).expect("build decoder");
    let decoded = decoder
        .decode_frame(&packet, width, height)
        .expect("decode frame");

    assert_eq!(decoded.planes, frame.planes, "round-trip must be lossless");
    println!(
        "decoded {} planes ({}x{} luma); round-trip is bit-exact.",
        decoded.planes.len(),
        decoded.width,
        decoded.height
    );
}
