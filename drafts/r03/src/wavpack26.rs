//! WavPack v4 lossless whole-byte S16LE/S24LE/S32LE standalone blocks and canonical member sets.
//! Uses pinned safe Rust oxideav-wavpack 0.0.4. No stripped Matroska blocks,
//! hybrid/correction, arbitrary float layouts, sub-byte widths, arbitrary multichannel layouts or container SPI.
//! Integer redundancy metadata is allowed only with both applicable CRCs valid.
//! Block CRC failure is rejected (not silently muted). Encoder uses Fast
//! decorrelation and unknown total sample count, with a contiguous epoch index.
//! Full-range S32 uses int32 reduction and a zero-weight, zero-adaptation term.
//! F32 mono/stereo and canonical surround uses FLOAT_DATA lossless metadata and preserves IEEE bits.
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamDesc, StreamId, TimeBase, Timestamp};
use fm_core::codec::{PullOutcome,SubmitStatus,PushOutcome,Decoder,Encoder};
use fm_core::frame::{AudioDesc,AudioFrame,ChannelLayout,FrameAnnotations,PcmLayout};
use fm_core::layout::{SampleId,SamplePacking};
use fm_core::packet::{PacketFlags,PacketHeader};
use fm_core::params::{AudioParams,CodecParams,MediaParams};
use fm_core::provider::{CatalogBuilder,DecodeFactory,Direction,EncodeFactory,Factory,OpenConfig,Support,BackendPolicy,Instance};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,DecodeBackend,EncodeBackend};
use fm_core::stream::StreamOptions;
use oxideav_wavpack as wp;

