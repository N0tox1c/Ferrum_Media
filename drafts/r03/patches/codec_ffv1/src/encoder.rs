use crate::bitstream::writer::BitWriter;
use crate::config::{self, crcref_for_ec};
use crate::crc;
use crate::error::{Error, Result};
use crate::frame::Frame;
use crate::geometry;
use crate::params::Parameters;
use crate::range::coder::{RangeEncoder, Termination};
use crate::range::state::StateTransition;
use crate::slice::{self, SliceHeader};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SliceTermination {
    #[default]
    Sentinel,
    Closed,
}

#[derive(Debug, Clone)]
pub struct Encoder {
    params: Parameters,
    transition: StateTransition,
    slice_termination: SliceTermination,
    sar_num: u32,
    sar_den: u32,
}

impl Encoder {
    pub fn from_configuration_record(bytes: &[u8]) -> Result<Self> {
        Self::new(config::parse(bytes)?)
    }

    pub fn new(mut params: Parameters) -> Result<Self> {
        if params.version < 4 && params.ec == 2 {
            params.ec = 1;
        }
        params.validate()?;
        let transition = params.state_transition();
        Ok(Encoder {
            params,
            transition,
            slice_termination: SliceTermination::default(),
            sar_num: 0,
            sar_den: 0,
        })
    }

    pub fn with_slice_termination(mut self, mode: SliceTermination) -> Self {
        self.slice_termination = mode;
        self
    }

    pub fn slice_termination(&self) -> SliceTermination {
        self.slice_termination
    }

    pub fn with_sample_aspect_ratio(mut self, num: u32, den: u32) -> Self {
        if num == 0 || den == 0 {
            self.sar_num = 0;
            self.sar_den = 0;
        } else {
            self.sar_num = num;
            self.sar_den = den;
        }
        self
    }

    pub fn sample_aspect_ratio(&self) -> (u32, u32) {
        (self.sar_num, self.sar_den)
    }

    pub fn parameters(&self) -> &Parameters {
        &self.params
    }

    pub fn configuration_record(&self) -> Option<Vec<u8>> {
        (self.params.version >= 3).then(|| config::write(&self.params))
    }

    pub fn encode_frame(
        &self,
        frame: &Frame,
        keyframe: bool,
        width: u32,
        height: u32,
    ) -> Result<Vec<u8>> {
        self.check_frame(frame, width, height)?;
        if self.params.version < 3 {
            return self.encode_frame_embedded(frame, keyframe, width, height);
        }

        let params = &self.params;
        let mut out = Vec::new();

        for sy in 0..params.num_v_slices {
            for sx in 0..params.num_h_slices {
                let si = sy * params.num_h_slices + sx;
                let header = self.build_slice_header(sx, sy);
                let buffers = extract_slice_source(frame, params, &header, width, height);

                let content = if params.coder_type == 0 {
                    self.encode_slice_golomb(si, keyframe, &header, width, height, buffers)
                } else {
                    self.encode_slice_range(si, keyframe, &header, width, height, buffers)
                };

                out.extend_from_slice(&build_slice(content, params.ec, params.version));
            }
        }
        Ok(out)
    }

    fn encode_frame_embedded(
        &self,
        frame: &Frame,
        keyframe: bool,
        width: u32,
        height: u32,
    ) -> Result<Vec<u8>> {
        let params = &self.params;
        let header = SliceHeader::whole_frame(params);
        let buffers = extract_slice_source(frame, params, &header, width, height);

        let mut enc = RangeEncoder::new(StateTransition::default_tables());
        let mut keystate = 128u8;
        enc.put_rac(&mut keystate, keyframe);
        params.write(&mut enc);

        if params.coder_type == 0 {
            let mut header_bytes = enc.terminate(Termination::Sentinel);
            let mut w = BitWriter::new();
            slice::encode_content_golomb(&mut w, params, &header, width, height, buffers);
            header_bytes.extend_from_slice(&w.finish());
            Ok(header_bytes)
        } else {
            enc.set_transition(self.transition.clone());
            slice::encode_content_range(&mut enc, params, &header, width, height, buffers);
            Ok(enc.terminate(Termination::Closed))
        }
    }

