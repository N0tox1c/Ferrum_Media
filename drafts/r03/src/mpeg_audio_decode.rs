//! Single coded-frame MPEG audio adapter. Actual synthesis/reservoir/DSP is
//! Symphonia (MPL-2.0), not FFmpeg. No free format, concealment promises,
//! gapless tags, trimming, CRC validation, demuxing, or encoding.
use fm_core::codec::{PullOutcome,SubmitStatus};
use fm_core::frame::{AudioDesc,AudioFrame,ChannelLayout,FrameAnnotations,PcmLayout};
use fm_core::layout::{SampleId,SamplePacking};
use fm_core::params::MediaParams;
use fm_core::provider::{CatalogBuilder,DecodeFactory,Direction,Factory,OpenConfig,Support};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,DecodeBackend};
use fm_core::{Epoch,ErrorKind,Frame,MediaError,MemoryBudget,Packet,Result,SharedBytes,TimeBase,Timestamp};
use symphonia_bundle_mp3::MpaDecoder;
use symphonia_core::{audio::{AudioBufferRef,Signal},codecs::{CodecParameters,Decoder,DecoderOptions,CODEC_TYPE_MP1,CODEC_TYPE_MP2,CODEC_TYPE_MP3},formats::Packet as Wire};
use std::panic::{catch_unwind,AssertUnwindSafe};