#[path="wavpack_surround36.rs"] mod surround;
#[path="wavpack_float46.rs"] mod float;
#[path="wavpack_float_low48.rs"] mod float_low;
#[path="wavpack_float_surround47.rs"] mod float_surround;
pub const MAX_CODED:usize=2*1024*1024;
pub const MAX_FRAMES:usize=32768;
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn no(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn cap(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}
fn backend<T>(f:impl FnOnce()->wp::Result<T>)->Result<T>{
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).map_err(|_|bad("WavPack backend bounded failure"))?
        .map_err(|_|bad("WavPack invalid/unsupported coded operation"))
}
// Use the pinned int32 reduction path with one identity decorrelation term.
// Term 1, adaptation delta zero, zero weights/history preserve residuals and
// provide the explicit terms/weights/samples required by foreign decoders.
fn encode_int32_identity(pcm:&[i32],ch:u16,index:u32)->wp::Result<Vec<u8>>{
    let mut b=if ch==1{wp::encode_block_mono_int32(pcm,index,wp::TOTAL_SAMPLES_UNKNOWN)?}else{wp::encode_block_stereo_int32(pcm,index,wp::TOTAL_SAMPLES_UNKNOWN)?};
    let mut meta=vec![0x42,1,6,0];
    if ch==1{meta.extend([0x43,1,0,0]);}else{meta.extend([3,1,0,0]);}
    meta.extend([4,ch as u8]);meta.resize(meta.len()+2*usize::from(ch),0);
    let size=(b.len()-8+meta.len())as u32;b[4..8].copy_from_slice(&size.to_le_bytes());b.splice(32..32,meta);Ok(b)
}
#[derive(Clone,Copy)]
struct Profile{rate:u32,ch:u16,base:TimeBase,sample:SampleId}
impl Profile{
    fn new(rate:u32,ch:u16)->Option<Self>{
        if !(matches!(ch,1|2)||(matches!(ch,3..=8)&&matches!(rate,44100|48000)))||wp::sample_rate_index_for(rate).is_none(){return None}
        Some(Self{rate,ch,base:TimeBase::new(1,rate).ok()?,sample:SampleId::S16Le})
    }
    fn width(self)->usize{match self.sample{SampleId::S32Le|SampleId::F32Le=>4,SampleId::S24Le=>3,_=>2}}
    fn probe(cfg:&OpenConfig,d:Direction)->Option<Self>{
        let s=cfg.stream();
        if s.kind()!=MediaKind::Audio||s.codec_name()!="wavpack"||cfg.direction()!=d||cfg.threads()!=1
            ||cfg.options().is_some()||s.codec_tag().is_some()||s.extradata().is_some()
            ||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
        let params=s.params()?;let MediaParams::Audio(a)=&params.media else{return None};
        let mut profile=Self::new(a.sample_rate_hz?,a.channels?)?;
        profile.sample=a.sample_id?;
        if !matches!(profile.sample,SampleId::S16Le|SampleId::S24Le|SampleId::S32Le|SampleId::F32Le)|| (profile.sample!=SampleId::S16Le&&!matches!(profile.rate,44100|48000))||a.packing!=Some(SamplePacking::Interleaved)
            ||params.coding!=Default::default()||s.time_base()!=Some(profile.base){return None}
        Some(profile)
    }
    fn layout(self)->ChannelLayout{use fm_core::frame::Speaker::*; match self.ch{1=>ChannelLayout::Mono,2=>ChannelLayout::Stereo,c=>{let lanes=[(0,FrontLeft),(1,FrontRight),(2,FrontCenter),(3,LowFrequency),(4,BackLeft),(5,BackRight),(8,BackCenter),(9,SideLeft),(10,SideRight)];let v:Vec<_>=lanes.into_iter().filter(|(i,_)|surround::mask(c)&(1<<i)!=0).map(|(_,s)|s).collect();ChannelLayout::ordered(&v).unwrap()}}}
    fn timing(self,pts:Option<Timestamp>,duration:Option<Timestamp>)->Result<(Timestamp,Timestamp,usize)>{
        let p=pts.ok_or_else(||bad("WavPack requires explicit PTS"))?;
        let d=duration.ok_or_else(||bad("WavPack requires explicit duration"))?;
        if p.base()!=self.base||d.base()!=self.base||d.ticks()<=0||d.ticks()>MAX_FRAMES as i64{return Err(bad("WavPack sample clock/extent"))}
        p.ticks().checked_add(d.ticks()).ok_or_else(||MediaError::new(ErrorKind::Overflow,"WavPack PTS overflow"))?;
        Ok((p,d,d.ticks() as usize))
    }
    fn admit(self,input:&[u8],frames:usize)->Result<wp::WavPackBlockHeader>{
        if input.len()>MAX_CODED{return Err(cap("WavPack packet cap"))}
        let (h,_)=backend(||wp::parse_block_header(input))?;
        let f=h.flags;
        if h.ck_size as usize+8!=input.len(){return Err(bad("WavPack exactly one full block required"))}
        if h.track_number!=0||h.track_sub_index!=0||!f.is_standalone_block()||!f.is_lossless()||f.float_data!=(self.sample==SampleId::F32Le)||(f.float_data&&f.int32_mode)||
            f.left_shift!=0||usize::from(f.bytes_per_sample())!=self.width()||f.channels_in_block()!=self.ch as u8||f.is_experimental()||
            f.reserved_bit_27||f.hybrid_shaping||f.hybrid_profile!=0||f.hybrid_noise_shaping_iir||
            f.standard_sample_rate()!=Some(self.rate)||f.mono&&f.false_stereo{return Err(no("WavPack profile requires standalone negotiated lossless sample-format block"))}
        if h.block_samples as usize!=frames||frames==0||frames>MAX_FRAMES{return Err(bad("WavPack block sample extent"))}
        if let Some(end)=h.block_index.checked_add(h.block_samples){
            // FFmpeg emits a zero total on noninitial blocks; treat that as unspecified,
            // not as a claim about the complete file from this elementary packet.
            if h.total_samples!=wp::TOTAL_SAMPLES_UNKNOWN&&!(h.total_samples==0&&h.block_index!=0)&&end>h.total_samples{return Err(bad("WavPack block exceeds declared total"))}
        }else{return Err(bad("WavPack block sample index overflow"))}
        Ok(h)
    }
    fn decode(self,p:&Packet,budget:&MemoryBudget)->Result<Frame>{
        if p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty()||p.dts().is_some_and(|x|Some(x)!=p.pts()){
            return Err(no("WavPack packet flags or annotations"))
        }
        let (pts,d,n)=self.timing(p.pts(),p.duration())?;
        let input=p.payload().as_slice();if self.ch>2{surround::check(self,input,n)?}else{self.admit(input,n)?; }
        let samples=n*usize::from(self.ch);let bytes=samples*self.width();
        if bytes>budget.limit().saturating_sub(budget.used()){return Err(cap("WavPack decoded output quota"))}
        let (pcm,crc)=if self.ch>2&&self.sample==SampleId::F32Le{float_surround::decode(self,input,n)?}else if self.ch>2{let (d,ok)=backend(||wp::decode_multichannel_stream_muted_bounded(input,samples as u64))?;(d.samples,ok&&d.channels==self.ch as usize)}else if self.sample==SampleId::F32Le{float::decode(input)?}else{backend(||{
            let (block,tail)=wp::parse_block(input)?;
            debug_assert!(tail.is_empty());
            block.decode_samples_muted()
        })?};
        if !crc||pcm.len()!=samples{return Err(bad("WavPack CRC or decoded extent mismatch"))}
        let mut raw=Vec::new();raw.try_reserve_exact(bytes).map_err(|_|cap("WavPack PCM allocation"))?;
        for v in pcm{let limit=1i64<<(self.width()*8-1);if !(-limit..limit).contains(&i64::from(v)){return Err(bad("WavPack sample overflow"))}raw.extend_from_slice(&v.to_le_bytes()[..self.width()]);}
        let desc=AudioDesc{rate:self.rate,channels:self.layout(),samples_per_channel:n,packing:PcmLayout::Interleaved};
        Ok(Frame::Audio(AudioFrame::with_typed_annotations(p.stream(),p.epoch(),Some(pts),desc,self.sample,
            SharedBytes::copy_from_slice(budget,&raw)?,FrameAnnotations::new(Some(d),Default::default())?)?))
    }
}
struct DecodeSlot{profile:Profile,budget:MemoryBudget,pending:Option<Frame>,end:bool}
impl CodecBackend<Packet,Frame> for DecodeSlot{
    fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
        if self.end{return Err(state("WavPack decoder draining"))}if self.pending.is_some(){return Ok(SubmitStatus::NeedOutput)}
        self.pending=Some(self.profile.decode(p,&self.budget)?);Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self)->Result<PullOutcome<Frame>>{Ok(match self.pending.take(){Some(x)=>PullOutcome::Item(x),None if self.end=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
    fn finish(&mut self)->Result<()>{self.end=true;Ok(())}
    fn discard(&mut self,_:Epoch)->Result<()>{self.pending=None;self.end=false;Ok(())}
}
struct EncodeSlot{profile:Profile,budget:MemoryBudget,pending:Option<Packet>,end:bool,index:u32,next:Option<i64>}
impl CodecBackend<Frame,Packet> for EncodeSlot{
    fn submit(&mut self,f:&Frame)->Result<SubmitStatus>{
        if self.end{return Err(state("WavPack encoder draining"))}if self.pending.is_some(){return Ok(SubmitStatus::NeedOutput)}
        let Frame::Audio(a)=f else{return Err(no("WavPack AudioFrame required"))};
        let (pts,d,n)=self.profile.timing(f.pts(),f.duration())?;
        if self.next.is_some_and(|x|x!=pts.ticks()){return Err(bad("WavPack PTS discontinuity requires reset"))}
        if !f.annotations().metadata().is_empty()||!f.annotations().side_data().is_empty(){return Err(no("WavPack cannot project annotations"))}
        let desc=a.desc();
        if desc.rate!=self.profile.rate||desc.channels.positions()!=self.profile.layout().positions()||desc.packing!=PcmLayout::Interleaved||
            a.format()!=self.profile.sample||desc.samples_per_channel!=n{return Err(bad("WavPack PCM geometry mismatch"))}
        let next_idx=self.index.checked_add(n as u32).filter(|x|*x!=wp::TOTAL_SAMPLES_UNKNOWN).ok_or_else(||cap("WavPack epoch index limit"))?;
        let samples=n*usize::from(self.profile.ch);if a.bytes().len()!=samples*self.profile.width(){return Err(bad("WavPack PCM sample extent"))}
        let mut pcm=Vec::new();pcm.try_reserve_exact(samples).map_err(|_|cap("WavPack encoder scratch allocation"))?;
        for v in a.bytes().chunks_exact(self.profile.width()){let mut bytes=[if v[v.len()-1]&0x80!=0{255}else{0};4];bytes[..v.len()].copy_from_slice(v);pcm.push(i32::from_le_bytes(bytes));}
        let coded=backend(||{
            let b=if self.profile.ch>2{surround::encode(&pcm,self.profile.ch,self.index,self.profile.width() as u8,self.profile.sample==SampleId::F32Le)?}
                else if self.profile.sample==SampleId::F32Le{float::encode(&pcm,self.profile.ch,self.index)?}
                else if self.profile.sample==SampleId::S32Le{encode_int32_identity(&pcm,self.profile.ch,self.index)?}
                else if self.profile.ch==1{wp::encode_block_mono_auto(&pcm,wp::DecorrProfile::Fast,self.profile.width() as u8,self.index,wp::TOTAL_SAMPLES_UNKNOWN)?}
                else{wp::encode_block_stereo_auto(&pcm,wp::DecorrProfile::Fast,self.profile.width() as u8,self.index,wp::TOTAL_SAMPLES_UNKNOWN)?};
            wp::set_stream_sample_rate(&b,self.profile.rate)
        })?;
        if self.profile.ch>2{surround::check(self.profile,&coded,n)?}else{self.profile.admit(&coded,n)?;}
        self.pending=Some(Packet::new(f.stream(),f.epoch(),SharedBytes::copy_from_slice(&self.budget,&coded)?,PacketHeader{
            pts:Some(pts),dts:Some(pts),duration:Some(d),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())?);
        self.index=next_idx;self.next=Some(pts.ticks()+d.ticks());Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self)->Result<PullOutcome<Packet>>{Ok(match self.pending.take(){Some(x)=>PullOutcome::Item(x),None if self.end=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
    fn finish(&mut self)->Result<()>{self.end=true;Ok(())}
    fn discard(&mut self,_:Epoch)->Result<()>{self.pending=None;self.end=false;self.index=0;self.next=None;Ok(())}
}
#[derive(Clone)]
struct Native(MemoryBudget);
impl DecodeFactory for Native{
    fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if Profile::probe(c,Direction::Decode).is_some(){Support::Supported}else{Support::Unsupported})}
    fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{Ok(Box::new(DecodeSlot{profile:Profile::probe(c,Direction::Decode).ok_or_else(||no("WavPack decode profile"))?,budget:self.0.clone(),pending:None,end:false}))}
}
impl EncodeFactory for Native{
    fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if Profile::probe(c,Direction::Encode).is_some(){Support::Supported}else{Support::Unsupported})}
    fn open(&self,c:&OpenConfig)->Result<Box<EncodeBackend>>{Ok(Box::new(EncodeSlot{profile:Profile::probe(c,Direction::Encode).ok_or_else(||no("WavPack encode profile"))?,budget:self.0.clone(),pending:None,end:false,index:0,next:None}))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
    let f=Native(budget.clone());
    for (name,op,factory) in [("rust.oxideav-wavpack.wavpack.decode",Operation::Decode,Factory::Decode(Box::new(f.clone()))),
        ("rust.oxideav-wavpack.wavpack.encode",Operation::Encode,Factory::Encode(Box::new(f)))]{
        b.register(Capability::new(name.into(),"wavpack".into(),vec![],MediaKind::Audio,op,Provider::NativeRust,
            "0.0.4".into(),0,Availability::DeclaredAvailable)?,factory)?;
    }Ok(())
}
pub fn fixture(action:&str,rate:u32,channels:u16,pts:i64,input:&[u8])->Result<Vec<u8>>{
    let mut profile=Profile::new(rate,channels).ok_or_else(||no("WavPack fixture rate/channels"))?;
    if action.starts_with("wavpack24-"){profile.sample=SampleId::S24Le;}
    if action.starts_with("wavpack32-"){profile.sample=SampleId::S32Le;}
    if action.starts_with("wavpackf32-"){profile.sample=SampleId::F32Le;}
    let dir=match action{"wavpack-decode"|"wavpack24-decode"|"wavpack32-decode"|"wavpackf32-decode"=>Direction::Decode,"wavpack-encode"|"wavpack24-encode"|"wavpack32-encode"|"wavpackf32-encode"=>Direction::Encode,_=>return Err(no("WavPack fixture action"))};
    let n=if dir==Direction::Decode{
        if input.len()>MAX_CODED{return Err(cap("WavPack fixture packet cap"))}
        let (h,_)=backend(||wp::parse_block_header(input))?;h.block_samples as usize
    }else{
        let lane=usize::from(channels)*profile.width();if input.len()%lane!=0{return Err(bad("WavPack fixture PCM extent"))}input.len()/lane
    };
    if n==0||n>MAX_FRAMES{return Err(cap("WavPack fixture frame cap"))}
    let budget=MemoryBudget::new(MAX_CODED*2);
    let s=StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,"wavpack",StreamOptions{
        time_base:Some(profile.base),params:Some(CodecParams{media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(rate),
            channels:Some(channels),sample_id:Some(profile.sample),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),..Default::default()})?;
    let cfg=OpenConfig::new(s,dir,BackendPolicy::Exact(Provider::NativeRust),1)?;
    let mut b=CatalogBuilder::new();register(&mut b,&budget)?;let cat=b.freeze();
    let pts=Some(Timestamp::new(pts,profile.base));let d=Some(Timestamp::new(n as i64,profile.base));
    match cat.select(&cfg)?.open()?.instance{
        Instance::Decode(mut dec)=>{
            let pkt=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,input)?,PacketHeader{pts,duration:d,..Default::default()},Default::default())?;
            match dec.push(pkt){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("WavPack fixture backpressure")),Err(e)=>return Err(e.error)}dec.finish()?;
            let PullOutcome::Item(frame)=dec.pull()? else{return Err(state("WavPack fixture missing frame"))};
            fm_core::stream_contract::validate_frame_against_stream(cfg.stream(),&frame)?;
            if frame.pts()!=pts||frame.duration()!=d||!matches!(dec.pull()?,PullOutcome::Eof){return Err(state("WavPack decoded clock/drain mismatch"))}
            let Frame::Audio(a)=frame else{return Err(state("WavPack fixture not audio"))};Ok(a.bytes().to_vec())
        }
        Instance::Encode(mut enc)=>{
            let a=AudioFrame::with_typed_annotations(StreamId(0),Epoch(0),pts,
                AudioDesc{rate,channels:profile.layout(),samples_per_channel:n,packing:PcmLayout::Interleaved},
                profile.sample,SharedBytes::copy_from_slice(&budget,input)?,FrameAnnotations::new(d,Default::default())?)?;
            match enc.push(Frame::Audio(a)){Ok(PushOutcome::Accepted)=>{},Ok(_)=>return Err(state("WavPack fixture backpressure")),Err(e)=>return Err(e.error)}enc.finish()?;
            let PullOutcome::Item(pkt)=enc.pull()? else{return Err(state("WavPack fixture missing packet"))};
            if pkt.pts()!=pts||pkt.duration()!=d||!matches!(enc.pull()?,PullOutcome::Eof){return Err(state("WavPack coded clock/drain mismatch"))}
            Ok(pkt.payload().as_slice().to_vec())
        }
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn lossless_roundtrip_crc_and_profile_rejections(){
        for ch in [1,2]{
            let raw:Vec<u8>=[-32768i16,32767,0,-1,1,2345,-12345,0].into_iter().cycle().take(128*usize::from(ch)).flat_map(i16::to_le_bytes).collect();
            let q=fixture("wavpack-encode",48000,ch,-17,&raw).unwrap();
            assert_eq!(fixture("wavpack-decode",48000,ch,-17,&q).unwrap(),raw);
            let mut corrupted=q.clone();corrupted[28]^=1;assert!(fixture("wavpack-decode",48000,ch,-17,&corrupted).is_err());
            assert!(fixture("wavpack-decode",44100,ch,-17,&q).is_err());
            assert!(fixture("wavpack-decode",48000,3-ch,-17,&q).is_err());
            assert!(fixture("wavpack-decode",48000,ch,-17,&q[..q.len()-1]).is_err());
        }
    }
    #[test]fn float_ieee_payloads_and_profile_rejections(){
        for ch in 1..=8{for normal in [0x3f123456u32,0x01000001u32]{
            let raw:Vec<u8>=[0,0x80000000,normal,0xbf123456,0x00000001,0x807fffff,0x7f800000,0x7fc12345,0x7f800001].into_iter().map(|v|if normal==0x01000001&&v==0xbf123456{0x81000001}else{v}).cycle().take(128*usize::from(ch)).flat_map(u32::to_le_bytes).collect();
            let q=fixture("wavpackf32-encode",48000,ch,-17,&raw).unwrap();assert_eq!(fixture("wavpackf32-decode",48000,ch,-17,&q).unwrap(),raw);
            assert!(fixture("wavpack32-decode",48000,ch,-17,&q).is_err());assert!(fixture("wavpackf32-decode",32000,ch,-17,&q).is_err());let mut corrupted=q.clone();corrupted[28]^=1;assert!(fixture("wavpackf32-decode",48000,ch,-17,&corrupted).is_err());
        }}assert!(fixture("wavpackf32-encode",48000,9,-17,&[0;36]).is_err());
    }
    #[test]fn canonical_six_one_and_seven_one_layout_roundtrip_s16(){
        use fm_core::frame::Speaker::*;
        let seven=Profile::new(48000,7).unwrap();let eight=Profile::new(48000,8).unwrap();
        assert_eq!(seven.layout().positions(),&[FrontLeft,FrontRight,FrontCenter,LowFrequency,BackCenter,SideLeft,SideRight]);
        assert_eq!(eight.layout().positions(),&[FrontLeft,FrontRight,FrontCenter,LowFrequency,BackLeft,BackRight,SideLeft,SideRight]);
        for ch in [7,8]{let raw:Vec<u8>=(0..128*usize::from(ch)).flat_map(|i|((i*73+11)as i16).to_le_bytes()).collect();let q=fixture("wavpack-encode",48000,ch,-17,&raw).unwrap();assert_eq!(fixture("wavpack-decode",48000,ch,-17,&q).unwrap(),raw);assert_eq!(&q[32..35],&[0x4d,2,ch as u8]);let mut wrong=q.clone();wrong[36]^=1;assert!(fixture("wavpack-decode",48000,ch,-17,&wrong).is_err());}
    }
    #[test]fn full_32bit_roundtrip_and_depth_rejection(){
        for ch in 1..=8{let raw:Vec<u8>=[i32::MIN,i32::MAX,0,-1,1,234567890,-123456789,0].into_iter().cycle().take(128*usize::from(ch)).flat_map(i32::to_le_bytes).collect();let q=fixture("wavpack32-encode",48000,ch,-17,&raw).unwrap();assert_eq!(fixture("wavpack32-decode",48000,ch,-17,&q).unwrap(),raw);assert!(fixture("wavpack24-decode",48000,ch,-17,&q).is_err());assert!(fixture("wavpack32-decode",32000,ch,-17,&q).is_err());assert!(fixture("wavpack32-encode",48000,9,-17,&[0;36]).is_err());}
    }
    #[test]fn packed_24bit_roundtrip_and_depth_rejection(){
        for ch in 1..=8{
            let raw:Vec<u8>=[-8388608i32,8388607,0,-1,1,234567,-1234567,0].into_iter().cycle().take(128*usize::from(ch)).flat_map(|x|{let a=x.to_le_bytes();[a[0],a[1],a[2]]}).collect();
            let q=fixture("wavpack24-encode",48000,ch,-17,&raw).unwrap();
            assert_eq!(fixture("wavpack24-decode",48000,ch,-17,&q).unwrap(),raw);
            assert!(fixture("wavpack-decode",48000,ch,-17,&q).is_err());
            assert!(fixture("wavpack24-decode",32000,ch,-17,&q).is_err());
        }
    }
    #[test]fn contiguous_encoder_clock_and_index_backpressure_reset(){
        let profile=Profile::new(48000,1).unwrap();
        let budget=MemoryBudget::new(1<<20);
        let mut slot=EncodeSlot{profile,budget:budget.clone(),pending:None,end:false,index:0,next:None};
        let raw=[0;512];
        let make=|t:i64|{
            Frame::Audio(AudioFrame::with_typed_annotations(StreamId(3),Epoch(1),Some(Timestamp::new(t,profile.base)),
                AudioDesc{rate:profile.rate,channels:profile.layout(),samples_per_channel:256,packing:PcmLayout::Interleaved},
                SampleId::S16Le,SharedBytes::copy_from_slice(&MemoryBudget::new(512),&raw).unwrap(),
                FrameAnnotations::new(Some(Timestamp::new(256,profile.base)),Default::default()).unwrap()).unwrap())
        };
        let a=make(-30);let b=make(226);
        assert!(matches!(slot.submit(&a).unwrap(),SubmitStatus::Accepted));assert!(matches!(slot.submit(&b).unwrap(),SubmitStatus::NeedOutput));
        let PullOutcome::Item(p)=slot.receive().unwrap()else{panic!("missing packet")};
        assert_eq!(profile.admit(p.payload().as_slice(),256).unwrap().block_index,0);
        assert!(slot.submit(&make(227)).is_err());assert_eq!(slot.index,256);
        assert!(matches!(slot.submit(&b).unwrap(),SubmitStatus::Accepted));
        let PullOutcome::Item(p)=slot.receive().unwrap()else{panic!("missing packet")};
        assert_eq!(profile.admit(p.payload().as_slice(),256).unwrap().block_index,256);
        slot.discard(Epoch(2)).unwrap();assert_eq!(slot.index,0);assert!(slot.next.is_none());
        assert!(matches!(slot.submit(&a).unwrap(),SubmitStatus::Accepted));
    }
}
