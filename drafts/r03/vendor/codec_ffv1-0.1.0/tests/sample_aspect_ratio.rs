use codec_ffv1::{Decoder, Encoder, Format, Frame, Parameters, Plane};

fn params() -> Parameters {
    Parameters::from_format(&Format {
        coder_type: 1,
        colorspace_type: 1,
        chroma_planes: true,
        log2_h_chroma_subsample: 0,
        log2_v_chroma_subsample: 0,
        ..Format::default()
    })
    .expect("from_format")
}

fn frame(w: u32, h: u32) -> Frame {
    Frame {
        keyframe: true,
        width: w,
        height: h,
        sample_aspect_ratio: (0, 0), // ignored by the encoder
        planes: (0..3)
            .map(|_| Plane {
                width: w,
                height: h,
                data: vec![7u16; (w * h) as usize],
            })
            .collect(),
    }
}

fn round_trip_sar(configured: (u32, u32)) -> (u32, u32) {
    let (w, h) = (16u32, 16u32);
    let enc = Encoder::new(params())
        .expect("encoder")
        .with_sample_aspect_ratio(configured.0, configured.1);
    let config = enc.configuration_record().expect("config");
    let bytes = enc.encode_frame(&frame(w, h), true, w, h).expect("encode");
    let mut dec = Decoder::from_configuration_record(&config).expect("decoder");
    dec.decode_frame(&bytes, w, h)
        .expect("decode")
        .sample_aspect_ratio
}

#[test]
fn configured_sar_round_trips() {
    assert_eq!(round_trip_sar((2, 1)), (2, 1));
    assert_eq!(round_trip_sar((40, 33)), (40, 33));
}

#[test]
fn default_sar_is_unknown() {
    let enc = Encoder::new(params()).expect("encoder");
    assert_eq!(enc.sample_aspect_ratio(), (0, 0), "default is unknown");
    assert_eq!(round_trip_sar((0, 0)), (0, 0));
}

#[test]
fn partial_zero_sar_normalizes_to_unknown() {
    // 0 numerator or denominator means unknown
    let enc = Encoder::new(params())
        .expect("encoder")
        .with_sample_aspect_ratio(16, 0);
    assert_eq!(enc.sample_aspect_ratio(), (0, 0));
    assert_eq!(round_trip_sar((16, 0)), (0, 0));
    assert_eq!(round_trip_sar((0, 9)), (0, 0));
}
