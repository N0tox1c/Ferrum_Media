//! Apple QuickTime IMA4: 34 bytes per channel, 64 samples, low nibble first.
//! Unlike IMA WAV the predictor in the big-endian header is *not* sample 0.
//! Sequential QT decoding preserves the previous predictor's low bits when
//! the transmitted index agrees and the truncated predictor is within 127.
//! Explicit reset/new epoch discards that history, as when seeking.
//! No clipping of short last blocks, trim, padding, or MOV/CAF parsing here.
use fm_core::codec::{PullOutcome,SubmitStatus};
use fm_core::frame::{AudioDesc,AudioFrame,ChannelLayout,FrameAnnotations,PcmLayout};
use fm_core::layout::{SampleId,SamplePacking};
use fm_core::packet::{PacketFlags,PacketHeader};
use fm_core::params::MediaParams;
use fm_core::provider::{CatalogBuilder,DecodeFactory,Direction,EncodeFactory,Factory,OpenConfig,Support};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,DecodeBackend,EncodeBackend};
use fm_core::{Epoch,ErrorKind,Frame,MediaError,MemoryBudget,Packet,Result,SharedBytes,TimeBase,Timestamp};

const CODEC:&str="adpcm_ima_qt";
pub const FRAMES:usize=64;
pub const BYTES_PER_CHANNEL:usize=34;
const ADJUST:[i32;8]=[-1,-1,-1,-1,2,4,6,8];
fn bad(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,m)}
fn no(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
fn state(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,m)}
fn count(ch:u16)->Result<usize>{match ch{1|2=>Ok(ch as usize),_=>Err(no("IMA4 supports mono/stereo"))}}
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
struct Channel{sample:i16,index:u8}
impl Channel{
    fn unpack(word:u16,prev:Option<Self>)->Result<Self>{
        let index=(word&127) as u8;
        if index>88{return Err(bad("IMA4 initial step index exceeds 88"));}
        let sample=(word&0xff80) as i16;
        Ok(prev.filter(|p|p.index==index&&(i32::from(p.sample)-i32::from(sample)).abs()<128)
            .unwrap_or(Self{sample,index}))
    }
    fn value(self,code:u8)->i16{
        let st=crate::ima::STEP[self.index as usize];
        let mut delta=st>>3;
        if code&1!=0 {delta+=st>>2;}
        if code&2!=0 {delta+=st>>1;}
        if code&4!=0 {delta+=st;}
        (i32::from(self.sample)+if code&8==0{delta}else{-delta}).clamp(-32768,32767) as i16
    }
    fn advance(&mut self,code:u8)->i16{
        self.sample=self.value(code);
        self.index=(i32::from(self.index)+ADJUST[(code&7) as usize]).clamp(0,88) as u8;
        self.sample
    }
    fn choose(&mut self,target:i16)->u8{
        let mut best=(i32::MAX,0u8);
        for n in 0..16{let dist=(i32::from(self.value(n))-i32::from(target)).abs();
            if (dist,n)<best {best=(dist,n);}
        }
        self.advance(best.1);best.1
    }
}
type History=[Option<Channel>;2];
fn decode(input:&[u8],ch:usize,prev:History,out:&mut[i16])->Result<History>{
    if input.len()!=ch*BYTES_PER_CHANNEL||out.len()!=ch*FRAMES{return Err(bad("IMA4 needs one complete channel atom set"));}
    let mut next=prev;
    for (c,b) in input.chunks_exact(BYTES_PER_CHANNEL).enumerate(){
        let mut s=Channel::unpack(u16::from_be_bytes([b[0],b[1]]),prev[c])?;
        for (pair,&packed) in b[2..].iter().enumerate(){
            out[2*pair*ch+c]=s.advance(packed&15);
            out[(2*pair+1)*ch+c]=s.advance(packed>>4);
        }
        next[c]=Some(s);
    }
    Ok(next)
}
fn encode(input:&[i16],ch:usize,prev:History,out:&mut[u8])->Result<(History,bool)>{
    if input.len()!=ch*FRAMES||out.len()!=ch*BYTES_PER_CHANNEL{return Err(bad("IMA4 requires exactly 64 complete sample frames"));}
    let mut next=prev;let mut key=true;
    for (c,b) in out.chunks_exact_mut(BYTES_PER_CHANNEL).enumerate(){
        let seed=((i32::from(input[c])+64).div_euclid(128)*128).clamp(-32768,32640) as i16;
        // Score a short actual prefix for each representable starting step.
        // Ties have a deterministic wire order. Compressed bytes need not
        // equal other encoders; the resulting PCM is independently tested.
        let mut best=(u64::MAX,0u16);
        for idx in 0..=88{
            let word=seed as u16|idx;
            let mut s=Channel::unpack(word,prev[c])?;
            let mut cost=0;
            for t in 0..8{let target=input[t*ch+c];s.choose(target);
                let d=i64::from(s.sample)-i64::from(target);cost+=(d*d) as u64;
            }
            if (cost,word)<best{best=(cost,word);}
        }
        let mut s=Channel::unpack(best.1,prev[c])?;
        key &= s.sample==seed;
        b[..2].copy_from_slice(&best.1.to_be_bytes());
        for (t,pair) in b[2..].iter_mut().enumerate(){
            let low=s.choose(input[2*t*ch+c]);
            let high=s.choose(input[(2*t+1)*ch+c]);
            *pair=low|(high<<4);
        }
        next[c]=Some(s)
    }
    Ok((next,key))
}
/// Fresh-state convenience for a single atom set. Use one decoder session
/// for multiple sequential blocks (QuickTime's predictor carry is audible).
pub fn decode_block(input:&[u8],channels:u16)->Result<Vec<i16>>{
    let ch=count(channels)?;let mut raw=vec![0;ch*FRAMES];decode(input,ch,[None;2],&mut raw)?;Ok(raw)
}
/// Encode one independently started block. Do not treat repeated fresh
/// encoder instances as one stream: use a session for sequential encoding.
pub fn encode_block(input:&[i16],channels:u16)->Result<Vec<u8>>{
    let ch=count(channels)?;let mut coded=vec![0;ch*BYTES_PER_CHANNEL];encode(input,ch,[None;2],&mut coded)?;Ok(coded)
}
#[derive(Clone,Copy)]struct Format{ch:usize,rate:u32,base:TimeBase}
impl Format{
    fn probe(cfg:&OpenConfig,dir:Direction)->Option<Self>{
        let s=cfg.stream();
        if s.kind()!=MediaKind::Audio||s.codec_name()!=CODEC||cfg.direction()!=dir||cfg.threads()!=1
            ||cfg.options().is_some()||s.extradata().is_some()||s.codec_tag().is_some()
            ||!s.metadata().is_empty()||!s.side_data().is_empty(){return None;}
        let p=s.params()?;let MediaParams::Audio(a)=&p.media else{return None;};
        let rate=a.sample_rate_hz.filter(|r|(1..=384000).contains(r))?;
        let ch=count(a.channels?).ok()?;let base=s.time_base()?;
        if p.coding!=Default::default()||a.sample_id!=Some(SampleId::S16Le)
            ||a.packing!=Some(SamplePacking::Interleaved)||base!=TimeBase::new(1,rate).ok()?{return None;}
        Some(Self{ch,rate,base})
    }
    fn layout(self)->ChannelLayout{if self.ch==1{ChannelLayout::Mono}else{ChannelLayout::Stereo}}
    fn timing(self,pts:Option<Timestamp>,duration:Option<Timestamp>,expected:Option<i64>)->Result<(Timestamp,Timestamp,i64)>{
        let pts=pts.ok_or_else(||no("IMA4 requires known PTS"))?;
        let dur=duration.ok_or_else(||no("IMA4 requires known duration"))?;
        if pts.base()!=self.base||dur!=Timestamp::new(FRAMES as i64,self.base){return Err(bad("IMA4 clock or block duration mismatch"));}
        if expected.is_some_and(|p|p!=pts.ticks()){return Err(state("IMA4 discontinuity requires epoch reset"));}
        let end=pts.ticks().checked_add(FRAMES as i64).ok_or_else(||MediaError::new(ErrorKind::Overflow,"IMA4 clock overflow"))?;
        Ok((pts,dur,end))
    }
}
struct Session<O>{fmt:Format,budget:MemoryBudget,history:History,next_pts:Option<i64>,out:Option<O>,draining:bool}
impl<O> Session<O>{
    fn new(fmt:Format,budget:MemoryBudget)->Self{Self{fmt,budget,history:[None;2],next_pts:None,out:None,draining:false}}
    fn admit(&self)->Result<bool>{if self.draining{Err(state("IMA4 ingress closed"))}else{Ok(self.out.is_none())}}
    fn pull(&mut self)->PullOutcome<O>{match self.out.take(){Some(x)=>PullOutcome::Item(x),None if self.draining=>PullOutcome::Eof,None=>PullOutcome::NeedInput}}
    fn reset(&mut self){self.history=[None;2];self.next_pts=None;self.out=None;self.draining=false;}
}
impl CodecBackend<Packet,Frame> for Session<Frame>{
    fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
        if !self.admit()?{return Ok(SubmitStatus::NeedOutput);}
        let f=self.fmt;let (pts,dur,end)=f.timing(p.pts(),p.duration(),self.next_pts)?;
        if p.dts().is_some_and(|t|t!=pts)||p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty(){return Err(no("IMA4 cannot project packet annotations or differing DTS"));}
        let mut samples=[0i16;2*FRAMES];
        let next=decode(p.payload().as_slice(),f.ch,self.history,&mut samples[..f.ch*FRAMES])?;
        let mut pcm=[0u8;4*FRAMES];for (dst,s) in pcm.chunks_exact_mut(2).zip(samples.iter()){dst.copy_from_slice(&s.to_le_bytes());}
        let desc=AudioDesc{rate:f.rate,channels:f.layout(),samples_per_channel:FRAMES,packing:PcmLayout::Interleaved};
        let frame=AudioFrame::with_typed_annotations(p.stream(),p.epoch(),Some(pts),desc,SampleId::S16Le,
            SharedBytes::copy_from_slice(&self.budget,&pcm[..f.ch*FRAMES*2])?,FrameAnnotations::new(Some(dur),Default::default())?)?;
        self.out=Some(Frame::Audio(frame));self.next_pts=Some(end);self.history=next;Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self)->Result<PullOutcome<Frame>>{Ok(self.pull())}
    fn finish(&mut self)->Result<()>{self.draining=true;Ok(())}
    fn discard(&mut self,_:Epoch)->Result<()>{self.reset();Ok(())}
}
impl CodecBackend<Frame,Packet> for Session<Packet>{
    fn submit(&mut self,frame:&Frame)->Result<SubmitStatus>{
        if !self.admit()?{return Ok(SubmitStatus::NeedOutput);}
        let f=self.fmt;let (pts,dur,end)=f.timing(frame.pts(),frame.duration(),self.next_pts)?;
        let Frame::Audio(a)=frame else{return Err(no("IMA4 needs audio"));};
        let d=a.desc();
        if d.rate!=f.rate||d.samples_per_channel!=FRAMES||a.format()!=SampleId::S16Le||d.packing!=PcmLayout::Interleaved
            ||d.channels.positions()!=f.layout().positions()||a.bytes().len()!=2*FRAMES*f.ch||!frame.annotations().metadata().is_empty()||!frame.annotations().side_data().is_empty(){return Err(no("IMA4 source frame geometry or metadata mismatch"));}
        let mut samples=[0i16;2*FRAMES];for (s,b) in samples.iter_mut().zip(a.bytes().chunks_exact(2)){*s=i16::from_le_bytes([b[0],b[1]]);}
        let mut bytes=[0u8;2*BYTES_PER_CHANNEL];
        let (next,key)=encode(&samples[..FRAMES*f.ch],f.ch,self.history,&mut bytes[..f.ch*BYTES_PER_CHANNEL])?;
        let packet=Packet::new(frame.stream(),frame.epoch(),SharedBytes::copy_from_slice(&self.budget,&bytes[..f.ch*BYTES_PER_CHANNEL])?,
            PacketHeader{pts:Some(pts),dts:Some(pts),duration:Some(dur),flags:PacketFlags{key,..Default::default()},..Default::default()},Default::default())?;
        self.out=Some(packet);self.next_pts=Some(end);self.history=next;Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self)->Result<PullOutcome<Packet>>{Ok(self.pull())}
    fn finish(&mut self)->Result<()>{self.draining=true;Ok(())}
    fn discard(&mut self,_:Epoch)->Result<()>{self.reset();Ok(())}
}
#[derive(Clone)]struct Native(MemoryBudget);
macro_rules! factory{
    ($factory:ident,$backend:ident,$d:ident,$o:ty)=>{
        impl $factory for Native{
            fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if Format::probe(c,Direction::$d).is_some(){Support::Supported}else{Support::Unsupported})}
            fn open(&self,c:&OpenConfig)->Result<Box<$backend>>{Ok(Box::new(Session::<$o>::new(Format::probe(c,Direction::$d).ok_or_else(||no("unsupported IMA4 configuration"))?,self.0.clone())))}
        }
    }
}
factory!(DecodeFactory,DecodeBackend,Decode,Frame);factory!(EncodeFactory,EncodeBackend,Encode,Packet);
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
    let f=Native(budget.clone());for (id,op,fac) in [
        ("native.adpcm_ima_qt.decode",Operation::Decode,Factory::Decode(Box::new(f.clone()))),
        ("native.adpcm_ima_qt.encode",Operation::Encode,Factory::Encode(Box::new(f)))]{
        b.register(Capability::new(id.into(),CODEC.into(),vec![],MediaKind::Audio,op,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,fac)?;
    }Ok(())
}