    fn build_slice_header(&self, slice_x: u32, slice_y: u32) -> SliceHeader {
        let params = &self.params;
        let index_count = geometry::quant_table_set_index_count(
            params.chroma_planes,
            params.extra_plane,
            params.version,
        );
        let last = params.quant_table_sets.len().saturating_sub(1) as u32;
        let quant_table_set_index = (0..index_count).map(|g| (g as u32).min(last)).collect();
        SliceHeader {
            slice_x,
            slice_y,
            slice_width: 1,
            slice_height: 1,
            quant_table_set_index,
            picture_structure: 0,
            sar_num: self.sar_num,
            sar_den: self.sar_den,
        }
    }

    fn encode_slice_range(
        &self,
        si: u32,
        keyframe: bool,
        header: &SliceHeader,
        width: u32,
        height: u32,
        buffers: Vec<Vec<i32>>,
    ) -> Vec<u8> {
        let mut enc = RangeEncoder::new(self.transition.clone());
        if si == 0 {
            let mut keystate = 128u8;
            enc.put_rac(&mut keystate, keyframe);
        }
        header.write(&mut enc, &self.params);
        slice::encode_content_range(&mut enc, &self.params, header, width, height, buffers);
        match self.slice_termination {
            SliceTermination::Sentinel => {
                let mut sentinel = 129u8;
                enc.put_rac(&mut sentinel, false);
                enc.terminate(Termination::Sentinel)
            }
            SliceTermination::Closed => enc.terminate(Termination::Closed),
        }
    }

    fn encode_slice_golomb(
        &self,
        si: u32,
        keyframe: bool,
        header: &SliceHeader,
        width: u32,
        height: u32,
        buffers: Vec<Vec<i32>>,
    ) -> Vec<u8> {
        let mut enc = RangeEncoder::new(self.transition.clone());
        if si == 0 {
            let mut keystate = 128u8;
            enc.put_rac(&mut keystate, keyframe);
        }
        header.write(&mut enc, &self.params);
        let mut header_bytes = enc.terminate(Termination::Sentinel);
        while header_bytes.len() < 2 {
            header_bytes.push(0);
        }

        let mut w = BitWriter::new();
        slice::encode_content_golomb(&mut w, &self.params, header, width, height, buffers);
        let golomb_bytes = w.finish();

        header_bytes.extend_from_slice(&golomb_bytes);
        header_bytes
    }

    fn check_frame(&self, frame: &Frame, width: u32, height: u32) -> Result<()> {
        geometry::check_dimensions(width, height)?;
        let params = &self.params;
        if params.version >= 3 && (params.num_h_slices > width || params.num_v_slices > height) {
            return Err(Error::InvalidArgument(
                "slice count exceeds frame dimensions",
            ));
        }
        let expected = params.primary_color_count();
        if frame.planes.len() != expected {
            return Err(Error::InvalidArgument(
                "frame plane count does not match the configuration",
            ));
        }
        for (pi, plane) in frame.planes.iter().enumerate() {
            let pw = geometry::plane_pixel_width(
                width,
                pi,
                params.chroma_planes,
                params.log2_h_chroma_subsample,
            );
            let ph = geometry::plane_pixel_height(
                height,
                pi,
                params.chroma_planes,
                params.log2_v_chroma_subsample,
            );
            if plane.width != pw || plane.height != ph {
                return Err(Error::InvalidArgument(
                    "frame plane dimensions do not match the configuration",
                ));
            }
            if plane.data.len() != (pw as usize) * (ph as usize) {
                return Err(Error::InvalidArgument(
                    "frame plane data length does not match its dimensions",
                ));
            }
        }
        Ok(())
    }
}

fn extract_slice_source(
    frame: &Frame,
    params: &Parameters,
    header: &SliceHeader,
    width: u32,
    height: u32,
) -> Vec<Vec<i32>> {
    let layouts = slice::plane_layouts(params, header, width, height);
    layouts
        .iter()
        .enumerate()
        .map(|(pi, layout)| {
            let plane = &frame.planes[pi];
            let mut buf = vec![0i32; layout.pw * layout.ph];
            for sy in 0..layout.ph {
                for sx in 0..layout.pw {
                    buf[sy * layout.pw + sx] = i32::from(
                        plane.get(layout.offset_x + sx as u32, layout.offset_y + sy as u32),
                    );
                }
            }
            buf
        })
        .collect()
}