fn bad(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,m)}
fn no(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
#[derive(Clone,Copy)]struct Fmt{layer:u8,rate:u32,ch:usize,base:TimeBase}
impl Fmt {
    fn probe(cfg:&OpenConfig,layer:u8)->Option<Self>{
        let s=cfg.stream();
        if cfg.direction()!=Direction::Decode||cfg.threads()!=1||cfg.options().is_some()||s.kind()!=MediaKind::Audio
            || s.codec_name()!=name(layer)||s.extradata().is_some()||s.codec_tag().is_some()
            || !s.metadata().is_empty()||!s.side_data().is_empty(){return None;}
        let p=s.params()?;let MediaParams::Audio(a)=&p.media else{return None};
        if p.coding!=Default::default()||a.sample_id!=Some(SampleId::F32Le)||a.packing!=Some(SamplePacking::Interleaved){return None;}
        let rate=a.sample_rate_hz?;let ch=a.channels? as usize;let base=s.time_base()?;
        if !matches!(rate,8000|11025|12000|16000|22050|24000|32000|44100|48000)||!(1..=2).contains(&ch)||base!=TimeBase::new(1,rate).ok()?{return None;}
        Some(Self{layer,rate,ch,base})
    }
}
fn name(layer:u8)->&'static str{match layer{1=>"mp1",2=>"mp2",_=>"mp3"}}
fn build(f:Fmt)->Result<MpaDecoder>{
    let mut cp=CodecParameters::new();cp.for_codec(match f.layer{1=>CODEC_TYPE_MP1,2=>CODEC_TYPE_MP2,_=>CODEC_TYPE_MP3}).with_sample_rate(f.rate);
    MpaDecoder::try_new(&cp,&DecoderOptions::default()).map_err(|_|no("MPEG decoder unavailable"))
}
// Returns coded samples per channel; do not let upstream silently ignore surplus bytes.
fn validate(f:Fmt,b:&[u8])->Result<usize>{
    let h=b.get(..4).ok_or_else(||bad("short MPEG header"))?;
    if h[0]!=255||h[1]&224!=224||4-((h[1]>>1)&3)!=f.layer||h[3]&3==2{return Err(bad("MPEG header/layer mismatch"));}
    if h[3]&3!=0{return Err(no("MPEG de-emphasis filter not implemented"));}
    let v=(h[1]>>3)&3;let divisor=match v{3=>1,2=>2,0=>4,_=>return Err(bad("reserved MPEG version"))};
    let rate=*([44100,48000,32000].get(((h[2]>>2)&3)as usize).ok_or_else(||bad("reserved MPEG rate"))?)/divisor;
    if rate!=f.rate||(if h[3]>>6==3{1}else{2})!=f.ch{return Err(bad("MPEG stream geometry changed"));}
    if f.layer==3{let hdr=crate::mpeg_audio::MpegAudioHeader::parse(b)?;return if b.len()==hdr.frame_bytes{Ok(hdr.samples_per_frame as usize)}else{Err(bad("expected one complete MP3 frame"))};}
    let i=usize::from(h[2]>>4);if i==0{return Err(no("free-format MPEG audio"))}if i==15{return Err(bad("reserved MPEG bitrate"))}
    let kbps=match (v==3,f.layer){
        (true,1)=>[32,64,96,128,160,192,224,256,288,320,352,384,416,448],
        (true,2)=>[32,48,56,64,80,96,112,128,160,192,224,256,320,384],
        (false,1)=>[32,48,56,64,80,96,112,128,144,160,176,192,224,256],
        _=>[8,16,24,32,40,48,56,64,80,96,112,128,144,160]
    }[i-1];
    let padding=u32::from((h[2]>>1)&1);
    let extent=if f.layer==1{4*(12*1000*kbps/rate+padding)}else{144*1000*kbps/rate+padding};
    if b.len()!=extent as usize{return Err(bad("expected one complete MPEG audio frame"))}Ok(if f.layer==1{384}else{1152})
}
// Do not accept upstream concealment of a Layer III reservoir underflow as decoded audio.
// ISO side info has fixed-length granule/channel records. Bound every read and account
// for the byte of stuffing after a non-aligned aggregate part2_3_length.
fn remaining(f:Fmt,b:&[u8],available:usize)->Result<usize>{
    if f.layer!=3{return Ok(0)}
    let h=crate::mpeg_audio::MpegAudioHeader::parse(b)?;
    let v1=h.version==crate::mpeg_audio::MpegVersion::Mpeg1;
    let side_n=match(v1,f.ch){(true,1)=>17,(true,_)=>32,(false,1)=>9,(false,_)=>17};
    let start=4+2*usize::from(h.has_crc);let side=b.get(start..start+side_n).ok_or_else(||bad("short MPEG side info"))?;
    let bits=|off:usize,n:usize|->Result<usize>{let mut val=0;for i in off..off+n{let x=side.get(i/8).ok_or_else(||bad("short MPEG granule side info"))?;val=(val<<1)+usize::from((x>>(7-i%8))&1)}Ok(val)};
    let back=bits(0,if v1{9}else{8})?;if back>available{return Err(bad("MPEG Layer III reservoir underflow; seek needs preroll"))}
    let mut at=match(v1,f.ch){(true,1)=>18,(true,_)=>20,(false,1)=>9,(false,_)=>10};
    let mut used=0;for _ in 0..(if v1{2}else{1})*f.ch{used+=bits(at,12)?;at+=if v1{59}else{63};}
    (back+b.len()-start-side_n).checked_sub(used.div_ceil(8)).ok_or_else(||bad("truncated MPEG Layer III main data"))
}
struct Session{reservoir:usize,f:Fmt,budget:MemoryBudget,d:MpaDecoder,out:Option<Frame>,next:Option<i64>,closed:bool}
impl CodecBackend<Packet,Frame> for Session{
    fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
        if self.closed{return Err(bad("MPEG ingress closed"));}if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
        let f=self.f;let b=p.payload().as_slice();let n=validate(f,b)?;let r=remaining(f,b,self.reservoir)?;let dur=Timestamp::new(n as i64,f.base);
        if p.duration().is_some_and(|x|x!=dur)||p.pts().is_some_and(|x|x.base()!=f.base)||p.dts().is_some()&&p.dts()!=p.pts()
            ||p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty(){return Err(no("MPEG timing/trim/annotations not supported"))}
        if self.next.zip(p.pts()).is_some_and(|(x,t)|x!=t.ticks()){return Err(bad("MPEG discontinuity requires reset"))}
        let next=p.pts().map(|t|t.ticks()).or(self.next).map(|t|t.checked_add(n as i64).ok_or_else(||bad("MPEG timestamp overflow"))).transpose()?;
        let mut bytes=SharedBytes::copy_from_slice(&self.budget,&[0;1152*2*4][..n*f.ch*4])?;
        let dst=bytes.make_mut_in(&self.budget)?;let pkt=Wire::new_from_slice(0,0,n as u64,b);
        catch_unwind(AssertUnwindSafe(||->Result<()>{
            let pcm=self.d.decode(&pkt).map_err(|_|bad("MPEG audio decode failed"))?;
            let AudioBufferRef::F32(a)=pcm else{return Err(bad("unexpected MPEG sample format"))};
            if a.spec().rate!=f.rate||a.spec().channels.count()!=f.ch||a.frames()!=n{return Err(bad("MPEG output geometry mismatch"))}
            for c in 0..f.ch{for(t,&v)in a.chan(c).iter().enumerate(){if !v.is_finite(){return Err(bad("nonfinite MPEG synthesis"))}
                let o=(t*f.ch+c)*4;dst[o..o+4].copy_from_slice(&v.to_le_bytes());}}Ok(())
        })).map_err(|_|bad("MPEG synthesis rejected damaged input"))??;
        let desc=AudioDesc{rate:f.rate,channels:if f.ch==1{ChannelLayout::Mono}else{ChannelLayout::Stereo},samples_per_channel:n,packing:PcmLayout::Interleaved};
        self.out=Some(Frame::Audio(AudioFrame::with_typed_annotations(p.stream(),p.epoch(),p.pts(),desc,SampleId::F32Le,bytes,FrameAnnotations::new(Some(dur),Default::default())?)?));
        self.next=next;self.reservoir=r;Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self)->Result<PullOutcome<Frame>>{Ok(match self.out.take(){Some(x)=>PullOutcome::Item(x),None if self.closed=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
    fn finish(&mut self)->Result<()>{self.closed=true;Ok(())}
    fn discard(&mut self,_:Epoch)->Result<()>{self.d=build(self.f)?;self.closed=false;self.out=None;self.next=None;self.reservoir=0;Ok(())}
}
struct Native(u8,MemoryBudget);
impl DecodeFactory for Native{
    fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if Fmt::probe(c,self.0).is_some(){Support::Supported}else{Support::Unsupported})}
    fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{let f=Fmt::probe(c,self.0).ok_or_else(||no("unsupported MPEG configuration"))?;
        Ok(Box::new(Session{reservoir:0,d:build(f)?,f,budget:self.1.clone(),out:None,next:None,closed:false}))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{for layer in 1..=3{
    let id=name(layer);b.register(Capability::new(format!("symphonia.{id}.decode"),id.into(),vec![],MediaKind::Audio,Operation::Decode,Provider::NativeRust,"0.5.5".into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(layer,budget.clone()))))?;
}Ok(())}

#[cfg(test)]mod tests{
    use super::*;use fm_core::{StreamId,StreamDesc};use fm_core::params::{CodecParams,AudioParams};
    use fm_core::provider::{Instance,BackendPolicy};use fm_core::codec::{Decoder as _,PushOutcome};
    use fm_core::packet::PacketHeader;use fm_core::stream::StreamOptions;
    fn cfg(l:u8)->OpenConfig{OpenConfig::new(StreamDesc::new(StreamId(3),Epoch(1),MediaKind::Audio,name(l),StreamOptions{
        time_base:Some(TimeBase::new(1,44100).unwrap()),params:Some(CodecParams{media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(44100),channels:Some(2),sample_id:Some(SampleId::F32Le),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),..Default::default()}).unwrap(),Direction::Decode,BackendPolicy::Exact(Provider::NativeRust),1).unwrap()}
    fn silence(l:u8)->Vec<u8>{let(n,h)=match l{1=>(136,0xffff4000u32),2=>(417,0xfffd8000),_=>(104,0xfffb1000)};let mut b=vec![0;n];b[..4].copy_from_slice(&h.to_be_bytes());b}
    fn packet(b:&[u8],pts:i64,e:u64)->Packet{Packet::new(StreamId(3),Epoch(e),SharedBytes::copy_from_slice(&MemoryBudget::new(b.len()),b).unwrap(),PacketHeader{pts:Some(Timestamp::new(pts,TimeBase::new(1,44100).unwrap())),..Default::default()},Default::default()).unwrap()}
    #[test]fn all_layers_actual_synthesis_backpressure_drain_reset(){for l in 1..=3{
        let mut b=CatalogBuilder::new();register(&mut b,&MemoryBudget::new(9216)).unwrap();let cat=b.freeze();let c=cfg(l);let Instance::Decode(mut d)=cat.select(&c).unwrap().open().unwrap().instance else{panic!()};
        let raw=silence(l);let n=if l==1{384}else{1152};
        assert!(matches!(d.push(packet(&raw,-10,1)),Ok(PushOutcome::Accepted)));
        let Ok(PushOutcome::NeedOutput(held))=d.push(packet(&raw,n-10,1))else{panic!()};
        let PullOutcome::Item(frame)=d.pull().unwrap()else{panic!()};assert_eq!(frame.pts().unwrap().ticks(),-10);let Frame::Audio(a)=frame else{panic!()};assert_eq!(a.desc().samples_per_channel,n as usize);assert!(a.bytes().chunks_exact(4).all(|s|f32::from_le_bytes(s.try_into().unwrap())==0.));drop(a);
        assert!(matches!(d.push(held),Ok(PushOutcome::Accepted)));d.finish().unwrap();assert!(matches!(d.pull().unwrap(),PullOutcome::Item(_)));assert!(matches!(d.pull().unwrap(),PullOutcome::Eof));
        d.reset(Epoch(2)).unwrap();assert!(d.push(packet(&raw[..raw.len()-1],0,2)).is_err());d.reset(Epoch(3)).unwrap();assert!(matches!(d.push(packet(&raw,300,3)),Ok(PushOutcome::Accepted)));
    }}
    #[test]fn one_frame_not_free_format_no_extent_aliases(){for l in 1..=3{let f=Fmt::probe(&cfg(l),l).unwrap();let mut b=silence(l);assert!(validate(f,&b).is_ok());b.push(0);assert!(validate(f,&b).is_err());b.pop();b[2]=0;assert!(validate(f,&b).is_err());}}
    #[test]fn layer3_underflow_not_silent_and_reset_clears_preroll(){
        let c=cfg(3);let f=Fmt::probe(&c,3).unwrap();let normal=silence(3);let mut back=normal.clone();
        back[4]=1; // 9-bit main_data_begin = 2.
        assert_eq!(remaining(f,&normal,0).unwrap(),68);
        assert!(remaining(f,&back,0).is_err());assert!(remaining(f,&back,1).is_err());
        assert_eq!(remaining(f,&back,2).unwrap(),70);
        let mut b=CatalogBuilder::new();register(&mut b,&MemoryBudget::new(9216)).unwrap();
        let k=b.freeze();let Instance::Decode(mut d)=k.select(&c).unwrap().open().unwrap().instance else{panic!()};
        assert!(matches!(d.push(packet(&normal,0,1)),Ok(PushOutcome::Accepted)));
        assert!(matches!(d.pull().unwrap(),PullOutcome::Item(_)));
        assert!(matches!(d.push(packet(&back,1152,1)),Ok(PushOutcome::Accepted)));
        d.reset(Epoch(2)).unwrap();assert!(d.push(packet(&back,0,2)).is_err());
    }
    #[test]fn no_partial_output_at_one_byte_below_quota(){
        let budget=MemoryBudget::new(9215);let mut b=CatalogBuilder::new();register(&mut b,&budget).unwrap();
        let k=b.freeze();let c=cfg(3);let Instance::Decode(mut d)=k.select(&c).unwrap().open().unwrap().instance else{panic!()};
        let e=d.push(packet(&silence(3),0,1)).unwrap_err();assert_eq!(e.error.kind,ErrorKind::ResourceLimit);
        assert_eq!(budget.used(),0);assert!(d.pull().is_err());d.reset(Epoch(2)).unwrap();
        assert!(matches!(d.pull().unwrap(),PullOutcome::NeedInput));
    }
}
