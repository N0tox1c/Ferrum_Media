use crate::bitstream::reader::BitReader;
use crate::config;
use crate::error::{Error, Result};
use crate::frame::{Frame, Plane};
use crate::geometry;
use crate::params::Parameters;
use crate::range::coder::RangeDecoder;
use crate::range::state::StateTransition;
use crate::slice::{self, SliceHeader};

#[derive(Debug, Clone, Default)]
pub struct Decoder {
    params: Option<Parameters>,
    transition: Option<StateTransition>,
    config_record_present: bool,
}

impl Decoder {
    pub fn new() -> Self {
        Decoder {
            params: None,
            transition: None,
            config_record_present: false,
        }
    }

    pub fn from_configuration_record(bytes: &[u8]) -> Result<Self> {
        let params = config::parse(bytes)?;
        let transition = params.state_transition();
        Ok(Decoder {
            params: Some(params),
            transition: Some(transition),
            config_record_present: true,
        })
    }

    /// Bounded configured v3 single-slice YUV420p8 range-default profile.
    /// CRC precedes parsing; arithmetic parsing budgets remain fixed by the
    /// quant-table and context caps in Parameters::read.
    pub fn from_configuration_record_v3_420p8(bytes: &[u8]) -> Result<Self> {
        Self::from_configuration_record_v3_profile(bytes,8,1,1,1,0,false)
    }
    pub fn from_configuration_record_v3_422p10(bytes: &[u8]) -> Result<Self> {
        Self::from_configuration_record_v3_profile(bytes,10,1,0,1,0,false)
    }
    pub fn from_configuration_record_v3_420p10(bytes: &[u8]) -> Result<Self> {
        Self::from_configuration_record_v3_profile(bytes,10,1,1,1,0,false)
    }
    pub fn from_configuration_record_v3_444p16(bytes: &[u8]) -> Result<Self> {
        Self::from_configuration_record_v3_profile(bytes,16,0,0,1,0,false)
    }
    pub fn from_configuration_record_v3_420p8_grid2(bytes: &[u8]) -> Result<Self> {
        Self::from_configuration_record_v3_profile(bytes,8,1,1,2,0,false)
    }
    pub fn from_configuration_record_v3_420p10_grid2(bytes: &[u8]) -> Result<Self> {
        Self::from_configuration_record_v3_profile(bytes,10,1,1,2,0,false)
    }
    pub fn from_configuration_record_v3_422p10_grid2(bytes: &[u8]) -> Result<Self> {
        Self::from_configuration_record_v3_profile(bytes,10,1,0,2,0,false)
    }
    pub fn from_configuration_record_v3_444p16_grid2(bytes: &[u8]) -> Result<Self> {
        Self::from_configuration_record_v3_profile(bytes,16,0,0,2,0,false)
    }
    pub fn from_configuration_record_v3_rgb8_grid2(bytes: &[u8]) -> Result<Self> {
        Self::from_configuration_record_v3_profile(bytes,8,0,0,2,1,false)
    }
    pub fn from_configuration_record_v3_rgba8_grid2(bytes: &[u8]) -> Result<Self> {
        Self::from_configuration_record_v3_profile(bytes,8,0,0,2,1,true)
    }
    fn from_configuration_record_v3_profile(bytes: &[u8],depth:u32,horizontal:u32,vertical:u32,grid:u32,colorspace:u32,alpha:bool) -> Result<Self> {
        if !(4..=1024).contains(&bytes.len()) || !crate::crc::verify(bytes, 0) {
            return Err(Error::InvalidBitstream("Ferrum FFV1 v3 configuration extent or CRC"));
        }
        let params = config::parse(bytes)?;
        let mut cfg_dec=RangeDecoder::new(&bytes[..bytes.len()-4],StateTransition::default_tables());
        let params2=Parameters::read(&mut cfg_dec)?;
        let region=bytes.len()-4;
        if params!=params2 || cfg_dec.read_pos()>region+1 || cfg_dec.read_pos()+2<region {
            return Err(Error::InvalidBitstream("Ferrum FFV1 v3 configuration arithmetic extent"));
        }
        params.validate()?;
        if params.version != 3 || params.micro_version != 4 ||
            params.coder_type != 1 || params.colorspace_type != colorspace ||
            params.bits_per_raw_sample != depth || !params.chroma_planes ||
            params.log2_h_chroma_subsample != horizontal || params.log2_v_chroma_subsample != vertical ||
            params.extra_plane != alpha || params.num_h_slices != grid || params.num_v_slices != grid ||
            params.ec != 1 || params.initial_states.iter().any(|s|s.is_some()) {
            return Err(Error::Unsupported("Ferrum FFV1 v3 negotiated slice-grid range-default negotiated YUV CRC only"));
        }
        let transition = params.state_transition();
        Ok(Self{params:Some(params),transition:Some(transition),config_record_present:true})
    }