#[cfg(test)]
mod tests{
    use super::*;
    use fm_core::{StreamId,StreamDesc};
    use fm_core::params::{CodecParams,AudioParams};
    use fm_core::provider::{Instance,BackendPolicy};
    use fm_core::codec::{Decoder,PushOutcome};
    use fm_core::stream::StreamOptions;
    fn block(word:u16,body:u8)->Vec<u8>{let mut b=vec![body;34];b[..2].copy_from_slice(&word.to_be_bytes());b}
    fn time(v:i64)->Timestamp{Timestamp::new(v,TimeBase::new(1,8000).unwrap())}
    fn packet(v:&[u8],p:i64,e:u64)->Packet{Packet::new(StreamId(3),Epoch(e),SharedBytes::copy_from_slice(&MemoryBudget::new(68),v).unwrap(),
        PacketHeader{pts:Some(time(p)),duration:Some(time(64)),..Default::default()},Default::default()).unwrap()}
    fn cfg(ch:u16)->OpenConfig{
        OpenConfig::new(StreamDesc::new(StreamId(3),Epoch(1),MediaKind::Audio,CODEC,StreamOptions{
            time_base:Some(time(0).base()),params:Some(CodecParams{media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(8000),channels:Some(ch),sample_id:Some(SampleId::S16Le),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),..Default::default()}).unwrap(),Direction::Decode,BackendPolicy::Exact(Provider::NativeRust),1).unwrap()
    }
    #[test]fn first_nibble_is_sample_zero_header_not_emitted(){
        let mut b=block(0,0x33);b[2]=0x43;
        assert_eq!(&decode_block(&b,1).unwrap()[..4],&[4,11,18,25]);
        let x=decode_block(&block(0,0x11),1).unwrap();assert_eq!(x,(1..=64).collect::<Vec<_>>());
        let x=decode_block(&block(0xff80,0x99),1).unwrap();assert_eq!(x[0],-129);assert_eq!(x[63],-192);
    }
    #[test]fn channel_atoms_big_endian_saturation_and_bad_extent(){
        let mut x=block(0x7f80|88,0x77);x.extend(block(0x8000|88,0xff));
        let y=decode_block(&x,2).unwrap();assert!(y.chunks_exact(2).all(|p|p==[i16::MAX,i16::MIN]));
        for n in [0,1,33,35,67]{assert!(decode_block(&x[..n],2).is_err());}
        x[35]=89;assert!(decode_block(&x,2).is_err());assert!(decode_block(&x,3).is_err());
        assert!(encode_block(&[],1).is_err());assert!(encode_block(&[0;127],2).is_err());
    }
    #[test]fn carry_threshold_is_symmetric_exclusive_and_index_must_match(){
        for n in [-128,-127,-64,0,64,127,128]{let prev=Some(Channel{sample:n,index:7});
            assert_eq!(Channel::unpack(7,prev).unwrap().sample,if n.abs()<128{n}else{0});
            assert_eq!(Channel::unpack(8,prev).unwrap().sample,0);
        }
        let a=Channel::unpack(0xff80|88,Some(Channel{sample:-1,index:88})).unwrap();assert_eq!(a.sample,-1);
        assert!(Channel::unpack(0xffff,None).is_err());
    }
    #[test]fn catalog_adjacent_blocks_backpressure_epoch_and_timing(){
        let budget=MemoryBudget::new(128);let mut b=CatalogBuilder::new();register(&mut b,&budget).unwrap();
        let k=b.freeze();let c=cfg(1);let Instance::Decode(mut d)=k.select(&c).unwrap().open().unwrap().instance else{panic!()};
        let first=block(0,0x11);let second=block(128,0);
        assert!(matches!(d.push(packet(&first,-32,1)),Ok(PushOutcome::Accepted)));
        let Ok(PushOutcome::NeedOutput(held))=d.push(packet(&second,32,1)) else{panic!()};
        let PullOutcome::Item(Frame::Audio(a))=d.pull().unwrap()else{panic!()};
        assert_eq!(a.bytes()[126..],[64,0]);drop(a);
        assert!(matches!(d.push(held),Ok(PushOutcome::Accepted)));
        let PullOutcome::Item(Frame::Audio(a))=d.pull().unwrap()else{panic!()};
        assert!(a.bytes().chunks_exact(2).all(|x|x==[64,0]));drop(a);
        d.finish().unwrap();assert!(matches!(d.pull().unwrap(),PullOutcome::Eof));
        d.reset(Epoch(2)).unwrap();assert!(matches!(d.push(packet(&second,0,2)),Ok(PushOutcome::Accepted)));
        let PullOutcome::Item(Frame::Audio(a))=d.pull().unwrap()else{panic!()};assert!(a.bytes().chunks_exact(2).all(|x|x==[128,0]));drop(a);
        assert_eq!(d.push(packet(&first,65,2)).unwrap_err().error.kind,ErrorKind::InvalidState);
        assert_eq!(budget.used(),0);
    }
    #[test]fn encoder_emits_deterministic_bounded_stereo_and_follows_decoder_carry(){
        let mut enc=[None;2];let mut dec=[None;2];let mut short=[0u8;68];let mut out=[0i16;128];
        for seq in 0..3{
            let mut raw=[0i16;128];for (i,v) in raw.iter_mut().enumerate(){*v=(((i+seq*128)*5347)%65535) as i32 as i16;}
            let (after,key)=encode(&raw,2,enc,&mut short).unwrap();
            let decoded=decode(&short,2,dec,&mut out).unwrap();assert_eq!(after,decoded);
            if key {assert_eq!(decode_block(&short,2).unwrap(),out);}
            if seq==0{assert_eq!(encode_block(&raw,2).unwrap(),short);assert!(key);}
            enc=after;dec=decoded;
        }
    }
}
