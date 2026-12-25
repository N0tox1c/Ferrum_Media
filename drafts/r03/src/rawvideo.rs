//! Raw, untagged CPU frames: consecutive planes, positive tight rows, no
//! interpretation of component values, including unused bits in a stored lane.
//! Decode shares input bytes. Encode packs logical coded rows and deliberately
//! omits stride padding, which is not part of the picture. Container byte
//! position and packet key flags are not properties of a decoded frame.
use crate::video::VideoShape;
use fm_core::codec::{PullOutcome, SubmitStatus};
use fm_core::frame::{
    ColorInfo, ColorRange, Matrix, Primaries, Rect, Transfer, VideoDesc,
};
use fm_core::packet::PacketHeader;
use fm_core::params::MediaParams;
use fm_core::provider::{
    CatalogBuilder, DecodeFactory, Direction, EncodeFactory, Factory, OpenConfig, Support,
};
use fm_core::registry::{Availability, Capability, MediaKind, Operation, Provider};
use fm_core::session::{CodecBackend, DecodeBackend, EncodeBackend};
use fm_core::{BufferPool, Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, TimeBase, Timestamp};

const UNKNOWN_COLOR: ColorInfo = ColorInfo {
    matrix: Matrix::Unspecified, range: ColorRange::Unspecified,
    primaries: Primaries::Unspecified, transfer: Transfer::Unspecified,
};
fn invalid(msg: &'static str) -> MediaError { MediaError::new(ErrorKind::InvalidData,msg) }
fn unsupported(msg: &'static str) -> MediaError { MediaError::new(ErrorKind::Unsupported,msg) }
fn internal(msg: &'static str) -> MediaError { MediaError::new(ErrorKind::Internal,msg) }

#[derive(Clone,Copy)]
struct Profile { shape:VideoShape, bytes:usize, clock: Option<TimeBase> }
impl Profile {
    fn from_cfg(cfg:&OpenConfig, dir:Direction)->Option<Self> {
        let s=cfg.stream();
        if cfg.direction()!=dir || cfg.threads()!=1 || cfg.options().is_some() ||
            s.kind()!=MediaKind::Video || s.codec_name()!="rawvideo" ||
            // No implicit fourcc-dependent layout, byte alignment or orientation.
            s.codec_tag().is_some() || s.extradata().is_some() ||
            !s.side_data().is_empty() || !s.metadata().is_empty() { return None; }
        let params=s.params()?;
        if params.coding != Default::default() {return None;}
        let MediaParams::Video(v)=&params.media else {return None};
        let coded=v.coded?;
        let shape=VideoShape{width:coded.width,height:coded.height,format:v.pixel_id?};
        let bytes=shape.bytes().ok()?;
        Some(Self {shape,bytes,clock:s.time_base()})
    }
    fn desc(self)->VideoDesc {
        let width=self.shape.width as usize; let height=self.shape.height as usize;
        VideoDesc {width,height,visible:Rect{x:0,y:0,width,height},
            format:self.shape.format,color:UNKNOWN_COLOR}
    }
    fn timing(self,pts:Option<Timestamp>,duration:Option<Timestamp>)->Result<()> {
        // With no stream-level clock declaration, each timestamp is already
        // self-describing. Preserve its clock rather than inventing a default.
        if self.clock.is_some_and(|tb| [pts,duration].into_iter().flatten().any(|t|t.base()!=tb)) {
            return Err(invalid("rawvideo timestamp contradicts the selected stream clock"));
        }
        Ok(())
    }
    fn decode(self,p:&Packet)->Result<Frame> {
        if p.payload().len()!=self.bytes {return Err(invalid("rawvideo packet must hold exactly one tight frame"));}
        if !p.side_data().is_empty() || !p.metadata().is_empty() || p.flags().corrupt || p.flags().discard {
            return Err(unsupported("rawvideo packet annotations or corrupt/discard marker unsupported"));
        }
        if p.dts().is_some() && p.dts()!=p.pts() {return Err(unsupported("rawvideo does not reorder decode timestamps"));}
        self.timing(p.pts(),p.duration())?;
        crate::video::canonical_frame(self.shape,"rawvideo",p.stream(),p.epoch(),p.pts(),p.duration(),p.payload().clone())
    }
    fn encode(self,f:&Frame,budget:&MemoryBudget)->Result<Packet> {
        let Frame::Video(v)=f else {return Err(unsupported("rawvideo requires host-accessible video"))};
        // VideoDesc equality includes visible rectangle and color; a packet has
        // no field for signaling either. HDR, SAR, interlace, rotation are not
        // silently converted into tagless raw storage.
        if v.desc()!=&self.desc() || v.presentation().is_some() ||
            !f.annotations().side_data().is_empty() || !f.annotations().metadata().is_empty() {
            return Err(unsupported("rawvideo requires matching full coded frame without presentation metadata"));
        }
        self.timing(f.pts(),f.duration())?;
        // Reserve before allocating. A slot survives dropping the temporary
        // pool handle. No second uncharged frame-sized staging buffer.
        let mut out=BufferPool::new(budget,self.bytes,1)?.acquire(self.bytes)?;
        let mut tail=out.as_mut_slice();
        for (i,p) in v.planes().iter().enumerate() {
            for y in 0..p.rows {
                let row=v.row(i,y)?;
                let (dst,rest)=tail.split_at_mut_checked(row.len())
                    .ok_or_else(||internal("rawvideo source rows exceed tight shape"))?;
                dst.copy_from_slice(row);
                tail=rest;
            }
        }
        if !tail.is_empty() {return Err(internal("rawvideo source rows shorter than tight shape"));}
        Packet::new(f.stream(),f.epoch(),out.freeze(),
            PacketHeader{pts:f.pts(),duration:f.duration(),..Default::default()},Default::default())
    }
}

struct Slot<T,F> {pending:Option<T>, ended:bool, transform:F}
impl<T,F> Slot<T,F> {
    fn new(transform:F)->Self {Self{pending:None,ended:false,transform}}
}
impl<I,O,F:Fn(&I)->Result<O>> CodecBackend<I,O> for Slot<O,F> {
    fn submit(&mut self,i:&I)->Result<SubmitStatus> {
        if self.ended {return Err(MediaError::new(ErrorKind::InvalidState,"rawvideo sealed"));}
        if self.pending.is_some() {return Ok(SubmitStatus::NeedOutput);}
        self.pending=Some((self.transform)(i)?);Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self)->Result<PullOutcome<O>> {
        Ok(match self.pending.take() {
            Some(o)=>PullOutcome::Item(o),None if self.ended=>PullOutcome::Eof,None=>PullOutcome::NeedInput,
        })
    }
    fn finish(&mut self)->Result<()> {self.ended=true;Ok(())}
    fn discard(&mut self,_:Epoch)->Result<()> {self.pending=None;self.ended=false;Ok(())}
}

struct ReadRaw;
struct WriteRaw(MemoryBudget);
fn probe(c:&OpenConfig,d:Direction)->Result<Support> {
    Ok(if Profile::from_cfg(c,d).is_some(){Support::Supported}else{Support::Unsupported})
}
impl DecodeFactory for ReadRaw {
    fn probe(&self,c:&OpenConfig)->Result<Support> {probe(c,Direction::Decode)}
    fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>> {
        let p=Profile::from_cfg(c,Direction::Decode).ok_or_else(||unsupported("unsupported rawvideo decode configuration"))?;
        Ok(Box::new(Slot::new(move |x:&Packet|p.decode(x))))
    }
}
impl EncodeFactory for WriteRaw {
    fn probe(&self,c:&OpenConfig)->Result<Support> {probe(c,Direction::Encode)}
    fn open(&self,c:&OpenConfig)->Result<Box<EncodeBackend>> {
        let p=Profile::from_cfg(c,Direction::Encode).ok_or_else(||unsupported("unsupported rawvideo encode configuration"))?;
        let budget=self.0.clone();Ok(Box::new(Slot::new(move |x:&Frame|p.encode(x,&budget))))
    }
}
/// Register independent native rows; discard the builder on registration error.
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()> {
    for (id,op,factory) in [
        ("native.rawvideo.decode",Operation::Decode,Factory::Decode(Box::new(ReadRaw))),
        ("native.rawvideo.encode",Operation::Encode,Factory::Encode(Box::new(WriteRaw(budget.clone())))),
    ] {
        let cap=Capability::new(id.into(),"rawvideo".into(),Vec::new(),MediaKind::Video,op,Provider::NativeRust,
            env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?;
        b.register(cap,factory)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_core::codec::{Decoder,Encoder,PushOutcome};
    use fm_core::layout::PixelId;
    use fm_core::frame::{FrameAnnotations,PlaneLayout,VideoFrame};
    use fm_core::packet::{PacketAnnotations,SideData,SideDataKind};
    use fm_core::params::{CodecParams,CodedSize,VideoParams};
    use fm_core::provider::{Catalog,BackendPolicy,Instance};
    use fm_core::session::{GuardedDecoder,GuardedEncoder};
    use fm_core::stream::StreamOptions;
    use fm_core::{StreamDesc,StreamId,SharedBytes};
    const ID: StreamId=StreamId(4);
    fn shape(format:PixelId)->VideoShape { VideoShape {width:3,height:3,format} }
    fn base()->TimeBase { TimeBase::new(1,90_000).unwrap() }
    fn t(n:i64)->Timestamp { Timestamp::new(n,base()) }
    fn bytes(data:&[u8])->SharedBytes {SharedBytes::copy_from_slice(&MemoryBudget::new(data.len()),data).unwrap()}
    fn catalog(budget:&MemoryBudget)->Catalog {
        let mut b=CatalogBuilder::new();register(&mut b,budget).unwrap();b.freeze()
    }
    fn opts(s:VideoShape)->StreamOptions {
        StreamOptions {time_base:Some(base()),params:Some(CodecParams{
            media:MediaParams::Video(VideoParams{coded:Some(CodedSize{width:s.width,height:s.height}),pixel_id:Some(s.format),..Default::default()}),
            coding:Default::default(),
        }),..Default::default()}
    }
    fn cfg(d:Direction,s:StreamOptions)->OpenConfig {
        OpenConfig::new(StreamDesc::new(ID,Epoch(0),MediaKind::Video,"rawvideo",s).unwrap(),d,
            BackendPolicy::Exact(Provider::NativeRust),1).unwrap()
    }
    fn dec(c:&Catalog,s:VideoShape)->GuardedDecoder {
        let cfg=cfg(Direction::Decode,opts(s));
        let Instance::Decode(d)=c.select(&cfg).unwrap().open().unwrap().instance else {panic!("decode")};d
    }
    fn enc(c:&Catalog,s:VideoShape)->GuardedEncoder {
        let cfg=cfg(Direction::Encode,opts(s));
        let Instance::Encode(e)=c.select(&cfg).unwrap().open().unwrap().instance else {panic!("encode")};e
    }
    fn packet(v:&[u8],h:PacketHeader)->Packet {
        Packet::new(ID,Epoch(0),bytes(v),h,Default::default()).unwrap()
    }

    #[test]
    fn all_40_tight_layouts_share_decode_storage_and_preserve_every_row_and_bit() {
        let budget=MemoryBudget::new(1024);let cat=catalog(&budget);
        assert_eq!(PixelId::ALL.len(),40);
        for id in PixelId::ALL {
            let s=shape(id);let count=s.bytes().unwrap();
            let raw:Vec<u8>=(0..count).map(|i|(i.wrapping_mul(47)^0xeb) as u8).collect();
            let h=PacketHeader{pts:Some(t(-11)),dts:Some(t(-11)),duration:Some(t(0)),..Default::default()};
            let p=packet(&raw,h);
            let ptr=p.payload().as_slice().as_ptr();
            let mut d=dec(&cat,s);
            assert!(matches!(d.push(p),Ok(PushOutcome::Accepted)));d.finish().unwrap();
            let PullOutcome::Item(frame)=d.pull().unwrap() else {panic!("missing image")};
            let Frame::Video(v)=&frame else {panic!("not host video")};
            assert_eq!(v.desc().format,id);assert_eq!(v.row(0,0).unwrap().as_ptr(),ptr);
            assert_eq!((frame.pts(),frame.duration()),(h.pts,h.duration));
            assert!(matches!(d.pull().unwrap(),PullOutcome::Eof));
            let mut offset=0;
            for (i,p) in v.planes().iter().enumerate() {
                assert_eq!(p.offset,offset);
                for y in 0..p.rows {
                    let r=v.row(i,y).unwrap();assert_eq!(r,&raw[offset..offset+p.row_bytes]);offset+=p.row_bytes;
                }
            }
            assert_eq!(offset,count);assert_eq!(budget.used(),0);
            let mut e=enc(&cat,s);assert!(matches!(e.push(frame.clone()),Ok(PushOutcome::Accepted)));
            e.finish().unwrap();let PullOutcome::Item(out)=e.pull().unwrap() else {panic!("missing output")};
            assert_eq!(out.payload().as_slice(),raw);assert_ne!(out.payload().as_slice().as_ptr(),ptr);
            assert_eq!((out.pts(),out.duration()),(h.pts,h.duration));
            assert!(matches!(e.pull().unwrap(),PullOutcome::Eof));assert_eq!(budget.used(),count);drop(out);assert_eq!(budget.used(),0);
        }
    }

    #[test]
    fn odd_subsampling_golden_planes_and_raw_high_depth_endianness() {
        let cat=catalog(&MemoryBudget::new(0));
        for (format,geometry) in [
            (PixelId::Yuv420p8, &[(0,3,3),(9,2,2),(13,2,2)][..]),
            (PixelId::Nv12, &[(0,3,3),(9,4,2)][..]),
            (PixelId::P010Le, &[(0,6,3),(18,8,2)][..]),
            (PixelId::Yuv420p10Be,&[(0,6,3),(18,4,2),(26,4,2)][..]),
        ] {
            let n=geometry.iter().map(|(_,stride,rows)|stride*rows).sum::<usize>();
            let raw:Vec<u8>=(0..n).map(|i|if i%2==0{0xf3}else{0x41}).collect();
            let mut d=dec(&cat,shape(format));
            assert!(matches!(d.push(packet(&raw,Default::default())),Ok(PushOutcome::Accepted)));
            let PullOutcome::Item(f)=d.pull().unwrap() else {panic!("no output")};
            assert_eq!((f.pts(),f.duration()),(None,None));
            let Frame::Video(v)=f else {panic!("wrong variant")};
            assert_eq!(v.planes().len(),geometry.len());
            for (i,&(offset,row,rows)) in geometry.iter().enumerate() {
                assert_eq!(v.planes()[i],PlaneLayout{offset,stride:row as isize,row_bytes:row,rows});
                assert_eq!(v.row(i,0).unwrap(),&raw[offset..offset+row]);
            }
        }
    }

    #[test]
    fn encode_canonicalizes_negative_stride_plane_order_and_padding_without_emitting_padding() {
        let b=MemoryBudget::new(17);let c=catalog(&b);let s=shape(PixelId::Yuv420p8);
        let desc=Profile{shape:s,bytes:17,clock:Some(base())}.desc();
        let mut raw=[0xff;40];
        for (start,row) in [(20,&[1,2,3][..]),(15,&[4,5,6]),(10,&[7,8,9]),(0,&[10,11]),(4,&[12,13]),(32,&[14,15]),(28,&[16,17])] {
            raw[start..start+row.len()].copy_from_slice(row);
        }
        let planes=vec![PlaneLayout{offset:20,stride:-5,row_bytes:3,rows:3},
            PlaneLayout{offset:0,stride:4,row_bytes:2,rows:2},PlaneLayout{offset:32,stride:-4,row_bytes:2,rows:2}];
        let f=Frame::Video(VideoFrame::new(ID,Epoch(0),None,desc,planes,bytes(&raw)).unwrap());
        let mut e=enc(&c,s);
        assert!(matches!(e.push(f.clone()),Ok(PushOutcome::Accepted)));
        let PushOutcome::NeedOutput(f)=e.push(f).unwrap() else {panic!("ignored backpressure")};
        let PullOutcome::Item(first)=e.pull().unwrap() else {panic!("missing packet")};
        assert_eq!(first.payload().as_slice(),(1..=17).collect::<Vec<u8>>());
        assert_eq!((first.pts(),first.duration()),(None,None));
        let err=e.push(f).unwrap_err();assert_eq!(err.error.kind,ErrorKind::ResourceLimit);
        let Frame::Video(f)=err.input else {panic!("lost input")};assert_eq!(f.row(0,0).unwrap(),[1,2,3]);
        assert_eq!(b.used(),17);drop(first);assert_eq!(b.used(),0);
        e.reset(Epoch(1)).unwrap();assert!(matches!(e.pull().unwrap(),PullOutcome::NeedInput));
    }

    #[test]
    fn profile_requires_declared_bounded_shape_without_container_tags() {
        let c=catalog(&MemoryBudget::new(0));
        let mut unknown=opts(shape(PixelId::Gray8));unknown.params=None;
        let mut tagged=opts(shape(PixelId::Gray8));tagged.codec_tag=Some(0);
        for o in [unknown,tagged,opts(VideoShape{width:4097,height:1,format:PixelId::Gray8}),
            opts(VideoShape{width:4096,height:4096,format:PixelId::Rgba8})] {
            for d in [Direction::Encode,Direction::Decode] {
                assert_eq!(c.select(&cfg(d,o.clone())).err().unwrap().kind,ErrorKind::Unsupported);
            }
        }
        // Exactly 16 MiB declared; probing does not allocate the raster.
        assert!(c.select(&cfg(Direction::Decode,opts(VideoShape{width:4096,height:4096,format:PixelId::Gray8}))).is_ok());
    }

    #[test]
    fn decode_rejects_bad_packet_and_preserves_opaque_input_on_error() {
        let c=catalog(&MemoryBudget::new(0));let s=shape(PixelId::Gray8);
        let mut a=PacketAnnotations::default();a.push_side(SideData{kind:SideDataKind::DisplayMatrix,data:bytes(&[])}).unwrap();
        for (n,h,a,kind) in [(8,PacketHeader::default(),Default::default(),ErrorKind::InvalidData),
            (10,Default::default(),Default::default(),ErrorKind::InvalidData),
            (9,PacketHeader{dts:Some(t(1)),..Default::default()},Default::default(),ErrorKind::Unsupported),
            (9,PacketHeader{duration:Some(Timestamp::new(1,TimeBase::new(1,24).unwrap())),..Default::default()},Default::default(),ErrorKind::InvalidData),
            (9,Default::default(),a,ErrorKind::Unsupported)] {
            let input=Packet::new(ID,Epoch(0),bytes(&vec![4;n]),h,a).unwrap();let ptr=input.payload().as_slice().as_ptr();
            let err=dec(&c,s).push(input).unwrap_err();assert_eq!(err.error.kind,kind);
            assert_eq!(err.input.payload().as_slice().as_ptr(),ptr);
        }
    }

    #[test]
    fn encode_rejects_unrepresentable_frame_semantics_before_allocation() {
        let b=MemoryBudget::new(0);let c=catalog(&b);let s=shape(PixelId::Gray8);
        let valid=Profile{shape:s,bytes:9,clock:Some(base())}.desc();
        for idx in 0..4 {
            let mut desc=valid;let mut data=PacketAnnotations::default();
            match idx {
                0=>desc.visible.width=2,
                1=>desc.color.range=ColorRange::Limited,
                2=>(),
                _=>data.push_side(SideData{kind:SideDataKind::DisplayMatrix,data:bytes(&[])}).unwrap(),
            }
            let mut v=VideoFrame::with_annotations(ID,Epoch(0),None,desc,
                vec![PlaneLayout{offset:0,stride:3,row_bytes:3,rows:3}],bytes(&[0x5a;9]),
                FrameAnnotations::new(None,data).unwrap()).unwrap();
            if idx==2 {v=v.with_presentation(Default::default()).unwrap();}
            let err=enc(&c,s).push(Frame::Video(v)).unwrap_err();assert_eq!(err.error.kind,ErrorKind::Unsupported);
            assert_eq!(b.used(),0);
        }
    }
}
