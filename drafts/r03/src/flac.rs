//! Native FLAC frame codec provider, not a container demuxer/muxer.
//! Canonical FLAC 1–8 channel signed PCM16, PCM24 or PCM32. The caller supplies sample-clock PTS,
//! rate, channels and exact duration; fixed-block frame indices are not PTS.
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, TimeBase, Timestamp};
use fm_core::codec::{PullOutcome,SubmitStatus};
use fm_core::frame::{AudioDesc,AudioFrame,ChannelLayout,FrameAnnotations,PcmLayout};
use fm_core::layout::{SampleId,SamplePacking};
use fm_core::packet::{PacketFlags,PacketHeader};
use fm_core::params::MediaParams;
use fm_core::provider::{CatalogBuilder,DecodeFactory,Direction,EncodeFactory,Factory,OpenConfig,Support};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,DecodeBackend,EncodeBackend};
fn invalid(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,m)}
fn unsupported(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
fn resource(m:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,m)}
/// RFC 9639 channel assignment 0..7, in elementary subframe order.
pub fn channel_layout(ch:u16)->Result<ChannelLayout>{
    use fm_core::frame::Speaker::*;
    let list:&[_]=match ch{
        1=>return Ok(ChannelLayout::Mono),2=>return Ok(ChannelLayout::Stereo),
        3=>&[FrontLeft,FrontRight,FrontCenter],
        4=>&[FrontLeft,FrontRight,BackLeft,BackRight],
        5=>&[FrontLeft,FrontRight,FrontCenter,BackLeft,BackRight],
        6=>&[FrontLeft,FrontRight,FrontCenter,LowFrequency,BackLeft,BackRight],
        7=>&[FrontLeft,FrontRight,FrontCenter,LowFrequency,BackCenter,SideLeft,SideRight],
        8=>&[FrontLeft,FrontRight,FrontCenter,LowFrequency,BackLeft,BackRight,SideLeft,SideRight],
        _=>return Err(unsupported("FLAC channel count must be 1..=8")),
    };ChannelLayout::ordered(list)
}
#[derive(Clone,Copy)]
struct Profile{rate:u32,channels:u16,clock:TimeBase,sample:SampleId}
impl Profile{
    fn probe(cfg:&OpenConfig,d:Direction)->Option<Self>{
        let s=cfg.stream();
        if s.kind()!=MediaKind::Audio||s.codec_name()!="flac"||cfg.direction()!=d||cfg.threads()!=1
            ||cfg.options().is_some()||s.codec_tag().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None;}
        let params=s.params()?;let MediaParams::Audio(a)=&params.media else{return None;};
        let rate=a.sample_rate_hz.filter(|r|(1..=384000).contains(r))?;
        let channels=a.channels.filter(|c|(1..=8).contains(c))?;
        let sample=a.sample_id.filter(|s|matches!(s,SampleId::S16Le|SampleId::S24Le|SampleId::S32Le))?;
        if a.packing!=Some(SamplePacking::Interleaved)||params.coding!=Default::default(){return None;}
        let clock=s.time_base()?;
        if (clock.num(),clock.den())!=(1,rate){return None;}
        // No unexamined codec extradata accepted: this narrow frame provider
        // has explicit format facts supplied by the caller instead.
        if s.extradata().is_some(){return None;}
        Some(Self{rate,channels,clock,sample})
    }
    fn layout(self)->Result<ChannelLayout>{channel_layout(self.channels)}
    fn timing(self,pts:Option<Timestamp>,duration:Option<Timestamp>)->Result<(Timestamp,Timestamp,usize)>{
        let p=pts.ok_or_else(||invalid("FLAC frame requires sample-clock PTS"))?;
        let d=duration.ok_or_else(||invalid("FLAC frame requires known duration"))?;
        if p.base()!=self.clock||d.base()!=self.clock||p.ticks()<0||d.ticks()<=0{return Err(invalid("invalid FLAC sample clock"));}
        let frames=usize::try_from(d.ticks()).map_err(|_|resource("FLAC frame count"))?;
        if frames>crate::MAX_FLAC_BLOCK_FRAMES{return Err(resource("FLAC block exceeds draft limit"));}
        Ok((p,d,frames))
    }
}
struct Slot<O,F>{pending:Option<O>,ended:bool,map:F}
impl<I,O,F:Fn(&I)->Result<O>> CodecBackend<I,O> for Slot<O,F>{
    fn submit(&mut self,input:&I)->Result<SubmitStatus>{
        if self.ended{return Err(MediaError::new(ErrorKind::InvalidState,"closed FLAC session"));}
        if self.pending.is_some(){return Ok(SubmitStatus::NeedOutput);}
        self.pending=Some((self.map)(input)?);Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self)->Result<PullOutcome<O>>{Ok(match self.pending.take(){Some(o)=>PullOutcome::Item(o),None if self.ended=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
    fn finish(&mut self)->Result<()>{self.ended=true;Ok(())}
    fn discard(&mut self,_:Epoch)->Result<()>{self.ended=false;self.pending=None;Ok(())}
}
#[derive(Clone)]
struct FactoryImpl(MemoryBudget);
impl DecodeFactory for FactoryImpl{
    fn probe(&self,cfg:&OpenConfig)->Result<Support>{Ok(if Profile::probe(cfg,Direction::Decode).is_some(){Support::Supported}else{Support::Unsupported})}
    fn open(&self,cfg:&OpenConfig)->Result<Box<DecodeBackend>>{
        let profile=Profile::probe(cfg,Direction::Decode).ok_or_else(||unsupported("unsupported FLAC format"))?;
        let budget=self.0.clone();
        Ok(Box::new(Slot{pending:None,ended:false,map:move|packet:&Packet|{
            if packet.flags().corrupt||packet.flags().discard||!packet.metadata().is_empty()||!packet.side_data().is_empty(){return Err(unsupported("unsupported FLAC flags/annotations"));}
            let (pts,duration,frames)=profile.timing(packet.pts(),packet.duration())?;
            if packet.dts().is_some_and(|x|x!=pts){return Err(unsupported("FLAC DTS differs from PTS"));}
            if packet.payload().len()>crate::MAX_FLAC_FRAME_BYTES{return Err(resource("FLAC frame exceeds coded cap"));}
            let lane=usize::from(profile.sample.lane().bytes);
            let expected=frames*usize::from(profile.channels)*lane;
            if expected>budget.limit().saturating_sub(budget.used()){return Err(resource("FLAC decoded output quota"));}
            let decoded=crate::flac_decode::decode_frame_width(packet.payload().as_slice(),profile.rate,profile.channels,(lane*8) as u8)?;
            if decoded.frames!=frames||decoded.pcm.len()*lane!=expected{return Err(invalid("FLAC declared frame count mismatch"));}
            if decoded.variable&&decoded.number!=pts.ticks() as u64{return Err(invalid("FLAC variable-block sample number mismatch"));}
            let mut raw=Vec::new();raw.try_reserve_exact(expected).map_err(|_|resource("FLAC PCM scratch allocation"))?;
            for v in decoded.pcm {raw.extend_from_slice(&v.to_le_bytes()[..lane]);}
            let desc=AudioDesc{rate:profile.rate,channels:profile.layout()?,samples_per_channel:frames,packing:PcmLayout::Interleaved};
            Ok(Frame::Audio(AudioFrame::with_typed_annotations(packet.stream(),packet.epoch(),Some(pts),desc,profile.sample,SharedBytes::copy_from_slice(&budget,&raw)?,FrameAnnotations::new(Some(duration),Default::default())?)?))
        }}))
    }
}
impl EncodeFactory for FactoryImpl{
    fn probe(&self,cfg:&OpenConfig)->Result<Support>{Ok(if Profile::probe(cfg,Direction::Encode).is_some(){Support::Supported}else{Support::Unsupported})}
    fn open(&self,cfg:&OpenConfig)->Result<Box<EncodeBackend>>{
        let profile=Profile::probe(cfg,Direction::Encode).ok_or_else(||unsupported("unsupported FLAC format"))?;
        let budget=self.0.clone();
        Ok(Box::new(Slot{pending:None,ended:false,map:move|frame:&Frame|{
            let Frame::Audio(a)=frame else{return Err(unsupported("FLAC requires audio"));};
            if !frame.annotations().metadata().is_empty()||!frame.annotations().side_data().is_empty(){return Err(unsupported("FLAC cannot project opaque frame annotations"));}
            let (pts,duration,frames)=profile.timing(frame.pts(),frame.duration())?;
            if a.desc().rate!=profile.rate||a.desc().channels!=profile.layout()?||a.desc().packing!=PcmLayout::Interleaved||a.format()!=profile.sample||a.desc().samples_per_channel!=frames{return Err(invalid("FLAC frame geometry mismatch"));}
            let coded=if profile.sample==SampleId::S16Le {
                let mut pcm=Vec::new();pcm.try_reserve_exact(frames*usize::from(profile.channels)).map_err(|_|resource("FLAC PCM scratch allocation"))?;
                for b in a.bytes().chunks_exact(2){pcm.push(i16::from_le_bytes([b[0],b[1]]));}
                crate::flac_encode::encode_frame(&pcm,profile.rate,profile.channels,pts.ticks() as u64)?
            } else if profile.sample==SampleId::S24Le {
                let mut pcm=Vec::new();pcm.try_reserve_exact(frames*usize::from(profile.channels)).map_err(|_|resource("FLAC PCM scratch allocation"))?;
                for b in a.bytes().chunks_exact(3){pcm.push(i32::from_le_bytes([b[0],b[1],b[2],if b[2]&0x80!=0 {255}else{0}]));}
                crate::flac_encode::encode_frame24(&pcm,profile.rate,profile.channels,pts.ticks() as u64)?
            } else {
                let mut pcm=Vec::new();pcm.try_reserve_exact(frames*usize::from(profile.channels)).map_err(|_|resource("FLAC PCM scratch allocation"))?;
                for b in a.bytes().chunks_exact(4){pcm.push(i32::from_le_bytes([b[0],b[1],b[2],b[3]]));}
                crate::flac_encode::encode_frame32(&pcm,profile.rate,profile.channels,pts.ticks() as u64)?
            };
            Packet::new(frame.stream(),frame.epoch(),SharedBytes::copy_from_slice(&budget,&coded)?,PacketHeader{pts:Some(pts),duration:Some(duration),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())
        }}))
    }
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
    let f=FactoryImpl(budget.clone());
    for (op,label,factory) in [(Operation::Decode,"decode",Factory::Decode(Box::new(f.clone()))),(Operation::Encode,"encode",Factory::Encode(Box::new(f)))]{
        b.register(Capability::new(format!("native.flac.{label}"),"flac".into(),vec![],MediaKind::Audio,op,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,factory)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests{
    use super::*;
    use fm_core::{StreamDesc,StreamId,codec::{Decoder,Encoder,PushOutcome},params::{AudioParams,CodecParams},provider::{BackendPolicy,Instance},stream::StreamOptions};
    fn cfg(ch:u16,direction:Direction)->OpenConfig{
        OpenConfig::new(StreamDesc::new(StreamId(4),Epoch(2),MediaKind::Audio,"flac",StreamOptions{time_base:Some(TimeBase::new(1,44100).unwrap()),
            params:Some(CodecParams{media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(44100),channels:Some(ch),sample_id:Some(SampleId::S16Le),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),..Default::default()}).unwrap(),direction,BackendPolicy::Exact(Provider::NativeRust),1).unwrap()
    }
    #[test]
    fn actual_flac_factories_roundtrip_nonzero_sample_number_and_crc(){
        let budget=MemoryBudget::new(256*1024);let base=TimeBase::new(1,44100).unwrap();
        let pts=Some(Timestamp::new(12345,base));let duration=Some(Timestamp::new(64,base));
        for ch in 1u16..=8{
            let raw:Vec<u8>=(0..64*ch).flat_map(|i|((i as i16)*37-2000).to_le_bytes()).collect();
            let catalog=crate::catalog(&budget).unwrap();
            let (ec,dc)=(cfg(ch,Direction::Encode),cfg(ch,Direction::Decode));
            let Instance::Encode(mut enc)=catalog.select(&ec).unwrap().open().unwrap().instance else{panic!()};
            let Instance::Decode(mut dec)=catalog.select(&dc).unwrap().open().unwrap().instance else{panic!()};
            let desc=AudioDesc{rate:44100,channels:channel_layout(ch).unwrap(),samples_per_channel:64,packing:PcmLayout::Interleaved};
            let f=Frame::Audio(AudioFrame::with_annotations(StreamId(4),Epoch(2),pts,desc,SharedBytes::copy_from_slice(&budget,&raw).unwrap(),FrameAnnotations::new(duration,Default::default()).unwrap()).unwrap());
            assert!(matches!(enc.push(f).unwrap(),PushOutcome::Accepted));enc.finish().unwrap();
            let PullOutcome::Item(p)=enc.pull().unwrap() else{panic!()};
            assert_eq!(p.pts(),pts);assert_eq!(p.duration(),duration);assert!(p.flags().key);
            assert!(matches!(enc.pull().unwrap(),PullOutcome::Eof));
            let mut corrupted=p.payload().as_slice().to_vec();let last=corrupted.len()-1;corrupted[last]^=1;
            let bad=Packet::new(p.stream(),p.epoch(),SharedBytes::copy_from_slice(&budget,&corrupted).unwrap(),PacketHeader{pts,duration,..Default::default()},Default::default()).unwrap();
            let err=dec.push(bad).unwrap_err();assert_eq!(err.input.payload().as_slice(),corrupted.as_slice());drop(err);
            let Instance::Decode(mut dec)=catalog.select(&dc).unwrap().open().unwrap().instance else{panic!()};
            accepted_decode(&mut dec,p);
            let PullOutcome::Item(frame)=dec.pull().unwrap() else{panic!()};
            assert_eq!((frame.pts(),frame.duration()),(pts,duration));
            let Frame::Audio(a)=frame else{panic!()};assert_eq!(a.bytes(),raw);assert_eq!(a.desc().channels,channel_layout(ch).unwrap());
            assert!(matches!(dec.pull().unwrap(),PullOutcome::Eof));drop(a);assert_eq!(budget.used(),0);
        }
    }
    #[test]
    fn surround_requires_canonical_order_not_just_channel_count(){
        use fm_core::frame::Speaker::*;
        let budget=MemoryBudget::new(16*1024);let base=TimeBase::new(1,44100).unwrap();
        let catalog=crate::catalog(&budget).unwrap();
        let Instance::Encode(mut e)=catalog.select(&cfg(6,Direction::Encode)).unwrap().open().unwrap().instance else{panic!()};
        // Same six named speakers, but LFE before center. No silent relabeling.
        let swapped=ChannelLayout::ordered(&[FrontLeft,FrontRight,LowFrequency,FrontCenter,BackLeft,BackRight]).unwrap();
        let f=Frame::Audio(AudioFrame::with_annotations(StreamId(4),Epoch(2),Some(Timestamp::new(0,base)),
            AudioDesc{rate:44100,channels:swapped,samples_per_channel:1,packing:PcmLayout::Interleaved},
            SharedBytes::copy_from_slice(&budget,&[0;12]).unwrap(),FrameAnnotations::new(Some(Timestamp::new(1,base)),Default::default()).unwrap()).unwrap());
        assert!(e.push(f).is_err());
        assert!(channel_layout(9).is_err());
    }
    fn accepted_decode(d:&mut fm_core::session::GuardedDecoder,p:Packet){assert!(matches!(d.push(p).unwrap(),PushOutcome::Accepted));d.finish().unwrap();}
}
