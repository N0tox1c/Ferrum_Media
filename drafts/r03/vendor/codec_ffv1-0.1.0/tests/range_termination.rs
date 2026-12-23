use codec_ffv1::{Decoder, Encoder, Format, Frame, Parameters, Plane, SliceTermination};

fn patterned(width: u32, height: u32, seed: u32) -> Vec<u16> {
    let mut s = seed.wrapping_mul(2_654_435_761).wrapping_add(0x9E37_79B9);
    (0..(width * height))
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            (s & 0xFF) as u16
        })
        .collect()
}

fn rgb_range_params(num_h_slices: u32, num_v_slices: u32) -> Parameters {
    Parameters::from_format(&Format {
        coder_type: 1,
        colorspace_type: 1,
        chroma_planes: true,
        log2_h_chroma_subsample: 0,
        log2_v_chroma_subsample: 0,
        num_h_slices,
        num_v_slices,
        ..Format::default()
    })
    .expect("from_format")
}

fn rgb_frame(width: u32, height: u32, seed: u32) -> Frame {
    Frame {
        keyframe: true,
        width,
        height,
        sample_aspect_ratio: (0, 0),
        planes: (0..3)
            .map(|p| Plane {
                width,
                height,
                data: patterned(width, height, seed * 3 + p),
            })
            .collect(),
    }
}

#[test]
fn range_slices_satisfy_sentinel_end_position() {
    const W: u32 = 32;
    const H: u32 = 32;
    let params = rgb_range_params(1, 1);
    let enc = Encoder::new(params).expect("encoder");
    let config = enc.configuration_record().expect("config record");

    for seed in 0..64u32 {
        let frame = rgb_frame(W, H, seed);
        let bytes = enc.encode_frame(&frame, true, W, H).expect("encode");

        let mut dec = Decoder::from_configuration_record(&config).expect("decoder");
        let decoded = dec
            .decode_frame(&bytes, W, H)
            .unwrap_or_else(|e| panic!("strict decode failed (seed {seed}): {e:?}"));
        assert_eq!(decoded.planes, frame.planes, "round-trip (seed {seed})");
    }
}

#[test]
fn multi_slice_range_termination_round_trips() {
    const W: u32 = 48;
    const H: u32 = 48;
    for &(h, v) in &[(2u32, 2u32), (3, 1), (1, 3), (4, 4)] {
        let params = rgb_range_params(h, v);
        let enc = Encoder::new(params).expect("encoder");
        let config = enc.configuration_record().expect("config record");
        for seed in 0..8u32 {
            let frame = rgb_frame(W, H, seed);
            let bytes = enc.encode_frame(&frame, true, W, H).expect("encode");
            let mut dec = Decoder::from_configuration_record(&config).expect("decoder");
            let decoded = dec
                .decode_frame(&bytes, W, H)
                .unwrap_or_else(|e| panic!("decode failed ({h}x{v} slices, seed {seed}): {e:?}"));
            assert_eq!(decoded.planes, frame.planes, "{h}x{v} slices, seed {seed}");
        }
    }
}

#[test]
fn both_terminations_round_trip() {
    const W: u32 = 32;
    const H: u32 = 32;
    for &mode in &[SliceTermination::Sentinel, SliceTermination::Closed] {
        let enc = Encoder::new(rgb_range_params(1, 1))
            .expect("encoder")
            .with_slice_termination(mode);
        assert_eq!(enc.slice_termination(), mode);
        let config = enc.configuration_record().expect("config");
        for seed in 0..16u32 {
            let frame = rgb_frame(W, H, seed);
            let bytes = enc.encode_frame(&frame, true, W, H).expect("encode");
            let mut dec = Decoder::from_configuration_record(&config).expect("decoder");
            let decoded = dec
                .decode_frame(&bytes, W, H)
                .unwrap_or_else(|e| panic!("decode {mode:?} (seed {seed}): {e:?}"));
            assert_eq!(
                decoded.planes, frame.planes,
                "{mode:?} round-trip (seed {seed})"
            );
        }
    }
}

#[test]
fn truncated_range_slice_is_rejected() {
    const W: u32 = 32;
    const H: u32 = 32;
    let params = rgb_range_params(1, 1);
    let enc = Encoder::new(params).expect("encoder");
    let config = enc.configuration_record().expect("config record");

    let frame = rgb_frame(W, H, 6);
    let good = enc.encode_frame(&frame, true, W, H).expect("encode");

    let mut bad = good.clone();
    let cut = bad.len() - 9;
    bad.remove(cut);
    let mut dec = Decoder::from_configuration_record(&config).expect("decoder");
    assert!(
        dec.decode_frame(&bad, W, H).is_err(),
        "strict decoder accepted a truncated range slice"
    );
}
