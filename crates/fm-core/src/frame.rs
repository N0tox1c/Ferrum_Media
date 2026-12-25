//! Immutable decoded frame contracts. Coded rows exclude stride padding.
use crate::{Epoch, ErrorKind, MediaError, Result, SharedBytes, StreamId, Timestamp};
use std::ops::Range;
use crate::packet::{MetadataEntry, PacketAnnotations, SideData};
use crate::video_meta::VideoPresentation;
fn invalid(s: &'static str)->MediaError { MediaError::new(ErrorKind::InvalidData,s) }
fn overflow()->MediaError { MediaError::new(ErrorKind::Overflow,"frame layout arithmetic overflow") }

pub use crate::layout::PixelId as PixelFormat;
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum Matrix { Unspecified, Rgb, Bt601, Bt709, Bt2020Nc }
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum ColorRange { Unspecified, Limited, Full }
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum Transfer { Unspecified, Srgb, Bt709, Pq, Hlg }
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum Primaries { Unspecified, Bt709, Bt2020 }
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct ColorInfo { pub matrix:Matrix, pub range:ColorRange, pub primaries:Primaries, pub transfer:Transfer }
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct Rect { pub x:usize, pub y:usize, pub width:usize, pub height:usize }
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct VideoDesc { pub width:usize, pub height:usize, pub visible:Rect, pub format:PixelFormat, pub color:ColorInfo }
/// Offset of logical row zero in a single backing buffer (also for negative strides).
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct PlaneLayout { pub offset:usize, pub stride:isize, pub row_bytes:usize, pub rows:usize }
impl PlaneLayout {
    fn row_range(self, row:usize)->Result<Range<usize>> {
        if row>=self.rows {return Err(invalid("plane row out of range"))}
        let delta=self.stride.unsigned_abs().checked_mul(row).ok_or_else(overflow)?;
        let start=(if self.stride<0 {self.offset.checked_sub(delta)} else {self.offset.checked_add(delta)}).ok_or_else(overflow)?;
        Ok(start..start.checked_add(self.row_bytes).ok_or_else(overflow)?)
    }
    fn span(self,len:usize)->Result<Range<usize>> {
        if self.rows==0 || self.row_bytes==0 || (self.rows>1 && self.stride.unsigned_abs()<self.row_bytes) {return Err(invalid("empty plane or overlapping rows"))}
        let first=self.row_range(0)?;let last=self.row_range(self.rows-1)?;
        let span=first.start.min(last.start)..first.end.max(last.end);
        if span.end>len {return Err(invalid("plane exceeds host buffer"))} Ok(span)
    }
}
impl VideoDesc {
    /// Storage-independent coded/visible rectangles; no host layout is inferred.
    pub(crate) fn validate_geometry(self) -> Result<()> {
        let v=self.visible;
        if self.width==0 || self.height==0 || v.width==0 || v.height==0 || v.x.checked_add(v.width).ok_or_else(overflow)? > self.width || v.y.checked_add(v.height).ok_or_else(overflow)? > self.height {return Err(invalid("invalid coded/visible rectangles"))}
        Ok(())
    }
    fn validate(self,planes:&[PlaneLayout],len:usize)->Result<()> {
        self.validate_geometry()?;
        let count=self.format.planes().len();
        if planes.len()!=count {return Err(invalid("plane count does not match pixel format"))}
        // These host formats require disjoint spans including row padding. Do not silently admit tiled/shared-plane layouts.
        if count>PixelFormat::MAX_PLANES{return Err(invalid("too many host planes"))}
        let mut spans:[Range<usize>;PixelFormat::MAX_PLANES]=std::array::from_fn(|_|0..0);
        for (i,p) in planes.iter().copied().enumerate() {
            let shape=self.format.plane_shape(i,self.width,self.height)?;
            if (p.row_bytes,p.rows)!=(shape.row_bytes,shape.rows) {return Err(invalid("plane geometry does not match coded format"))}
            let span=p.span(len)?;
            if spans[..i].iter().any(|other|span.start<other.end && other.start<span.end){return Err(invalid("overlapping video plane spans"))}
            spans[i]=span;
        } Ok(())
    }
}
/// Frame timing remains independent of presentation timestamps and packet timing.
#[derive(Clone,Debug,Default)]
pub struct FrameAnnotations {
    duration: Option<Timestamp>,
    entries: PacketAnnotations,
}
impl FrameAnnotations {
    pub fn new(duration:Option<Timestamp>,entries:PacketAnnotations)->Result<Self> {
        if duration.is_some_and(|d| d.ticks()<0) {return Err(invalid("negative frame duration"))}
        Ok(Self{duration,entries})
    }
    pub fn duration(&self)->Option<Timestamp>{self.duration}
    pub fn side_data(&self)->&[SideData]{self.entries.side_data()}
    pub fn metadata(&self)->&[MetadataEntry]{self.entries.metadata()}
}
#[derive(Clone,Debug)]
pub struct VideoFrame { stream:StreamId, epoch:Epoch, pts:Option<Timestamp>, desc:VideoDesc, planes:Box<[PlaneLayout]>, data:SharedBytes, annotations:FrameAnnotations, presentation:Option<VideoPresentation> }
impl VideoFrame {
    pub fn new(stream:StreamId,epoch:Epoch,pts:Option<Timestamp>,desc:VideoDesc,planes:Vec<PlaneLayout>,data:SharedBytes)->Result<Self>{
        Self::with_annotations(stream,epoch,pts,desc,planes,data,FrameAnnotations::default())
    }
    pub fn with_annotations(stream:StreamId,epoch:Epoch,pts:Option<Timestamp>,desc:VideoDesc,planes:Vec<PlaneLayout>,data:SharedBytes,annotations:FrameAnnotations)->Result<Self>{
        desc.validate(&planes,data.len())?; Ok(Self{stream,epoch,pts,desc,planes:planes.into_boxed_slice(),data,annotations,presentation:None})
    }
    pub fn with_presentation(mut self,p:VideoPresentation)->Result<Self>{
        p.validate_for(self.desc.format)?;
        self.presentation=Some(p);
        Ok(self)
    }
    pub fn presentation(&self)->Option<&VideoPresentation>{self.presentation.as_ref()}
    pub fn desc(&self)->&VideoDesc{&self.desc}
    pub fn planes(&self)->&[PlaneLayout]{&self.planes}
    /// A coded row, never its padding; crop is exposed as metadata in desc().visible.
    pub fn row(&self,plane:usize,row:usize)->Result<&[u8]> {
        let p=self.planes.get(plane).ok_or_else(||invalid("plane out of range"))?;
        self.data.as_slice().get(p.row_range(row)?).ok_or_else(||invalid("row exceeds host buffer"))
    }
}
pub use crate::layout::SampleId;
use crate::layout::{AudioShape,SamplePacking};
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum Speaker { FrontLeft, FrontRight, FrontCenter, LowFrequency, BackLeft, BackRight, SideLeft, SideRight, BackCenter, TopCenter, Discrete(u8), FrontLeftOfCenter, FrontRightOfCenter }
/// A bounded ordered map. Inactive backing cells are private, initialized identically, and omitted from Debug/accessors.
#[derive(Clone,Copy,Eq,PartialEq)]
pub struct OrderedChannels { slots:[Speaker;8], len:u8 }
impl std::fmt::Debug for OrderedChannels {fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result{f.debug_list().entries(self.as_slice()).finish()}}
impl OrderedChannels { pub fn as_slice(&self)->&[Speaker]{&self.slots[..usize::from(self.len)]} }
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum ChannelLayout { Mono, Stereo, Ordered(OrderedChannels) }
impl ChannelLayout {
    pub const MAX_CHANNELS:usize=8;
    pub const fn channels(self)->usize {match self {Self::Mono=>1,Self::Stereo=>2,Self::Ordered(o)=>o.len as usize}}
    pub fn positions(&self)->&[Speaker]{match self { Self::Mono=>&[Speaker::FrontCenter],Self::Stereo=>&[Speaker::FrontLeft,Speaker::FrontRight],Self::Ordered(o)=>o.as_slice() }}
    pub fn index_of(&self,position:Speaker)->Option<usize>{self.positions().iter().position(|p|*p==position)}
    pub fn ordered(positions:&[Speaker])->Result<Self>{
        if positions.is_empty() || positions.len()>Self::MAX_CHANNELS{return Err(invalid("ordered channel count must be 1..=8"))}
        if positions==Self::Mono.positions(){return Ok(Self::Mono)} if positions==Self::Stereo.positions(){return Ok(Self::Stereo)}
        let mut slots=[Speaker::FrontCenter;Self::MAX_CHANNELS];
        for (i,&p) in positions.iter().enumerate(){if slots[..i].contains(&p){return Err(invalid("duplicate channel position"))}slots[i]=p;}
        Ok(Self::Ordered(OrderedChannels{slots,len:positions.len() as u8}))
    }
}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum PcmLayout { Interleaved, Planar }
impl PcmLayout {fn packing(self)->SamplePacking{match self {Self::Interleaved=>SamplePacking::Interleaved,Self::Planar=>SamplePacking::Planar}}}
/// Logical shape. The lane type is exposed by AudioFrame::format; old constructors choose S16LE.
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct AudioDesc { pub rate:u32, pub channels:ChannelLayout, pub samples_per_channel:usize, pub packing:PcmLayout }
impl AudioDesc {
    pub fn shape_for(self,format:SampleId)->Result<AudioShape>{
        if self.rate==0{return Err(invalid("zero audio rate"))}
        format.shape(self.packing.packing(),self.channels.channels(),self.samples_per_channel)
    }
    #[cfg(test)] fn byte_len(self)->Result<usize>{Ok(self.shape_for(SampleId::S16Le)?.tight_bytes)}
    fn sample_range(self,format:SampleId,channel:usize,sample:usize)->Result<Range<usize>>{
        if channel>=self.channels.channels() || sample>=self.samples_per_channel{return Err(invalid("audio sample out of range"))}
        let shape=self.shape_for(format)?;let w=usize::from(format.lane().bytes);
        let channel_stride=match self.packing {PcmLayout::Interleaved=>w,PcmLayout::Planar=>shape.bytes_per_plane};
        let base=channel.checked_mul(channel_stride).ok_or_else(overflow)?;
        let start=sample.checked_mul(shape.frame_stride_per_plane).and_then(|n|base.checked_add(n)).ok_or_else(overflow)?;
        Ok(start..start.checked_add(w).ok_or_else(overflow)?)
    }
}
/// Read-only interpretation, never a conversion/mix/normalization. Byte accessor retains exact bit patterns.
#[derive(Clone,Copy,Debug,PartialEq)]
pub enum SampleValue { U8(u8), I16(i16), I24(i32), I32(i32), F32(f32), F64(f64), I64(i64) }
fn exact_lane<const N:usize>(b:&[u8])->Result<[u8;N]>{b.try_into().map_err(|_|invalid("audio lane width mismatch"))}
#[derive(Clone,Debug)]
pub struct AudioFrame { stream:StreamId, epoch:Epoch, pts:Option<Timestamp>, desc:AudioDesc, format:SampleId, data:SharedBytes, annotations:FrameAnnotations }
impl AudioFrame {
    pub fn new(stream:StreamId,epoch:Epoch,pts:Option<Timestamp>,desc:AudioDesc,data:SharedBytes)->Result<Self>{Self::new_typed(stream,epoch,pts,desc,SampleId::S16Le,data)}
    pub fn with_annotations(stream:StreamId,epoch:Epoch,pts:Option<Timestamp>,desc:AudioDesc,data:SharedBytes,annotations:FrameAnnotations)->Result<Self>{Self::with_typed_annotations(stream,epoch,pts,desc,SampleId::S16Le,data,annotations)}
    pub fn new_typed(stream:StreamId,epoch:Epoch,pts:Option<Timestamp>,desc:AudioDesc,format:SampleId,data:SharedBytes)->Result<Self>{Self::with_typed_annotations(stream,epoch,pts,desc,format,data,FrameAnnotations::default())}
    pub fn with_typed_annotations(stream:StreamId,epoch:Epoch,pts:Option<Timestamp>,desc:AudioDesc,format:SampleId,data:SharedBytes,annotations:FrameAnnotations)->Result<Self>{
        if desc.shape_for(format)?.tight_bytes!=data.len(){return Err(invalid("audio buffer length must exactly match sample format"))} Ok(Self{stream,epoch,pts,desc,format,data,annotations})
    }
    pub fn desc(&self)->&AudioDesc{&self.desc}
    pub fn format(&self)->SampleId{self.format}
    pub fn bytes(&self)->&[u8]{self.data.as_slice()}
    /// Interleaved storage has one plane; planar has one plane per declared channel, in declared order.
    pub fn plane_bytes(&self,plane:usize)->Result<&[u8]>{
        let shape=self.desc.shape_for(self.format)?;
        if plane>=shape.planes{return Err(invalid("audio plane out of range"))}
        let start=plane.checked_mul(shape.bytes_per_plane).ok_or_else(overflow)?;let end=start.checked_add(shape.bytes_per_plane).ok_or_else(overflow)?;
        self.bytes().get(start..end).ok_or_else(||invalid("audio plane exceeds buffer"))
    }
    pub fn sample_bytes(&self,channel:usize,index:usize)->Result<&[u8]>{self.bytes().get(self.desc.sample_range(self.format,channel,index)?).ok_or_else(||invalid("audio sample exceeds buffer"))}
    /// Legacy accessor: require exactly S16LE, do not reinterpret a different sample type.
    pub fn sample(&self,channel:usize,index:usize)->Result<i16>{
        if self.format!=SampleId::S16Le{return Err(MediaError::new(ErrorKind::Unsupported,"sample() requires S16LE; use sample_value or sample_bytes"))}
        Ok(i16::from_le_bytes(exact_lane(self.sample_bytes(channel,index)?)?))
    }
    pub fn sample_value(&self,channel:usize,index:usize)->Result<SampleValue>{
        let b=self.sample_bytes(channel,index)?;
        Ok(match self.format {
            SampleId::U8=>{let [v]=exact_lane::<1>(b)?;SampleValue::U8(v)},
            SampleId::S16Le=>SampleValue::I16(i16::from_le_bytes(exact_lane(b)?)),
            SampleId::S16Be=>SampleValue::I16(i16::from_be_bytes(exact_lane(b)?)),
            SampleId::S24Le=>{let [a,b,c]=exact_lane::<3>(b)?;SampleValue::I24(i32::from_le_bytes([a,b,c,if c&0x80==0{0}else{255}]))},
            SampleId::S32Le=>SampleValue::I32(i32::from_le_bytes(exact_lane(b)?)),
            SampleId::F32Le=>SampleValue::F32(f32::from_le_bytes(exact_lane(b)?)),
            SampleId::F64Le=>SampleValue::F64(f64::from_le_bytes(exact_lane(b)?)),
            SampleId::S64Le=>SampleValue::I64(i64::from_le_bytes(exact_lane(b)?)),
        })
    }
}
impl AudioFrame {
    /// Change the physical packing without changing lane bytes, speaker order, rate or time.
    /// No implicit allocation or copy of frame metadata. Identity is always permitted.
    /// For an actual layout change, side data might refer to a particular plane or offset;
    /// callers must resolve it explicitly rather than letting this operation guess.
    /// On error the frame is unchanged. For a real transpose one pool slot must be
    /// available in addition to the still-live original backing.
    pub fn repack(&mut self, target: PcmLayout, copy_pool: Option<&crate::BufferPool>) -> Result<()> {
        if self.desc.packing == target { return Ok(()); }
        if !self.annotations.side_data().is_empty() {
            return Err(MediaError::new(ErrorKind::Unsupported, "layout-dependent side data cannot be repacked"));
        }
        let desc = AudioDesc { packing: target, ..self.desc };
        let shape = desc.shape_for(self.format)?;
        if desc.channels.channels() == 1 || desc.samples_per_channel == 1 {
            // The plane directory changes, but the physical sequence of lanes does not.
            self.desc = desc;
            return Ok(());
        }
        let pool = copy_pool.ok_or(MediaError::new(ErrorKind::Unsupported, "audio transpose needs an explicit pool"))?;
        let w = usize::from(self.format.lane().bytes);
        let packed_stride = desc.channels.channels().checked_mul(w).ok_or_else(overflow)?;
        let plane_bytes = desc.samples_per_channel.checked_mul(w).ok_or_else(overflow)?;
        let mut writer = pool.acquire(shape.tight_bytes)?;
        // Both views have the exact tight extent verified by their AudioDesc. Each
        // channel's lane offset is strictly inside a packed stride, even for S24.
        match target {
            PcmLayout::Planar => {
                for (ch, out) in writer.as_mut_slice().chunks_exact_mut(plane_bytes).enumerate() {
                    let lane = ch * w..(ch + 1) * w;
                    for (dst, row) in out.chunks_exact_mut(w).zip(self.bytes().chunks_exact(packed_stride)) {
                        dst.copy_from_slice(&row[lane.clone()]);
                    }
                }
            }
            PcmLayout::Interleaved => {
                for (ch, src) in self.bytes().chunks_exact(plane_bytes).enumerate() {
                    let lane = ch * w..(ch + 1) * w;
                    for (row, sample) in writer.as_mut_slice().chunks_exact_mut(packed_stride).zip(src.chunks_exact(w)) {
                        row[lane.clone()].copy_from_slice(sample);
                    }
                }
            }
        }
        self.data = writer.freeze();
        self.desc = desc;
        Ok(())
    }
}
/// For a proper subrange, side data is never implicitly forwarded.
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum AudioSliceTags { RequireNoTags, RepeatTagsVerbatim }
impl AudioFrame {
    /// Nonempty half-open range of sample frames. None means copying is forbidden.
    /// Full-range identity retains all annotations.
    pub fn slice_samples(&self, range:std::ops::Range<usize>, copy_pool:Option<&crate::BufferPool>, tags:AudioSliceTags)->Result<Self>{
        let total=self.desc.samples_per_channel;
        if range.start>=range.end || range.end>total{return Err(invalid("audio slice outside nonempty sample range"))}
        if range.start==0 && range.end==total{return Ok(self.clone())}
        if !self.annotations.side_data().is_empty(){return Err(MediaError::new(ErrorKind::Unsupported,"cannot trim frame-specific side data"))}
        if !self.annotations.metadata().is_empty() && tags==AudioSliceTags::RequireNoTags{return Err(MediaError::new(ErrorKind::Unsupported,"trimming annotated audio needs an explicit tag policy"))}
        let n=range.end-range.start;let rate=self.desc.rate;
        let pts=if let Some(p)=self.pts {
            let base=p.base();let numerator=(range.start as u128).checked_mul(u128::from(base.den())).ok_or_else(overflow)?;
            let denominator=u128::from(rate)*u128::from(base.num());
            if numerator%denominator!=0{return Err(MediaError::new(ErrorKind::Unsupported,"slice start is not integral in source PTS clock"))}
            let dt=i128::try_from(numerator/denominator).map_err(|_|overflow())?;
            let sum=i128::from(p.ticks()).checked_add(dt).ok_or_else(overflow)?;
            Some(Timestamp::new(i64::try_from(sum).map_err(|_|overflow())?,base))
        }else{None};
        let mut annotations=self.annotations.clone();
        if let Some(duration)=annotations.duration(){
            let sample_clock=crate::TimeBase::new(1,rate)?;
            let source_span=Timestamp::new(i64::try_from(total).map_err(|_|overflow())?,sample_clock);
            if !duration.cmp_time(source_span).is_eq(){return Err(MediaError::new(ErrorKind::Unsupported,"declared frame duration does not match sample span"))}
            annotations.duration=Some(Timestamp::new(i64::try_from(n).map_err(|_|overflow())?,sample_clock));
        }
        let desc=AudioDesc{samples_per_channel:n,..self.desc};let old=self.desc.shape_for(self.format)?;let new=desc.shape_for(self.format)?;
        let start=range.start.checked_mul(old.frame_stride_per_plane).ok_or_else(overflow)?;
        let end=range.end.checked_mul(old.frame_stride_per_plane).ok_or_else(overflow)?;
        let data=if old.planes==1 { self.data.slice(start..end)? }else{
            let pool=copy_pool.ok_or(MediaError::new(ErrorKind::Unsupported,"noncontiguous planar slice requires explicit copy pool"))?;
            let mut writer=pool.acquire(new.tight_bytes)?;
            for (p,dst) in writer.as_mut_slice().chunks_exact_mut(new.bytes_per_plane).enumerate(){
                let src=self.plane_bytes(p)?.get(start..end).ok_or_else(||invalid("slice exceeds audio plane"))?;
                dst.copy_from_slice(src);
            }
            writer.freeze()
        };
        Self::with_typed_annotations(self.stream,self.epoch,pts,desc,self.format,data,annotations)
    }
}
#[derive(Clone,Debug)]
pub enum Frame {
    Video(VideoFrame),
    /// Opaque device storage: no CPU sample/plane access is implied by logical geometry.
    HardwareVideo(crate::hardware::HardwareVideoFrame),
    Audio(AudioFrame),
    Subtitle(crate::subtitle::SubtitleCue),
}
impl Frame {
    /// Apply a caller-approved loss plan to this frame's raw metadata only.
    /// No payload, timing, layout, subtitle body or video presentation is changed.
    pub fn apply_annotation_drops(&mut self, requests: &[crate::metadata_transform::DropRequest])
        -> Result<Vec<crate::metadata_transform::AuditRecord>> {
        let ann = match self {
            Self::Audio(f) => &mut f.annotations,
            Self::Video(f) => &mut f.annotations,
            Self::Subtitle(f) => f.annotations_mut(),
            Self::HardwareVideo(f) => f.annotations_mut(),
        };
        crate::metadata_transform::apply_drops(&mut ann.entries, requests)
    }
    pub fn stream(&self)->StreamId {match self {Self::Video(f)=>f.stream,Self::Audio(f)=>f.stream,Self::Subtitle(f)=>f.stream(),Self::HardwareVideo(f)=>f.stream()}}
    pub fn epoch(&self)->Epoch {match self {Self::Video(f)=>f.epoch,Self::Audio(f)=>f.epoch,Self::Subtitle(f)=>f.epoch(),Self::HardwareVideo(f)=>f.epoch()}}
    pub fn pts(&self)->Option<Timestamp> {match self {Self::Video(f)=>f.pts,Self::Audio(f)=>f.pts,Self::Subtitle(f)=>f.pts(),Self::HardwareVideo(f)=>f.pts()}}
    pub fn annotations(&self)->&FrameAnnotations {match self {Self::Video(f)=>&f.annotations,Self::Audio(f)=>&f.annotations,Self::Subtitle(f)=>f.annotations(),Self::HardwareVideo(f)=>f.annotations()}}
    pub fn duration(&self)->Option<Timestamp>{self.annotations().duration()}
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MemoryBudget,TimeBase};
    fn stamp()->Option<Timestamp>{Some(Timestamp::new(0,TimeBase::new(1,48_000).unwrap()))}
    fn bytes(data:&[u8])->SharedBytes{SharedBytes::copy_from_slice(&MemoryBudget::new(data.len()),data).unwrap()}
    fn desc(w:usize,h:usize,fmt:PixelFormat)->VideoDesc{VideoDesc{width:w,height:h,visible:Rect{x:0,y:0,width:w,height:h},format:fmt,color:ColorInfo{matrix:Matrix::Unspecified,range:ColorRange::Unspecified,primaries:Primaries::Unspecified,transfer:Transfer::Unspecified}}}
    fn pl(offset:usize,stride:isize,row_bytes:usize,rows:usize)->PlaneLayout{PlaneLayout{offset,stride,row_bytes,rows}}
    #[test]
    fn negative_stride_exposes_only_active_row(){
        let v=VideoFrame::new(StreamId(3),Epoch(9),stamp(),desc(1,2,PixelFormat::Rgb24),vec![pl(4,-4,3,2)],bytes(&[1,2,3,99,4,5,6,99])).unwrap();
        assert_eq!(v.row(0,0).unwrap(),&[4,5,6]);assert_eq!(v.row(0,1).unwrap(),&[1,2,3]);assert!(v.row(0,2).is_err());assert!(v.row(1,0).is_err());
        let f=Frame::Video(v);assert_eq!((f.stream(),f.epoch()),(StreamId(3),Epoch(9)));
    }
    #[test]
    fn invalid_or_wrapping_planes_are_errors(){
        assert!(pl(0,-4,3,2).span(8).is_err());assert!(pl(0,2,3,2).span(8).is_err());assert!(pl(5,3,3,2).span(10).is_err());
        assert_eq!(pl(usize::MAX,0,1,1).span(usize::MAX).unwrap_err().kind,ErrorKind::Overflow);
        assert_eq!(pl(0,isize::MIN,1,3).span(16).unwrap_err().kind,ErrorKind::Overflow);
        let mut d=desc(1,1,PixelFormat::Rgb24);d.visible.x=usize::MAX;assert_eq!(d.validate(&[pl(0,3,3,1)],3).unwrap_err().kind,ErrorKind::Overflow);
        assert!(desc(usize::MAX,1,PixelFormat::Rgba8).validate(&[pl(0,0,1,1)],1).is_err());
    }
    #[test]
    fn odd_420_chroma_is_ceil_divided_and_disjoint(){
        let d=desc(3,3,PixelFormat::Yuv420p8);let planes=[pl(0,3,3,3),pl(9,2,2,2),pl(13,2,2,2)];
        assert!(d.validate(&planes,17).is_ok());assert!(d.validate(&planes,16).is_err());assert!(d.validate(&planes[..2],17).is_err());
        let mut bad=planes;bad[1].row_bytes=1;assert!(d.validate(&bad,17).is_err());bad=planes;bad[1].offset=8;assert!(d.validate(&bad,17).is_err());
    }
    #[test]
    fn planar_and_packed_read_exact_signed_samples(){
        for (packing,b) in [(PcmLayout::Interleaved,[1,0,0,128,255,255,2,0]),(PcmLayout::Planar,[1,0,255,255,0,128,2,0])] {
            let d=AudioDesc{rate:48_000,channels:ChannelLayout::Stereo,samples_per_channel:2,packing};
            let a=AudioFrame::new(StreamId(2),Epoch(1),None,d,bytes(&b)).unwrap();
            assert!(Frame::Audio(a.clone()).pts().is_none());
            assert_eq!(a.sample(0,0).unwrap(),1);assert_eq!(a.sample(0,1).unwrap(),-1);assert_eq!(a.sample(1,0).unwrap(),i16::MIN);assert_eq!(a.sample(1,1).unwrap(),2);
            assert!(a.sample(1,2).is_err());assert!(a.sample(2,0).is_err());assert!(AudioFrame::new(StreamId(1),Epoch(0),stamp(),d,bytes(&b[..7])).is_err());assert!(AudioFrame::new(StreamId(1),Epoch(0),stamp(),d,bytes(&[0;9])).is_err());
            assert_eq!(AudioDesc{samples_per_channel:usize::MAX,..d}.byte_len().unwrap_err().kind,ErrorKind::Overflow);assert!(AudioDesc{rate:0,..d}.byte_len().is_err());
        }
    }
    #[test]
    fn frame_annotations_preserve_unknown_zero_and_opaque_payload() {
        use crate::packet::SideDataKind;
        let base=TimeBase::new(1,48_000).unwrap();
        assert!(FrameAnnotations::new(Some(Timestamp::new(-1,base)),PacketAnnotations::default()).is_err());
        let mut entries=PacketAnnotations::default();
        entries.push_side(SideData{kind:SideDataKind::Opaque{namespace:*b"test",type_id:123},data:bytes(&[0,255])}).unwrap();
        let a=FrameAnnotations::new(Some(Timestamp::new(0,base)),entries).unwrap();
        let d=AudioDesc{rate:48_000,channels:ChannelLayout::Mono,samples_per_channel:1,packing:PcmLayout::Interleaved};
        let f=Frame::Audio(AudioFrame::with_annotations(StreamId(1),Epoch(2),None,d,bytes(&[0,0]),a).unwrap());
        assert_eq!(f.duration(),Some(Timestamp::new(0,base)));
        assert_eq!(f.pts(),None);
        assert_eq!(f.annotations().side_data()[0].data.as_slice(),&[0,255]);
        let old=Frame::Audio(AudioFrame::new(StreamId(1),Epoch(2),None,d,bytes(&[0,0])).unwrap());
        assert_eq!(old.duration(),None);
    }

    #[test]
    fn semiplanar_10bit_frame_uses_canonical_descriptor() {
        let d=desc(3,5,PixelFormat::P010Le);
        let planes=vec![pl(0,6,6,5),pl(30,8,8,3)];
        let f=VideoFrame::new(StreamId(1),Epoch(1),None,d,planes,bytes(&[0;54])).unwrap();
        assert_eq!(f.row(1,2).unwrap().len(),8);
        assert!(f.row(1,3).is_err());
    }

    #[test]
    fn all_descriptor_layouts_validate_tight_frames() {
        for format in PixelFormat::ALL {
            for (w,h) in [(1,1),(3,5),(8,6)] {
                let mut offset=0;
                let mut planes=Vec::new();
                for index in 0..format.planes().len() {
                    let shape=format.plane_shape(index,w,h).unwrap();
                    planes.push(pl(offset,shape.row_bytes as isize,shape.row_bytes,shape.rows));
                    offset+=shape.tight_bytes;
                }
                assert_eq!(offset,format.tight_bytes(w,h).unwrap());
                let f=VideoFrame::new(StreamId(1),Epoch(1),None,desc(w,h,format),planes,bytes(&vec![0;offset])).unwrap();
                for (i,p) in f.planes().iter().enumerate() {
                    assert_eq!(f.row(i,p.rows-1).unwrap().len(),p.row_bytes);
                }
            }
        }
    }

    #[test]
    fn ordered_audio_maps_are_bounded_and_canonical(){
        use Speaker::*;
        assert_eq!(ChannelLayout::ordered(&[FrontCenter]).unwrap(),ChannelLayout::Mono);
        assert_eq!(ChannelLayout::ordered(&[FrontLeft,FrontRight]).unwrap(),ChannelLayout::Stereo);
        let map=ChannelLayout::ordered(&[FrontRight,LowFrequency,FrontLeft]).unwrap();
        assert_eq!(map.channels(),3);assert_eq!(map.positions(),&[FrontRight,LowFrequency,FrontLeft]);assert_eq!(map.index_of(FrontLeft),Some(2));assert_eq!(map.index_of(FrontCenter),None);
        assert!(ChannelLayout::ordered(&[]).is_err());assert!(ChannelLayout::ordered(&[FrontLeft,FrontLeft]).is_err());assert!(ChannelLayout::ordered(&[FrontLeft;9]).is_err());
        let eight=[FrontLeft,FrontRight,FrontCenter,LowFrequency,BackLeft,BackRight,SideLeft,SideRight];assert_eq!(ChannelLayout::ordered(&eight).unwrap().positions(),&eight);
    }
    #[test]
    fn typed_samples_roundtrip_raw_layout_and_reject_wrong_legacy_accessor(){
        let cases=[(SampleId::U8,vec![200],SampleValue::U8(200)),(SampleId::S16Le,vec![0,128],SampleValue::I16(i16::MIN)),(SampleId::S16Be,vec![128,0],SampleValue::I16(i16::MIN)),(SampleId::S24Le,vec![0,0,128],SampleValue::I24(-8_388_608)),(SampleId::S32Le,(-123456_i32).to_le_bytes().to_vec(),SampleValue::I32(-123456)),(SampleId::F32Le,1.5_f32.to_le_bytes().to_vec(),SampleValue::F32(1.5)),(SampleId::F64Le,(-2.25_f64).to_le_bytes().to_vec(),SampleValue::F64(-2.25)),(SampleId::S64Le,(-9223372036854775807_i64).to_le_bytes().to_vec(),SampleValue::I64(-9223372036854775807))];
        for (fmt,v,expected) in cases { for packing in [PcmLayout::Interleaved,PcmLayout::Planar]{
            let z=vec![0;v.len()];let raw=match packing{PcmLayout::Interleaved=>[z.as_slice(),v.as_slice(),z.as_slice(),z.as_slice()].concat(),PcmLayout::Planar=>[z.as_slice(),z.as_slice(),v.as_slice(),z.as_slice()].concat()};
            let d=AudioDesc{rate:48_000,channels:ChannelLayout::ordered(&[Speaker::FrontRight,Speaker::FrontLeft]).unwrap(),samples_per_channel:2,packing};
            let f=AudioFrame::new_typed(StreamId(3),Epoch(1),None,d,fmt,bytes(&raw)).unwrap();
            assert_eq!(f.format(),fmt); assert_eq!(f.sample_bytes(1,0).unwrap(),v.as_slice());assert_eq!(f.sample_value(1,0).unwrap(),expected);assert_eq!(f.sample_bytes(0,1).unwrap(),z.as_slice());
            match packing {PcmLayout::Interleaved=>{assert_eq!(f.plane_bytes(0).unwrap(),raw.as_slice());assert!(f.plane_bytes(1).is_err());},PcmLayout::Planar=>{assert_eq!(f.plane_bytes(1).unwrap(),&raw[2*v.len()..]);assert!(f.plane_bytes(2).is_err());}}
            if fmt==SampleId::S16Le{assert_eq!(f.sample(1,0).unwrap(),i16::MIN)}else{assert_eq!(f.sample(1,0).unwrap_err().kind,ErrorKind::Unsupported)}
            assert!(f.sample_bytes(2,0).is_err());assert!(f.sample_value(1,2).is_err());assert!(AudioFrame::new_typed(StreamId(3),Epoch(1),None,d,fmt,bytes(&raw[..raw.len()-1])).is_err());
        }}
    }
    #[test]
    fn multichannel_order_and_nan_bits_survive(){
        use Speaker::*;let channels=ChannelLayout::ordered(&[LowFrequency,FrontRight,FrontLeft]).unwrap();
        let d=AudioDesc{rate:96_000,channels,samples_per_channel:1,packing:PcmLayout::Planar};
        let bits=0x7fc0_1234u32;let raw=[0.0_f32.to_le_bytes(),bits.to_le_bytes(),(-0.0_f32).to_le_bytes()].concat();
        let f=AudioFrame::new_typed(StreamId(3),Epoch(1),None,d,SampleId::F32Le,bytes(&raw)).unwrap();
        let right=f.desc().channels.index_of(FrontRight).unwrap();assert_eq!(f.sample_bytes(right,0).unwrap(),&bits.to_le_bytes());
        match f.sample_value(right,0).unwrap(){SampleValue::F32(v)=>assert_eq!(v.to_bits(),bits),_=>panic!("wrong sample variant")}
        match f.sample_value(2,0).unwrap(){SampleValue::F32(v)=>assert_eq!(v.to_bits(),(-0.0_f32).to_bits()),_=>panic!("wrong sample variant")}
        assert_eq!(AudioDesc{samples_per_channel:usize::MAX,..d}.shape_for(SampleId::F64Le).unwrap_err().kind,ErrorKind::Overflow);
    }
    #[test]
    fn packed_s24_is_three_bytes_and_sign_extends(){
        let d=AudioDesc{rate:8_000,channels:ChannelLayout::Mono,samples_per_channel:3,packing:PcmLayout::Interleaved};
        let f=AudioFrame::new_typed(StreamId(0),Epoch(0),None,d,SampleId::S24Le,bytes(&[255,255,255,255,255,127,0,0,0])).unwrap();
        assert_eq!(f.sample_value(0,0).unwrap(),SampleValue::I24(-1));assert_eq!(f.sample_value(0,1).unwrap(),SampleValue::I24(8_388_607));assert_eq!(f.sample_value(0,2).unwrap(),SampleValue::I24(0));
    }

    #[test]
    fn presentation_checked_against_validated_frame_storage(){
        use crate::video_meta::{AlphaMode,SampleAspectRatio};
        let f=VideoFrame::new(StreamId(1),Epoch(2),None,desc(1,1,PixelFormat::Rgb24),vec![pl(0,3,3,1)],bytes(&[0;3])).unwrap();
        assert!(f.presentation().is_none());
        let bad=VideoPresentation{alpha:Some(AlphaMode::Straight),..Default::default()};
        assert!(f.clone().with_presentation(bad).is_err());
        let p=VideoPresentation{sample_aspect:Some(SampleAspectRatio::new(1,1).unwrap()),..Default::default()};
        assert_eq!(f.with_presentation(p).unwrap().presentation(),Some(&p));
    }

    #[test] fn independent_full_resolution_alpha_plane_with_reverse_rows(){
        use crate::video_meta::{AlphaMode,VideoPresentation};
        let d=desc(3,5,PixelFormat::Yuva420p10Le);let planes=[pl(0,6,6,5),pl(30,4,4,3),pl(42,4,4,3),pl(78,-6,6,5)];let raw:Vec<u8>=(0..84).collect();
        let f=VideoFrame::new(StreamId(1),Epoch(0),None,d,planes.to_vec(),bytes(&raw)).unwrap().with_presentation(VideoPresentation{alpha:Some(AlphaMode::Straight),..Default::default()}).unwrap();
        assert_eq!(f.row(3,0).unwrap(),&raw[78..84]);assert_eq!(f.row(3,4).unwrap(),&raw[54..60]);assert!(f.row(3,5).is_err());
        assert!(d.validate(&planes[..3],84).is_err());assert!(d.validate(&planes,83).is_err());
        let mut bad=planes;bad[3].offset-=1;assert!(d.validate(&bad,84).is_err());
    }

    fn pcm4(fmt:SampleId,packing:PcmLayout,channels:ChannelLayout,pts:Option<Timestamp>,annotations:FrameAnnotations)->AudioFrame {
        let d=AudioDesc{rate:48_000,samples_per_channel:4,channels,packing};let n=d.shape_for(fmt).unwrap().tight_bytes;
        let b:Vec<u8>=(0..n).map(|i|i as u8).collect();AudioFrame::with_typed_annotations(StreamId(3),Epoch(4),pts,d,fmt,bytes(&b),annotations).unwrap()
    }
    #[test] fn packed_and_mono_planar_alias_for_all_sample_ids(){
        for fmt in SampleId::ALL {for (packing,layout) in [(PcmLayout::Interleaved,ChannelLayout::Stereo),(PcmLayout::Planar,ChannelLayout::Mono)]{
            let f=pcm4(fmt,packing,layout,None,Default::default());let stride=usize::from(fmt.lane().bytes)*layout.channels();
            let sub=f.slice_samples(1..3,None,AudioSliceTags::RequireNoTags).unwrap();assert_eq!(sub.bytes(),&f.bytes()[stride..3*stride]);assert_eq!(sub.bytes().as_ptr(),f.bytes()[stride..].as_ptr());assert_eq!(sub.desc().samples_per_channel,2);assert_eq!(sub.format(),fmt);
            let fr=Frame::Audio(sub);assert_eq!((fr.pts(),fr.duration(),fr.stream(),fr.epoch()),(None,None,StreamId(3),Epoch(4)));
            for range in [2..2,3..2,0..5,usize::MAX..usize::MAX]{assert!(f.slice_samples(range,None,AudioSliceTags::RequireNoTags).is_err())}
        }}
    }
    #[test] fn partial_stereo_planes_are_gathered_only_into_explicit_pool(){
        for fmt in SampleId::ALL {
            let src=pcm4(fmt,PcmLayout::Planar,ChannelLayout::Stereo,None,Default::default());let w=usize::from(fmt.lane().bytes);
            let identity=src.slice_samples(0..4,None,AudioSliceTags::RequireNoTags).unwrap();assert_eq!(identity.bytes().as_ptr(),src.bytes().as_ptr());
            assert_eq!(src.slice_samples(1..3,None,AudioSliceTags::RequireNoTags).unwrap_err().kind,ErrorKind::Unsupported);
            let pool=crate::BufferPool::new(&MemoryBudget::new(4*w),4*w,1).unwrap();let sub=src.slice_samples(1..3,Some(&pool),AudioSliceTags::RequireNoTags).unwrap();
            assert_ne!(src.bytes()[w..].as_ptr(),sub.bytes().as_ptr());assert_eq!(pool.idle(),0);assert!(src.slice_samples(1..3,Some(&pool),AudioSliceTags::RequireNoTags).is_err());
            for c in 0..2 {assert_eq!(sub.plane_bytes(c).unwrap(),&src.plane_bytes(c).unwrap()[w..3*w]);}
            drop(sub);assert_eq!(pool.idle(),1);
        }
    }
    #[test] fn pts_shift_and_known_duration_are_exact_or_rejected(){
        let b=TimeBase::new(1,48_000).unwrap();let twice=TimeBase::new(1,24_000).unwrap();let a=FrameAnnotations::new(Some(Timestamp::new(2,twice)),Default::default()).unwrap();
        let f=pcm4(SampleId::U8,PcmLayout::Interleaved,ChannelLayout::Mono,Some(Timestamp::new(-2,twice)),a);
        assert_eq!(f.slice_samples(1..4,None,AudioSliceTags::RequireNoTags).unwrap_err().kind,ErrorKind::Unsupported);
        let s=Frame::Audio(f.slice_samples(2..3,None,AudioSliceTags::RequireNoTags).unwrap());assert_eq!(s.pts(),Some(Timestamp::new(-1,twice)));assert_eq!(s.duration(),Some(Timestamp::new(1,b)));
        let z=FrameAnnotations::new(Some(Timestamp::new(0,b)),Default::default()).unwrap();let bad=pcm4(SampleId::U8,PcmLayout::Planar,ChannelLayout::Mono,None,z);
        assert!(bad.slice_samples(0..2,None,AudioSliceTags::RequireNoTags).is_err());assert_eq!(Frame::Audio(bad.slice_samples(0..4,None,AudioSliceTags::RequireNoTags).unwrap()).duration(),Some(Timestamp::new(0,b)));
        let hi=pcm4(SampleId::U8,PcmLayout::Planar,ChannelLayout::Mono,Some(Timestamp::new(i64::MAX,b)),Default::default());assert_eq!(hi.slice_samples(1..2,None,AudioSliceTags::RequireNoTags).unwrap_err().kind,ErrorKind::Overflow);
    }
    #[test] fn partial_slice_never_silently_drops_side_data_or_tags(){
        let mut e=PacketAnnotations::default();for val in [b'a',b'b']{e.push_tag(MetadataEntry{namespace:*b"test",key:bytes(b"x"),value:bytes(&[val])}).unwrap();}
        let f=pcm4(SampleId::U8,PcmLayout::Planar,ChannelLayout::Mono,None,FrameAnnotations::new(None,e.clone()).unwrap());
        assert!(f.slice_samples(1..2,None,AudioSliceTags::RequireNoTags).is_err());let sub=Frame::Audio(f.slice_samples(1..2,None,AudioSliceTags::RepeatTagsVerbatim).unwrap());let tags=sub.annotations().metadata();assert_eq!(tags.len(),2);assert_eq!(tags[0].value.as_slice(),b"a");assert_eq!(tags[1].value.as_slice(),b"b");
        e.push_side(SideData{kind:crate::packet::SideDataKind::SkipSamples,data:bytes(&[5])}).unwrap();let g=pcm4(SampleId::U8,PcmLayout::Planar,ChannelLayout::Mono,None,FrameAnnotations::new(None,e).unwrap());assert!(g.slice_samples(0..2,None,AudioSliceTags::RepeatTagsVerbatim).is_err());assert_eq!(Frame::Audio(g.slice_samples(0..4,None,AudioSliceTags::RequireNoTags).unwrap()).annotations().side_data()[0].data.as_slice(),&[5]);
    }

    #[test]
    fn exact_repack_matches_golden_lane_sequence_and_roundtrips_all_formats() {
        for fmt in SampleId::ALL {
            let w = usize::from(fmt.lane().bytes);
            let d = AudioDesc { rate: 44_100, channels: ChannelLayout::ordered(&[
                Speaker::FrontCenter, Speaker::FrontLeft, Speaker::FrontRight]).unwrap(),
                samples_per_channel: 4, packing: PcmLayout::Interleaved };
            // Source sample index order: 0,1,2 / 3,4,5 / 6,7,8 / 9,10,11.
            let raw: Vec<u8> = (0..12*w).map(|i| (i*37+255) as u8).collect();
            let mut f = AudioFrame::new_typed(StreamId(3), Epoch(1), None, d, fmt, bytes(&raw)).unwrap();
            let pool = crate::BufferPool::new(&MemoryBudget::new(2*raw.len()), raw.len(), 2).unwrap();
            f.repack(PcmLayout::Planar, Some(&pool)).unwrap();
            let mut expected = Vec::new();
            for index in [0,3,6,9,1,4,7,10,2,5,8,11] {
                expected.extend_from_slice(&raw[index*w..(index+1)*w]);
            }
            assert_eq!(f.bytes(), expected.as_slice());
            f.repack(PcmLayout::Interleaved, Some(&pool)).unwrap();
            assert_eq!(f.bytes(), raw.as_slice());
            assert_eq!(f.desc().channels, d.channels);
            assert_eq!(f.format(), fmt);
            drop(f);
            assert_eq!(pool.idle(), 2);
        }
    }

    #[test]
    fn repack_moves_no_metadata_and_preserves_nan_payload_and_signed_zero() {
        let clock = TimeBase::new(1,48_000).unwrap();
        let pts = Timestamp::new(-4, clock);
        let duration = Timestamp::new(2, clock);
        let mut a = PacketAnnotations::default();
        for v in [b'a', b'b'] {
            a.push_tag(MetadataEntry { namespace: *b"test", key: bytes(b"x"), value: bytes(&[v]) }).unwrap();
        }
        let d = AudioDesc { rate: 48000, channels: ChannelLayout::Stereo, samples_per_channel: 2, packing: PcmLayout::Planar };
        let raw: Vec<u8> = [0x7fa12345u32,0x80000000,0x7fc12345,0].into_iter().flat_map(u32::to_le_bytes).collect();
        let mut f = AudioFrame::with_typed_annotations(StreamId(6), Epoch(4), Some(pts), d, SampleId::F32Le,
            bytes(&raw), FrameAnnotations::new(Some(duration), a).unwrap()).unwrap();
        let tags = f.annotations.metadata().as_ptr();
        let p = crate::BufferPool::new(&MemoryBudget::new(16), 16, 1).unwrap();
        f.repack(PcmLayout::Interleaved, Some(&p)).unwrap();
        assert_eq!(f.sample_bytes(0,0).unwrap(), &0x7fa12345u32.to_le_bytes());
        assert_eq!(f.sample_bytes(0,1).unwrap(), &0x80000000u32.to_le_bytes());
        assert_eq!(f.sample_bytes(1,0).unwrap(), &0x7fc12345u32.to_le_bytes());
        assert_eq!((f.stream,f.epoch,f.pts,f.annotations.duration()), (StreamId(6),Epoch(4),Some(pts),Some(duration)));
        assert_eq!(f.annotations.metadata().as_ptr(), tags);
        assert_eq!(f.annotations.metadata()[1].value.as_slice(), b"b");
    }

    #[test]
    fn repack_identity_degenerate_and_zero_count_contracts() {
        let mut mono = pcm4(SampleId::S24Le, PcmLayout::Planar, ChannelLayout::Mono, None, Default::default());
        let addr = mono.bytes().as_ptr();
        mono.repack(PcmLayout::Interleaved,None).unwrap();
        assert_eq!(mono.bytes().as_ptr(), addr);
        let d = AudioDesc { rate: 44100, samples_per_channel: 1, channels: ChannelLayout::Stereo, packing: PcmLayout::Interleaved };
        let mut one = AudioFrame::new_typed(StreamId(1),Epoch(0),None,d,SampleId::U8,bytes(&[2,3])).unwrap();
        let addr = one.bytes().as_ptr();
        one.repack(PcmLayout::Planar,None).unwrap();
        assert_eq!(one.bytes().as_ptr(), addr);
        assert_eq!(one.plane_bytes(1).unwrap(), &[3]);
        assert!(AudioFrame::new_typed(StreamId(1),Epoch(0),None, AudioDesc {samples_per_channel: 0,..d},SampleId::U8,bytes(&[])).is_err());
        let mut a = PacketAnnotations::default();
        a.push_side(SideData { kind:crate::packet::SideDataKind::SkipSamples, data:bytes(&[1]) }).unwrap();
        let mut annotated = pcm4(SampleId::U8,PcmLayout::Planar,ChannelLayout::Mono,None,FrameAnnotations::new(None,a).unwrap());
        annotated.repack(PcmLayout::Planar,None).unwrap();
        assert_eq!(annotated.repack(PcmLayout::Interleaved,None).unwrap_err().kind, ErrorKind::Unsupported);
        assert_eq!(annotated.desc().packing, PcmLayout::Planar);
        assert_eq!(annotated.annotations.side_data()[0].data.as_slice(), &[1]);
    }

    #[test]
    fn failed_repack_retains_original_lease_and_descriptor() {
        let mut f = pcm4(SampleId::U8,PcmLayout::Interleaved,ChannelLayout::Stereo,None,Default::default());
        assert_eq!(f.repack(PcmLayout::Planar,None).unwrap_err().kind, ErrorKind::Unsupported);
        let small = crate::BufferPool::new(&MemoryBudget::new(7),7,1).unwrap();
        assert!(f.repack(PcmLayout::Planar,Some(&small)).is_err());
        let p = crate::BufferPool::new(&MemoryBudget::new(8),8,1).unwrap();
        f.repack(PcmLayout::Planar,Some(&p)).unwrap();
        let ptr = f.bytes().as_ptr();
        let expected = [0,2,4,6,1,3,5,7];
        assert!(f.repack(PcmLayout::Interleaved,Some(&p)).is_err());
        assert_eq!(f.bytes(), &expected);
        assert_eq!(f.bytes().as_ptr(), ptr);
        assert_eq!(f.desc().packing, PcmLayout::Planar);
        drop(f);
        assert_eq!(p.idle(),1);
    }

}
