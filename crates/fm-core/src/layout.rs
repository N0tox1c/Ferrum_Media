//! Canonical, tight CPU storage descriptors. No allocator, codec, color conversion, or hardware/tiled/bitpacked layouts.
use crate::{ErrorKind, MediaError, Result};
fn bad(msg:&'static str)->MediaError { MediaError::new(ErrorKind::InvalidData,msg) }
fn over()->MediaError { MediaError::new(ErrorKind::Overflow,"host format extent overflow") }
fn mul(a:usize,b:usize)->Result<usize>{a.checked_mul(b).ok_or_else(over)}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum Endian { SingleByte, Little, Big }
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum Number { Unsigned, Signed, IeeeFloat }
/// A lane is one stored component. For P010 bits 15..6 are significant; for YUV420P10LE bits 9..0 are significant.
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct Lane { pub bytes:u8, pub valid_bits:u8, pub low_padding_bits:u8, pub endian:Endian, pub number:Number }
const fn lane(bytes:u8,bits:u8,pad:u8,endian:Endian,number:Number)->Lane{Lane{bytes,valid_bits:bits,low_padding_bits:pad,endian,number}}
const U8:Lane=lane(1,8,0,Endian::SingleByte,Number::Unsigned);
const U16:Lane=lane(2,16,0,Endian::Little,Number::Unsigned);
const LOW10:Lane=lane(2,10,0,Endian::Little,Number::Unsigned);
const HIGH10:Lane=lane(2,10,6,Endian::Little,Number::Unsigned);
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum Components { Gray, Y, Cb, Cr, Alpha, CbCr, CrCb, Rgb, Bgr, Rgba, Bgra }
impl Components { pub const fn lanes(self)->usize {match self {Self::Rgb|Self::Bgr=>3,Self::Rgba|Self::Bgra=>4,Self::CbCr|Self::CrCb=>2,_=>1}} }
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum Grid { Full, HalfX, HalfXY, QuarterX, QuarterXY }
impl Grid { fn dimensions(self,w:usize,h:usize)->(usize,usize){match self {Self::Full=>(w,h),Self::HalfX=>(w.div_ceil(2),h),Self::HalfXY=>(w.div_ceil(2),h.div_ceil(2)),Self::QuarterX=>(w.div_ceil(4),h),Self::QuarterXY=>(w.div_ceil(4),h.div_ceil(4))}} }
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct PlaneDesc { components:Components, grid:Grid, lane:Lane }
const fn plane(components:Components,grid:Grid,lane:Lane)->PlaneDesc{PlaneDesc{components,grid,lane}}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct PlaneShape { pub groups_wide:usize, pub rows:usize, pub row_bytes:usize, pub tight_bytes:usize }
impl PlaneDesc {
    pub const fn components(self)->Components{self.components}
    pub const fn grid(self)->Grid{self.grid}
    pub const fn lane(self)->Lane{self.lane}
    pub fn shape(self,width:usize,height:usize)->Result<PlaneShape>{
        if width==0||height==0{return Err(bad("zero image dimension"))}
        let (groups_wide,rows)=self.grid.dimensions(width,height);
        let bpg=mul(self.components.lanes(),usize::from(self.lane.bytes))?;
        let row_bytes=mul(groups_wide,bpg)?;
        Ok(PlaneShape{groups_wide,rows,row_bytes,tight_bytes:mul(row_bytes,rows)?})
    }
}
use Components as C;use Grid as G;
const GREY8:&[PlaneDesc]=&[plane(C::Gray,G::Full,U8)];
const GREY10:&[PlaneDesc]=&[plane(C::Gray,G::Full,LOW10)];
const GREY12:&[PlaneDesc]=&[plane(C::Gray,G::Full,lane(2,12,0,Endian::Little,Number::Unsigned))];
const GREY16:&[PlaneDesc]=&[plane(C::Gray,G::Full,U16)];
const RGB:&[PlaneDesc]=&[plane(C::Rgb,G::Full,U8)];
const BGR:&[PlaneDesc]=&[plane(C::Bgr,G::Full,U8)];
const RGBA:&[PlaneDesc]=&[plane(C::Rgba,G::Full,U8)];
const BGRA:&[PlaneDesc]=&[plane(C::Bgra,G::Full,U8)];
const fn yuv(g:Grid,l:Lane)->[PlaneDesc;3]{[plane(C::Y,G::Full,l),plane(C::Cb,g,l),plane(C::Cr,g,l)]}
const Y411:[PlaneDesc;3]=yuv(G::QuarterX,U8);
const Y410:[PlaneDesc;3]=yuv(G::QuarterXY,U8);
const Y420:[PlaneDesc;3]=yuv(G::HalfXY,U8);const Y422:[PlaneDesc;3]=yuv(G::HalfX,U8);const Y444:[PlaneDesc;3]=yuv(G::Full,U8);
const Y420_10:[PlaneDesc;3]=yuv(G::HalfXY,LOW10);const Y420_16:[PlaneDesc;3]=yuv(G::HalfXY,U16);
const NV12:&[PlaneDesc]=&[plane(C::Y,G::Full,U8),plane(C::CbCr,G::HalfXY,U8)];
const NV21:&[PlaneDesc]=&[plane(C::Y,G::Full,U8),plane(C::CrCb,G::HalfXY,U8)];
const P010:&[PlaneDesc]=&[plane(C::Y,G::Full,HIGH10),plane(C::CbCr,G::HalfXY,HIGH10)];
const X_GRAY16BE: &[PlaneDesc] = &[plane(C::Gray,G::Full,lane(2,16,0,Endian::Big,Number::Unsigned))];
const X_RGB48LE: &[PlaneDesc] = &[plane(C::Rgb,G::Full,lane(2,16,0,Endian::Little,Number::Unsigned))];
const X_RGB48BE: &[PlaneDesc] = &[plane(C::Rgb,G::Full,lane(2,16,0,Endian::Big,Number::Unsigned))];
const X_RGBA64LE: &[PlaneDesc] = &[plane(C::Rgba,G::Full,lane(2,16,0,Endian::Little,Number::Unsigned))];
const X_RGBA64BE: &[PlaneDesc] = &[plane(C::Rgba,G::Full,lane(2,16,0,Endian::Big,Number::Unsigned))];
const X_YUV420P10BE: &[PlaneDesc] = &[plane(C::Y,G::Full,lane(2,10,0,Endian::Big,Number::Unsigned)), plane(C::Cb,G::HalfXY,lane(2,10,0,Endian::Big,Number::Unsigned)), plane(C::Cr,G::HalfXY,lane(2,10,0,Endian::Big,Number::Unsigned))];
const X_YUV420P12LE: &[PlaneDesc] = &[plane(C::Y,G::Full,lane(2,12,0,Endian::Little,Number::Unsigned)), plane(C::Cb,G::HalfXY,lane(2,12,0,Endian::Little,Number::Unsigned)), plane(C::Cr,G::HalfXY,lane(2,12,0,Endian::Little,Number::Unsigned))];
const X_YUV420P12BE: &[PlaneDesc] = &[plane(C::Y,G::Full,lane(2,12,0,Endian::Big,Number::Unsigned)), plane(C::Cb,G::HalfXY,lane(2,12,0,Endian::Big,Number::Unsigned)), plane(C::Cr,G::HalfXY,lane(2,12,0,Endian::Big,Number::Unsigned))];
const X_YUV420P16BE: &[PlaneDesc] = &[plane(C::Y,G::Full,lane(2,16,0,Endian::Big,Number::Unsigned)), plane(C::Cb,G::HalfXY,lane(2,16,0,Endian::Big,Number::Unsigned)), plane(C::Cr,G::HalfXY,lane(2,16,0,Endian::Big,Number::Unsigned))];
const X_YUV422P10LE: &[PlaneDesc] = &[plane(C::Y,G::Full,lane(2,10,0,Endian::Little,Number::Unsigned)), plane(C::Cb,G::HalfX,lane(2,10,0,Endian::Little,Number::Unsigned)), plane(C::Cr,G::HalfX,lane(2,10,0,Endian::Little,Number::Unsigned))];
const X_YUV422P10BE: &[PlaneDesc] = &[plane(C::Y,G::Full,lane(2,10,0,Endian::Big,Number::Unsigned)), plane(C::Cb,G::HalfX,lane(2,10,0,Endian::Big,Number::Unsigned)), plane(C::Cr,G::HalfX,lane(2,10,0,Endian::Big,Number::Unsigned))];
const X_YUV444P12LE: &[PlaneDesc] = &[plane(C::Y,G::Full,lane(2,12,0,Endian::Little,Number::Unsigned)), plane(C::Cb,G::Full,lane(2,12,0,Endian::Little,Number::Unsigned)), plane(C::Cr,G::Full,lane(2,12,0,Endian::Little,Number::Unsigned))];
const X_YUV444P12BE: &[PlaneDesc] = &[plane(C::Y,G::Full,lane(2,12,0,Endian::Big,Number::Unsigned)), plane(C::Cb,G::Full,lane(2,12,0,Endian::Big,Number::Unsigned)), plane(C::Cr,G::Full,lane(2,12,0,Endian::Big,Number::Unsigned))];
const X_YUV444P16LE: &[PlaneDesc] = &[plane(C::Y,G::Full,lane(2,16,0,Endian::Little,Number::Unsigned)), plane(C::Cb,G::Full,lane(2,16,0,Endian::Little,Number::Unsigned)), plane(C::Cr,G::Full,lane(2,16,0,Endian::Little,Number::Unsigned))];
const X_YUV444P16BE: &[PlaneDesc] = &[plane(C::Y,G::Full,lane(2,16,0,Endian::Big,Number::Unsigned)), plane(C::Cb,G::Full,lane(2,16,0,Endian::Big,Number::Unsigned)), plane(C::Cr,G::Full,lane(2,16,0,Endian::Big,Number::Unsigned))];
const X_YUVA420P8: &[PlaneDesc] = &[plane(C::Y,G::Full,U8), plane(C::Cb,G::HalfXY,U8), plane(C::Cr,G::HalfXY,U8), plane(C::Alpha,G::Full,U8)];
const X_YUVA420P10LE: &[PlaneDesc] = &[plane(C::Y,G::Full,lane(2,10,0,Endian::Little,Number::Unsigned)), plane(C::Cb,G::HalfXY,lane(2,10,0,Endian::Little,Number::Unsigned)), plane(C::Cr,G::HalfXY,lane(2,10,0,Endian::Little,Number::Unsigned)), plane(C::Alpha,G::Full,lane(2,10,0,Endian::Little,Number::Unsigned))];
const X_YUVA444P16LE: &[PlaneDesc] = &[plane(C::Y,G::Full,lane(2,16,0,Endian::Little,Number::Unsigned)), plane(C::Cb,G::Full,lane(2,16,0,Endian::Little,Number::Unsigned)), plane(C::Cr,G::Full,lane(2,16,0,Endian::Little,Number::Unsigned)), plane(C::Alpha,G::Full,lane(2,16,0,Endian::Little,Number::Unsigned))];
const X_P016LE: &[PlaneDesc] = &[plane(C::Y,G::Full,lane(2,16,0,Endian::Little,Number::Unsigned)), plane(C::CbCr,G::HalfXY,lane(2,16,0,Endian::Little,Number::Unsigned))];
const X_YUVA420P10BE: &[PlaneDesc] = &[plane(C::Y,G::Full,lane(2,10,0,Endian::Big,Number::Unsigned)), plane(C::Cb,G::HalfXY,lane(2,10,0,Endian::Big,Number::Unsigned)), plane(C::Cr,G::HalfXY,lane(2,10,0,Endian::Big,Number::Unsigned)), plane(C::Alpha,G::Full,lane(2,10,0,Endian::Big,Number::Unsigned))];
const X_YUVA444P16BE: &[PlaneDesc] = &[plane(C::Y,G::Full,lane(2,16,0,Endian::Big,Number::Unsigned)), plane(C::Cb,G::Full,lane(2,16,0,Endian::Big,Number::Unsigned)), plane(C::Cr,G::Full,lane(2,16,0,Endian::Big,Number::Unsigned)), plane(C::Alpha,G::Full,lane(2,16,0,Endian::Big,Number::Unsigned))];
const X_P016BE: &[PlaneDesc] = &[plane(C::Y,G::Full,lane(2,16,0,Endian::Big,Number::Unsigned)), plane(C::CbCr,G::HalfXY,lane(2,16,0,Endian::Big,Number::Unsigned))];
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum PixelId {
    Gray8,
    Gray16Le,
    Rgb24,
    Bgr24,
    Rgba8,
    Bgra8,
    Yuv420p8,
    Yuv422p8,
    Yuv444p8,
    Nv12,
    Nv21,
    Yuv420p10Le,
    Yuv420p16Le,
    P010Le,
    Gray16Be,
    Rgb48Le,
    Rgb48Be,
    Rgba64Le,
    Rgba64Be,
    Yuv420p10Be,
    Yuv420p12Le,
    Yuv420p12Be,
    Yuv420p16Be,
    Yuv422p10Le,
    Yuv422p10Be,
    Yuv444p12Le,
    Yuv444p12Be,
    Yuv444p16Le,
    Yuv444p16Be,
    Yuva420p8,
    Yuva420p10Le,
    Yuva444p16Le,
    P016Le,
    Yuva420p10Be,
    Yuva444p16Be,
    P016Be,
    Gray10Le,
    Gray12Le,
    Yuv411p8,
    Yuv410p8,
}
impl PixelId {
    pub const MAX_PLANES:usize=4;
    pub const ALL:[Self;40]=[
        Self::Gray8,
        Self::Gray16Le,
        Self::Rgb24,
        Self::Bgr24,
        Self::Rgba8,
        Self::Bgra8,
        Self::Yuv420p8,
        Self::Yuv422p8,
        Self::Yuv444p8,
        Self::Nv12,
        Self::Nv21,
        Self::Yuv420p10Le,
        Self::Yuv420p16Le,
        Self::P010Le,
        Self::Gray16Be,
        Self::Rgb48Le,
        Self::Rgb48Be,
        Self::Rgba64Le,
        Self::Rgba64Be,
        Self::Yuv420p10Be,
        Self::Yuv420p12Le,
        Self::Yuv420p12Be,
        Self::Yuv420p16Be,
        Self::Yuv422p10Le,
        Self::Yuv422p10Be,
        Self::Yuv444p12Le,
        Self::Yuv444p12Be,
        Self::Yuv444p16Le,
        Self::Yuv444p16Be,
        Self::Yuva420p8,
        Self::Yuva420p10Le,
        Self::Yuva444p16Le,
        Self::P016Le,
        Self::Yuva420p10Be,
        Self::Yuva444p16Be,
        Self::P016Be,
        Self::Gray10Le,
        Self::Gray12Le,
        Self::Yuv411p8,
        Self::Yuv410p8,
    ];
    pub const fn planes(self)->&'static [PlaneDesc]{match self {
        Self::Gray8 => GREY8,
        Self::Gray16Le => GREY16,
        Self::Gray10Le => GREY10,
        Self::Gray12Le => GREY12,
        Self::Rgb24 => RGB,
        Self::Bgr24 => BGR,
        Self::Rgba8 => RGBA,
        Self::Bgra8 => BGRA,
        Self::Yuv420p8 => &Y420,
        Self::Yuv422p8 => &Y422,
        Self::Yuv444p8 => &Y444,
        Self::Yuv411p8 => &Y411,
        Self::Yuv410p8 => &Y410,
        Self::Nv12 => NV12,
        Self::Nv21 => NV21,
        Self::Yuv420p10Le => &Y420_10,
        Self::Yuv420p16Le => &Y420_16,
        Self::P010Le => P010,
        Self::Gray16Be => X_GRAY16BE,
        Self::Rgb48Le => X_RGB48LE,
        Self::Rgb48Be => X_RGB48BE,
        Self::Rgba64Le => X_RGBA64LE,
        Self::Rgba64Be => X_RGBA64BE,
        Self::Yuv420p10Be => X_YUV420P10BE,
        Self::Yuv420p12Le => X_YUV420P12LE,
        Self::Yuv420p12Be => X_YUV420P12BE,
        Self::Yuv420p16Be => X_YUV420P16BE,
        Self::Yuv422p10Le => X_YUV422P10LE,
        Self::Yuv422p10Be => X_YUV422P10BE,
        Self::Yuv444p12Le => X_YUV444P12LE,
        Self::Yuv444p12Be => X_YUV444P12BE,
        Self::Yuv444p16Le => X_YUV444P16LE,
        Self::Yuv444p16Be => X_YUV444P16BE,
        Self::Yuva420p8 => X_YUVA420P8,
        Self::Yuva420p10Le => X_YUVA420P10LE,
        Self::Yuva444p16Le => X_YUVA444P16LE,
        Self::P016Le => X_P016LE,
        Self::Yuva420p10Be => X_YUVA420P10BE,
        Self::Yuva444p16Be => X_YUVA444P16BE,
        Self::P016Be => X_P016BE,
    }}
    pub fn plane_shape(self,index:usize,width:usize,height:usize)->Result<PlaneShape>{self.planes().get(index).ok_or_else(||bad("plane index out of range"))?.shape(width,height)}
    pub fn tight_bytes(self,width:usize,height:usize)->Result<usize>{self.planes().iter().try_fold(0usize,|sum,p|sum.checked_add(p.shape(width,height)?.tight_bytes).ok_or_else(over))}
}
/// Byte-level storage descriptors, not conversion or DSP support. S24 uses exactly 3 bytes.
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum SampleId { U8, S16Le, S16Be, S24Le, S32Le, F32Le, F64Le, S64Le }
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum SamplePacking { Interleaved, Planar }
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct AudioShape { pub planes:usize, pub frame_stride_per_plane:usize, pub bytes_per_plane:usize, pub tight_bytes:usize }
impl SampleId {
    pub const ALL:[Self;8]=[Self::U8,Self::S16Le,Self::S16Be,Self::S24Le,Self::S32Le,Self::F32Le,Self::F64Le,Self::S64Le];
    pub const fn lane(self)->Lane{use Endian::{Big,Little};use Number::{IeeeFloat,Signed};match self {Self::U8=>U8,Self::S16Le=>lane(2,16,0,Little,Signed),Self::S16Be=>lane(2,16,0,Big,Signed),Self::S24Le=>lane(3,24,0,Little,Signed),Self::S32Le=>lane(4,32,0,Little,Signed),Self::F32Le=>lane(4,32,0,Little,IeeeFloat),Self::F64Le=>lane(8,64,0,Little,IeeeFloat),Self::S64Le=>lane(8,64,0,Little,Signed)}}
    pub fn shape(self,packing:SamplePacking,channels:usize,sample_frames:usize)->Result<AudioShape>{
        if channels==0||sample_frames==0{return Err(bad("zero channels or zero sample frames"))}
        let bytes=usize::from(self.lane().bytes);
        let (planes,frame_stride_per_plane)=match packing{SamplePacking::Planar=>(channels,bytes),SamplePacking::Interleaved=>(1,mul(bytes,channels)?)};
        let bytes_per_plane=mul(frame_stride_per_plane,sample_frames)?;
        Ok(AudioShape{planes,frame_stride_per_plane,bytes_per_plane,tight_bytes:mul(planes,bytes_per_plane)?})
    }
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test] fn packed_and_component_order(){
        assert_eq!(PixelId::Rgb24.plane_shape(0,7,3).unwrap(),PlaneShape{groups_wide:7,rows:3,row_bytes:21,tight_bytes:63});
        assert_eq!(PixelId::Bgra8.planes()[0].components(),C::Bgra);assert_eq!(PixelId::Gray16Le.tight_bytes(7,3).unwrap(),42);
    }
    #[test] fn odd_chroma_and_storage_bits(){
        assert_eq!(PixelId::Yuv420p8.tight_bytes(3,5).unwrap(),27);
        assert_eq!(PixelId::Yuv422p8.tight_bytes(3,5).unwrap(),35);assert_eq!(PixelId::Yuv444p8.tight_bytes(3,5).unwrap(),45);
        assert_eq!(PixelId::Nv12.plane_shape(1,3,5).unwrap(),PlaneShape{groups_wide:2,rows:3,row_bytes:4,tight_bytes:12});
        assert_eq!(PixelId::Nv21.planes()[1].components(),C::CrCb);assert_eq!(PixelId::P010Le.tight_bytes(3,5).unwrap(),54);
        assert_eq!(PixelId::P010Le.planes()[1].lane().low_padding_bits,6);assert_eq!(PixelId::Yuv420p10Le.planes()[1].lane().low_padding_bits,0);
        assert_eq!(PixelId::Yuv420p10Le.plane_shape(2,3,5).unwrap().row_bytes,4);assert_eq!(PixelId::P010Le.plane_shape(1,3,5).unwrap().row_bytes,8);
    }
    #[test] fn bounds_sum_and_product_overflow(){
        assert!(PixelId::Gray8.plane_shape(1,1,1).is_err());assert!(PixelId::Rgb24.tight_bytes(1,0).is_err());
        assert_eq!(PixelId::Rgba8.tight_bytes(usize::MAX,1).unwrap_err().kind,ErrorKind::Overflow);
        assert_eq!(PixelId::Gray8.tight_bytes(usize::MAX,2).unwrap_err().kind,ErrorKind::Overflow);
        assert_eq!(PixelId::Yuv444p8.tight_bytes(usize::MAX/2,1).unwrap_err().kind,ErrorKind::Overflow);
    }
    #[test] fn audio_frames_planes_and_endianness(){
        assert_eq!(SampleId::S24Le.shape(SamplePacking::Interleaved,2,7).unwrap(),AudioShape{planes:1,frame_stride_per_plane:6,bytes_per_plane:42,tight_bytes:42});
        assert_eq!(SampleId::S24Le.shape(SamplePacking::Planar,2,7).unwrap(),AudioShape{planes:2,frame_stride_per_plane:3,bytes_per_plane:21,tight_bytes:42});
        assert_eq!(SampleId::S16Be.lane().endian,Endian::Big);assert_eq!(SampleId::F64Le.lane().number,Number::IeeeFloat);
        assert!(SampleId::U8.shape(SamplePacking::Planar,0,1).is_err());assert!(SampleId::S16Le.shape(SamplePacking::Interleaved,1,0).is_err());
        assert_eq!(SampleId::F32Le.shape(SamplePacking::Planar,usize::MAX,1).unwrap_err().kind,ErrorKind::Overflow);
    }
    #[test] fn catalog_storage_invariants(){
        for f in PixelId::ALL {for p in f.planes(){let l=p.lane();assert!(l.valid_bits>0&&l.valid_bits+l.low_padding_bits<=l.bytes*8);assert!(p.shape(1,1).unwrap().row_bytes>0);}}
        for s in SampleId::ALL {let l=s.lane();assert_eq!(l.valid_bits,l.bytes*8);assert_eq!(s.shape(SamplePacking::Interleaved,1,1).unwrap().tight_bytes,usize::from(l.bytes));}
    }
    #[test] fn extended_layouts_match_independent_odd_size_table(){
        use PixelId::*;use Endian::{Big,Little,SingleByte};
        let tbl=[(Yuv410p8,SingleByte,8,19),(Yuv411p8,SingleByte,8,25),(Gray10Le,Little,10,30),(Gray12Le,Little,12,30),(Gray16Be,Big,16,30),(Rgb48Le,Little,16,90),(Rgb48Be,Big,16,90),(Rgba64Le,Little,16,120),(Rgba64Be,Big,16,120),(Yuv420p10Be,Big,10,54),(Yuv420p12Le,Little,12,54),(Yuv420p12Be,Big,12,54),(Yuv420p16Be,Big,16,54),(Yuv422p10Le,Little,10,70),(Yuv422p10Be,Big,10,70),(Yuv444p12Le,Little,12,90),(Yuv444p12Be,Big,12,90),(Yuv444p16Le,Little,16,90),(Yuv444p16Be,Big,16,90),(Yuva420p8,SingleByte,8,42),(Yuva420p10Le,Little,10,84),(Yuva420p10Be,Big,10,84),(Yuva444p16Le,Little,16,120),(Yuva444p16Be,Big,16,120),(P016Le,Little,16,54),(P016Be,Big,16,54)];
        assert_eq!(PixelId::ALL.len(),14+tbl.len());
        for (i,(f,end,bits,size)) in tbl.iter().copied().enumerate(){
            assert!(PixelId::ALL.contains(&f));assert!(tbl[..i].iter().all(|row|row.0!=f));assert_eq!(f.tight_bytes(3,5).unwrap(),size);
            for p in f.planes(){let l=p.lane();assert_eq!((l.endian,l.valid_bits,l.low_padding_bits,l.bytes),(end,bits,0,if bits==8{1}else{2}));}
        }
        assert_eq!(Yuv410p8.plane_shape(1,3,5).unwrap(),PlaneShape{groups_wide:1,rows:2,row_bytes:1,tight_bytes:2});
        assert_eq!(P016Be.planes()[1].components(),Components::CbCr);assert_eq!(P016Be.plane_shape(1,3,5).unwrap().row_bytes,8);
        assert_eq!(Yuva420p10Le.planes()[3].components(),Components::Alpha);assert_eq!(Yuva420p10Le.plane_shape(3,3,5).unwrap(),PlaneShape{groups_wide:3,rows:5,row_bytes:6,tight_bytes:30});
        assert_eq!(Rgb48Be.planes()[0].components(),Components::Rgb);assert_eq!(Rgba64Le.planes()[0].components(),Components::Rgba);
    }

}