    pub fn decode_configured_v3_420p8_keyframe(&mut self, data:&[u8], width:u32, height:u32) -> Result<Frame>{
        self.decode_configured_v3_profile_keyframe(data,width,height,8,1,1,1,0,false)
    }
    pub fn decode_configured_v3_422p10_keyframe(&mut self, data:&[u8], width:u32, height:u32) -> Result<Frame>{
        self.decode_configured_v3_profile_keyframe(data,width,height,10,1,0,1,0,false)
    }
    pub fn decode_configured_v3_420p10_keyframe(&mut self, data:&[u8], width:u32, height:u32) -> Result<Frame>{
        self.decode_configured_v3_profile_keyframe(data,width,height,10,1,1,1,0,false)
    }
    pub fn decode_configured_v3_444p16_keyframe(&mut self, data:&[u8], width:u32, height:u32) -> Result<Frame>{
        self.decode_configured_v3_profile_keyframe(data,width,height,16,0,0,1,0,false)
    }
    pub fn decode_configured_v3_420p8_grid2_keyframe(&mut self, data:&[u8], width:u32, height:u32) -> Result<Frame>{
        self.decode_configured_v3_profile_keyframe(data,width,height,8,1,1,2,0,false)
    }
    pub fn decode_configured_v3_420p10_grid2_keyframe(&mut self, data:&[u8], width:u32, height:u32) -> Result<Frame>{
        self.decode_configured_v3_profile_keyframe(data,width,height,10,1,1,2,0,false)
    }
    pub fn decode_configured_v3_422p10_grid2_keyframe(&mut self, data:&[u8], width:u32, height:u32) -> Result<Frame>{
        self.decode_configured_v3_profile_keyframe(data,width,height,10,1,0,2,0,false)
    }
    pub fn decode_configured_v3_444p16_grid2_keyframe(&mut self, data:&[u8], width:u32, height:u32) -> Result<Frame>{
        self.decode_configured_v3_profile_keyframe(data,width,height,16,0,0,2,0,false)
    }
    pub fn decode_configured_v3_rgb8_grid2_keyframe(&mut self, data:&[u8], width:u32, height:u32) -> Result<Frame>{
        self.decode_configured_v3_profile_keyframe(data,width,height,8,0,0,2,1,false)
    }
    pub fn decode_configured_v3_rgba8_grid2_keyframe(&mut self, data:&[u8], width:u32, height:u32) -> Result<Frame>{
        self.decode_configured_v3_profile_keyframe(data,width,height,8,0,0,2,1,true)
    }
    fn decode_configured_v3_profile_keyframe(&mut self, data:&[u8], width:u32, height:u32, depth:u32,horizontal:u32,vertical:u32,grid:u32,colorspace:u32,alpha:bool) -> Result<Frame>{
        geometry::check_dimensions(width,height)?;
        if (grid==2 && (width%4!=0 || height%4!=0)) || u64::from(width)*u64::from(height)>1_048_576 || !(9..=4*1024*1024).contains(&data.len()) ||
            !self.config_record_present || !self.params.as_ref().is_some_and(|p|p.version==3&&p.micro_version==4&&p.coder_type==1&&p.colorspace_type==colorspace&&p.bits_per_raw_sample==depth&&p.chroma_planes&&p.log2_h_chroma_subsample==horizontal&&p.log2_v_chroma_subsample==vertical&&p.extra_plane==alpha&&p.num_h_slices==grid&&p.num_v_slices==grid&&p.ec==1&&p.initial_states.iter().all(|s|s.is_none())){
            return Err(Error::Unsupported("Ferrum FFV1 v3 keyframe profile or packet extent"));
        }
        self.decode_configured(data,width,height,true)
    }

    pub fn parameters(&self) -> Option<&Parameters> {
        self.params.as_ref()
    }

