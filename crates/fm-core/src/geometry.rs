//! Exact display geometry for the visible rectangle. No pixel or chroma planes are
//! cropped, rephased, resampled, or rotated. Display ratio is not an output pixel size.
use crate::frame::VideoFrame;
use crate::video_meta::{Orientation, QuarterTurn, SampleAspectRatio};
use crate::{ErrorKind, MediaError, Result};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DisplayAspectRatio {
    width: u128,
    height: u128,
}

impl DisplayAspectRatio {
    pub const fn terms(self) -> (u128, u128) { (self.width, self.height) }

    /// Use visible sample counts, not coded size. No square-pixel or identity
    /// assumption: absent SAR yields None; absent orientation yields None unless
    /// all eight supported orientations have the same aspect (a physical square).
    pub fn from_visible_size(
        width: usize, height: usize, sar: Option<SampleAspectRatio>, orientation: Option<Orientation>,
    ) -> Result<Option<Self>> {
        if width == 0 || height == 0 {
            return Err(MediaError::new(ErrorKind::InvalidData, "empty visible extent"));
        }
        let Some(sar) = sar else { return Ok(None) };
        let (sw, sh) = sar.terms();
        let over = || MediaError::new(ErrorKind::Overflow, "display aspect product overflow");
        let w = (width as u128).checked_mul(u128::from(sw)).ok_or_else(over)?;
        let h = (height as u128).checked_mul(u128::from(sh)).ok_or_else(over)?;
        let (w, h) = match orientation.map(|o| o.clockwise) {
            Some(QuarterTurn::R90 | QuarterTurn::R270) => (h, w),
            Some(QuarterTurn::R0 | QuarterTurn::R180) => (w, h),
            None if w == h => return Ok(Some(Self { width: 1, height: 1 })),
            None => return Ok(None),
        };
        let (mut a, mut b) = (w, h);
        while b != 0 { (a, b) = (b, a % b); }
        Ok(Some(Self { width: w/a, height: h/a }))
    }
}

impl VideoFrame {
    /// Presentation metadata only; orientation is applied after SAR, and reflection
    /// does not affect length. The validated frame's backing store stays unchanged.
    pub fn display_aspect_ratio(&self) -> Result<Option<DisplayAspectRatio>> {
        let v = self.desc().visible;
        let p = self.presentation();
        DisplayAspectRatio::from_visible_size(v.width, v.height,
            p.and_then(|m| m.sample_aspect), p.and_then(|m| m.orientation))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn angle(q: QuarterTurn, mirror_left_right: bool) -> Orientation {
        Orientation { mirror_left_right, clockwise: q }
    }

    #[test]
    fn anamorphic_display_then_rotation_in_all_eight_orientations() {
        let sar = Some(SampleAspectRatio::new(16, 15).unwrap());
        for (q, expected) in [(QuarterTurn::R0,(4,3)),(QuarterTurn::R90,(3,4)),
                              (QuarterTurn::R180,(4,3)),(QuarterTurn::R270,(3,4))] {
            for mirror in [false,true] {
                let r = DisplayAspectRatio::from_visible_size(720,576,sar,Some(angle(q,mirror)));
                assert_eq!(r.unwrap().unwrap().terms(), expected);
            }
        }
    }

    #[test]
    fn absent_fields_are_not_defaults() {
        let sar = Some(SampleAspectRatio::new(2,1).unwrap());
        let calc = DisplayAspectRatio::from_visible_size;
        assert_eq!(calc(4,4,sar,None).unwrap(),None);
        assert_eq!(calc(4,8,sar,None).unwrap().unwrap().terms(),(1,1));
        assert_eq!(calc(4,4,None,Some(angle(QuarterTurn::R0,false))).unwrap(),None);
        assert_eq!(calc(0,8,None,None).unwrap_err().kind,ErrorKind::InvalidData);
        assert_eq!(calc(8,0,None,None).unwrap_err().kind,ErrorKind::InvalidData);
    }

    #[test]
    fn maximum_host_extents_do_not_wrap_or_round_to_float() {
        let sar = Some(SampleAspectRatio::new(u32::MAX,1).unwrap());
        let r = DisplayAspectRatio::from_visible_size(usize::MAX,1,sar,Some(angle(QuarterTurn::R90,true)));
        assert_eq!(r.unwrap().unwrap().terms(),(1,(usize::MAX as u128)*u128::from(u32::MAX)));
    }

    #[test]
    fn validated_frame_uses_visible_geometry_without_touching_pixels() {
        use crate::frame::{ColorInfo,ColorRange,Matrix,PixelFormat,PlaneLayout,Primaries,Rect,Transfer,VideoDesc};
        use crate::video_meta::VideoPresentation;
        use crate::{Epoch,MemoryBudget,SharedBytes,StreamId};
        let desc = VideoDesc { width:8,height:8,visible:Rect{x:1,y:1,width:6,height:4},
            format:PixelFormat::Gray8,color:ColorInfo{matrix:Matrix::Unspecified,range:ColorRange::Unspecified,
            primaries:Primaries::Unspecified,transfer:Transfer::Unspecified} };
        let data=SharedBytes::copy_from_slice(&MemoryBudget::new(64),&[7;64]).unwrap();
        let f=VideoFrame::new(StreamId(1),Epoch(0),None,desc,vec![PlaneLayout{offset:0,stride:8,row_bytes:8,rows:8}],data).unwrap();
        assert_eq!(f.display_aspect_ratio().unwrap(),None);
        let f=f.with_presentation(VideoPresentation{sample_aspect:Some(SampleAspectRatio::new(8,9).unwrap()),
            orientation:Some(angle(QuarterTurn::R90,false)),..Default::default()}).unwrap();
        assert_eq!(f.display_aspect_ratio().unwrap().unwrap().terms(),(3,4));
        assert_eq!(f.row(0,0).unwrap(),&[7;8]); // Still an 8-byte coded row.
    }
}