fn build_slice(content: Vec<u8>, ec: u32, version: u32) -> Vec<u8> {
    let slice_size = content.len() as u32;
    let mut slice = content;
    slice.push((slice_size >> 16) as u8);
    slice.push((slice_size >> 8) as u8);
    slice.push(slice_size as u8);
    if ec != 0 {
        slice.push(0);
        let parity = crc::parity(&slice, crcref_for_ec(ec, version));
        slice.extend_from_slice(&parity);
    }
    slice
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decoder::Decoder;
    use crate::frame::{Frame, Plane};

    const RANGE_YUV444P: [u8; 190] = [
        0x56, 0x06, 0x1e, 0x2f, 0xfd, 0xb8, 0x46, 0xd7, 0x70, 0x97, 0x30, 0x01, 0x86, 0x01, 0xee,
        0xe1, 0x1c, 0xe6, 0xbd, 0x45, 0x4d, 0xb5, 0x38, 0x27, 0x74, 0xd8, 0x2e, 0x10, 0x7d, 0x75,
        0xc5, 0xaa, 0xe3, 0x3d, 0x60, 0x2c, 0xd8, 0x86, 0x83, 0xfe, 0x5b, 0x47, 0xb1, 0x0f, 0xc5,
        0x5e, 0xf1, 0x7b, 0xff, 0x81, 0x78, 0xb5, 0x7d, 0xc1, 0x21, 0x22, 0x21, 0xbe, 0x19, 0xc6,
        0x51, 0xd9, 0x31, 0x0f, 0x08, 0xb6, 0x7f, 0x7a, 0xb2, 0xc9, 0xdc, 0xca, 0x59, 0x9e, 0xc7,
        0xdd, 0xfd, 0xe3, 0x33, 0x07, 0xc7, 0x87, 0xdd, 0xee, 0x74, 0x87, 0xe2, 0x65, 0xc4, 0xfb,
        0xfc, 0xd4, 0xc0, 0x1c, 0xcd, 0x25, 0xe4, 0x68, 0x4a, 0xd7, 0x0e, 0xdf, 0x1a, 0x52, 0x35,
        0xbe, 0x56, 0x67, 0xfe, 0x30, 0x6f, 0xbe, 0x96, 0xc5, 0x60, 0x02, 0x38, 0x4c, 0x2e, 0x17,
        0xc2, 0x33, 0x4d, 0x3d, 0x63, 0xa0, 0x79, 0xd1, 0x30, 0x0a, 0x50, 0x48, 0x9d, 0xba, 0xb4,
        0x6d, 0xdf, 0x20, 0x4c, 0xe3, 0x65, 0xa7, 0xa2, 0x21, 0x9d, 0xe7, 0x99, 0x32, 0x1b, 0xdd,
        0xc8, 0xa3, 0xef, 0x75, 0xc0, 0x2f, 0xb0, 0x21, 0xd0, 0x18, 0xa5, 0x73, 0x54, 0xdb, 0x74,
        0x92, 0x4a, 0x72, 0xe6, 0x12, 0x9b, 0xf9, 0x2f, 0xba, 0xd1, 0x40, 0x0f, 0x89, 0xac, 0x8f,
        0xc7, 0x82, 0x07, 0xee, 0xbc, 0x20, 0x39, 0x34, 0x28, 0x28,
    ];

    fn patterned_plane(width: u32, height: u32, seed: u32) -> Plane {
        let n = (width * height) as usize;
        let data = (0..n)
            .map(|i| {
                (((i as u32)
                    .wrapping_mul(7)
                    .wrapping_add(seed.wrapping_mul(31)))
                    % 256) as u16
            })
            .collect();
        Plane {
            width,
            height,
            data,
        }
    }

    fn matching_frame(params: &Parameters, width: u32, height: u32) -> Frame {
        let planes = (0..params.primary_color_count())
            .map(|pi| {
                let w = geometry::plane_pixel_width(
                    width,
                    pi,
                    params.chroma_planes,
                    params.log2_h_chroma_subsample,
                );
                let h = geometry::plane_pixel_height(
                    height,
                    pi,
                    params.chroma_planes,
                    params.log2_v_chroma_subsample,
                );
                patterned_plane(w, h, pi as u32)
            })
            .collect();
        Frame {
            keyframe: true,
            width,
            height,
            sample_aspect_ratio: (0, 0),
            planes,
        }
    }

    #[test]
    fn from_scratch_default_format_round_trips() {
        use crate::params::Format;
        let params = Parameters::from_format(&Format::default()).expect("from_format");
        assert_eq!(params.version, 3);
        assert_eq!(params.quant_table_sets.len(), 1);

        let (w, h) = (32u32, 16u32);
        let frame = matching_frame(&params, w, h);

        let enc = Encoder::new(params).expect("encoder");
        let cfg = enc.configuration_record().expect("config record");
        let bytes = enc.encode_frame(&frame, true, w, h).expect("encode");

        let mut dec = Decoder::from_configuration_record(&cfg).expect("decoder");
        let decoded = dec.decode_frame(&bytes, w, h).expect("decode");
        assert_eq!(decoded.planes, frame.planes, "from-scratch round trip");
    }

    #[test]
    fn from_scratch_multi_slice_gray_golomb_round_trips() {
        use crate::params::Format;
        let params = Parameters::from_format(&Format {
            coder_type: 0,
            chroma_planes: false,
            log2_h_chroma_subsample: 0,
            log2_v_chroma_subsample: 0,
            num_h_slices: 2,
            num_v_slices: 2,
            ..Format::default()
        })
        .expect("from_format");

        let (w, h) = (20u32, 12u32);
        let frame = matching_frame(&params, w, h);

        let enc = Encoder::new(params).expect("encoder");
        let cfg = enc.configuration_record().expect("config record");
        let bytes = enc.encode_frame(&frame, true, w, h).expect("encode");

        let mut dec = Decoder::from_configuration_record(&cfg).expect("decoder");
        let decoded = dec.decode_frame(&bytes, w, h).expect("decode");
        assert_eq!(decoded.planes, frame.planes, "multi-slice gray round trip");
    }

    #[test]
    fn rejects_mismatched_plane_count() {
        use crate::params::Format;
        let params = Parameters::from_format(&Format::default()).expect("from_format");
        let (w, h) = (16u32, 16u32);
        let frame = Frame {
            keyframe: true,
            width: w,
            height: h,
            sample_aspect_ratio: (0, 0),
            planes: vec![patterned_plane(w, h, 0)],
        };
        let enc = Encoder::new(params).expect("encoder");
        assert_eq!(
            enc.encode_frame(&frame, true, w, h),
            Err(Error::InvalidArgument(
                "frame plane count does not match the configuration"
            ))
        );
    }

    #[test]
    fn rejects_wrong_plane_dimensions() {
        use crate::params::Format;
        let params = Parameters::from_format(&Format::default()).expect("from_format");
        let (w, h) = (16u32, 16u32);
        let mut frame = matching_frame(&params, w, h);
        frame.planes[1] = patterned_plane(w / 2, h, 1);
        let enc = Encoder::new(params).expect("encoder");
        assert_eq!(
            enc.encode_frame(&frame, true, w, h),
            Err(Error::InvalidArgument(
                "frame plane dimensions do not match the configuration"
            ))
        );
    }

    #[test]
    fn validate_rejects_inconsistent_initial_states() {
        let mut params = config::parse(&RANGE_YUV444P).expect("parse config");
        params.initial_states.pop();
        assert_eq!(
            Encoder::new(params).err(),
            Some(Error::InvalidArgument(
                "initial_states length must match the quant table set count"
            ))
        );
    }

    #[test]
    fn round_trips_range_yuv444p() {
        let params = config::parse(&RANGE_YUV444P).expect("parse config");
        assert_eq!(params.coder_type, 2, "expected range coder");
        assert_eq!(params.colorspace_type, 0);
        assert!(params.chroma_planes && !params.extra_plane);

        let (w, h) = (16u32, 16u32);
        let frame = Frame {
            keyframe: true,
            width: w,
            height: h,
            sample_aspect_ratio: (0, 0),
            planes: vec![
                patterned_plane(w, h, 0),
                patterned_plane(w, h, 1),
                patterned_plane(w, h, 2),
            ],
        };

        let enc = Encoder::new(params).expect("encoder");
        let bytes = enc.encode_frame(&frame, true, w, h).expect("encode");
        let cfg = enc.configuration_record().expect("config record");

        let mut dec = Decoder::from_configuration_record(&cfg).expect("decoder");
        let decoded = dec.decode_frame(&bytes, w, h).expect("decode");

        assert!(decoded.keyframe);
        assert_eq!(decoded.planes, frame.planes, "round-trip mismatch");
    }
}