    pub fn decode_frame(&mut self, data: &[u8], width: u32, height: u32) -> Result<Frame> {
        geometry::check_dimensions(width, height)?;
        if self.config_record_present {
            self.decode_configured(data, width, height, false)
        } else {
            self.decode_embedded(data, width, height, false)
        }
    }

    /// Strict bounded independent legacy keyframe profile used by Ferrum.
    pub fn decode_embedded_420p8_keyframe(&mut self, data: &[u8], width: u32, height: u32) -> Result<Frame> {
        geometry::check_dimensions(width,height)?;
        if u64::from(width)*u64::from(height)>1_048_576 || data.len()>4*1024*1024 || data.len()<2 || self.config_record_present {
            return Err(Error::InvalidArgument("Ferrum FFV1 frame/packet extent"));
        }
        self.decode_embedded(data,width,height,true)
    }

    fn decode_embedded(&mut self, data: &[u8], width: u32, height: u32, strict: bool) -> Result<Frame> {
        let mut dec = RangeDecoder::new(data, StateTransition::default_tables());
        let mut keystate = 128u8;
        let keyframe = dec.get_rac(&mut keystate);
        if strict && !keyframe { return Err(Error::Unsupported("Ferrum FFV1 independent keyframes only")); }

        if keyframe {
            let params = Parameters::read_profile(&mut dec, strict)?;
            if strict {params.validate()?;}
            if params.version >= 3 {
                return Err(Error::InvalidBitstream(
                    "version >= 3 requires a Configuration Record",
                ));
            }
            if params.colorspace_type > 1 {
                return Err(Error::Unsupported("unknown colorspace_type"));
            }
            self.transition = Some(params.state_transition());
            self.params = Some(params);
        } else if self.params.is_none() {
            return Err(Error::InvalidBitstream(
                "first frame is not a keyframe; no parameters available",
            ));
        }

        let params = self.params.as_ref().expect("params set above");
        let transition = self.transition.as_ref().expect("transition set above");

        dec.set_transition(transition.clone());

        let mut planes = self.build_planes(params, width, height);

        let header = SliceHeader::whole_frame(params);

        let slice_planes = if params.coder_type == 0 {
            let golomb_start = dec.bytes_consumed() - 1;
            let mut reader = BitReader::new(&data[golomb_start..]);
            slice::decode_content_golomb(&mut reader, params, &header, width, height)?
        } else {
            slice::decode_content_range(&mut dec, params, &header, width, height)?
        };
        if strict && dec.read_pos() > data.len()+1 {
            return Err(Error::InvalidBitstream("Ferrum FFV1 truncated range-coded frame"));
        }
        place_slice(&mut planes, &slice_planes);

        Ok(Frame {
            keyframe,
            width,
            height,
            sample_aspect_ratio: (0, 0),
            planes,
        })
    }

    fn build_planes(&self, params: &Parameters, width: u32, height: u32) -> Vec<Plane> {
        (0..params.primary_color_count())
            .map(|p| {
                let w = geometry::plane_pixel_width(
                    width,
                    p,
                    params.chroma_planes,
                    params.log2_h_chroma_subsample,
                );
                let h = geometry::plane_pixel_height(
                    height,
                    p,
                    params.chroma_planes,
                    params.log2_v_chroma_subsample,
                );
                Plane::zeroed(w, h)
            })
            .collect()
    }

    fn decode_configured(&mut self, data: &[u8], width: u32, height: u32, strict:bool) -> Result<Frame> {
        let params = self.params.as_ref().expect("configured decoder has params");
        let transition = self
            .transition
            .as_ref()
            .expect("configured decoder has transition")
            .clone();

        if params.colorspace_type > 1 {
            return Err(Error::Unsupported("unknown colorspace_type"));
        }

        if params.num_h_slices > width || params.num_v_slices > height {
            return Err(Error::InvalidBitstream(
                "slice count exceeds frame dimensions",
            ));
        }
        let n_slices = (params.num_h_slices as usize) * (params.num_v_slices as usize);
        let footer = slice::footer_size(params.ec);
        let ranges = slice_ranges(data, n_slices, footer)?;

        let mut planes = self.build_planes(params, width, height);

        let mut keyframe = false;
        let mut sample_aspect_ratio = (0u32, 0u32);
        let mut picture_structure=0u32;
        for (si, &(start, end)) in ranges.iter().enumerate() {
            let slice_bytes = &data[start..end];
            slice::verify_slice_crc(slice_bytes, params.ec, params.version)?;
            slice::read_footer_fields(slice_bytes, params.ec)?;
            if strict && slice_bytes[slice_bytes.len()-5]!=0{return Err(Error::InvalidBitstream("Ferrum FFV1 slice error status"));}
            let content_end = end - footer;

            let (range_region_start, mut dec) = if si == 0 {
                (
                    0,
                    RangeDecoder::new(&data[..content_end], transition.clone()),
                )
            } else {
                (
                    start,
                    RangeDecoder::new(&data[start..content_end], transition.clone()),
                )
            };

            if si == 0 {
                let mut keystate = 128u8;
                keyframe = dec.get_rac(&mut keystate);
            }

            let header = SliceHeader::read(&mut dec, params)?;
            if strict && (!keyframe || header.slice_x!=(si as u32%params.num_h_slices) || header.slice_y!=(si as u32/params.num_h_slices) ||
                header.slice_width!=1 || header.slice_height!=1 || !matches!(header.picture_structure,0|3) ||
                !(header.sar_num==0 || header.sar_den==0 || (header.sar_num,header.sar_den)==(1,1))) {
                return Err(Error::Unsupported("Ferrum FFV1 complete independent keyframe required"));
            }
            let sar=if header.sar_num==0 || header.sar_den==0 {(0,0)}else{(header.sar_num,header.sar_den)};
            if si==0{sample_aspect_ratio=sar;picture_structure=header.picture_structure;}
            else if strict && (sample_aspect_ratio!=sar || picture_structure!=header.picture_structure) {
                return Err(Error::Unsupported("Ferrum FFV1 inconsistent slice presentation metadata"));
            }

            let slice_planes = if params.coder_type == 0 {
                if params.version > 3 || (params.version == 3 && params.micro_version > 1) {
                    let mut sentinel = 129u8;
                    dec.get_rac(&mut sentinel);
                }
                let golomb_start = range_region_start + dec.bytes_consumed() - 1;
                let mut reader = BitReader::new(&data[golomb_start..content_end]);
                slice::decode_content_golomb(&mut reader, params, &header, width, height)?
            } else {
                let sp = slice::decode_content_range(&mut dec, params, &header, width, height)?;
                let mut sentinel = 129u8;
                dec.get_rac(&mut sentinel);
                let region = content_end - range_region_start;
                if dec.read_pos() > region + 1 {
                    return Err(Error::InvalidBitstream(
                        "range-coded slice overruns its region (truncated termination)",
                    ));
                }
                sp
            };

            place_slice(&mut planes, &slice_planes);
        }

        Ok(Frame {
            keyframe,
            width,
            height,
            sample_aspect_ratio,
            planes,
        })
    }
}

fn place_slice(planes: &mut [Plane], slice_planes: &[slice::SlicePlane]) {
    for (p, sp) in slice_planes.iter().enumerate() {
        let plane = &mut planes[p];
        for sy in 0..sp.height {
            for sx in 0..sp.width {
                let v = sp.samples[(sy * sp.width + sx) as usize];
                plane.set(sp.offset_x + sx, sp.offset_y + sy, v as u16);
            }
        }
    }
}

fn slice_ranges(data: &[u8], n_slices: usize, footer: usize) -> Result<Vec<(usize, usize)>> {
    let total = data.len();
    let mut pos = total;
    let cap = n_slices.min(total / footer.max(1) + 1);
    let mut sizes_rev = Vec::with_capacity(cap);
    for _ in 0..n_slices {
        if pos < footer {
            return Err(Error::InvalidBitstream("slice layout underflows frame"));
        }
        let footer_start = pos - footer;
        let content_size = slice::read_slice_size(&data[footer_start..footer_start + 3]) as usize;
        let size = content_size + footer;
        if size > pos {
            return Err(Error::InvalidBitstream("invalid slice_size"));
        }
        sizes_rev.push(size);
        pos -= size;
    }
    if pos != 0 {
        return Err(Error::InvalidBitstream("slices do not tile the frame"));
    }

    let mut ranges = Vec::with_capacity(n_slices);
    let mut start = 0;
    for size in sizes_rev.into_iter().rev() {
        ranges.push((start, start + size));
        start += size;
    }
    Ok(ranges)
}
