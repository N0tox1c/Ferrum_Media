//! Adobe SWF ADPCM 4-bit, exactly one 4096-frame anchor group per packet.
//! Mono/stereo, 11025/22050/44100 Hz. FLV/SWF transport is not implemented here.
use fm_core::codec::{PullOutcome, SubmitStatus};
use fm_core::frame::{AudioDesc, AudioFrame, ChannelLayout, FrameAnnotations, PcmLayout};
use fm_core::layout::{SampleId, SamplePacking};
use fm_core::params::MediaParams;
use fm_core::provider::{CatalogBuilder, DecodeFactory, EncodeFactory, Direction, Factory, OpenConfig, Support};
use fm_core::registry::{Availability, Capability, MediaKind, Operation, Provider};
use fm_core::session::{CodecBackend, DecodeBackend, EncodeBackend};
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, TimeBase, Timestamp};
use crate::ima::STEP;
const CODEC:&str="adpcm_swf";
const FRAMES:usize=4096;
const MAX_PCM_BYTES:usize=FRAMES*4;
static ZERO_PCM:[u8;MAX_PCM_BYTES]=[0;MAX_PCM_BYTES];
const INDEX_DELTA:[i32;8]=[-1,-1,-1,-1,2,4,6,8];
fn invalid(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn unsupported(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn limit(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
#[derive(Clone,Copy,Default)]
struct State{sample:i16,index:usize}
impl State{fn next(&mut self,code:u8)->i16{
    let m=(code&7)as usize;let step=STEP[self.index];
    let delta=(step>>3)+if m&4!=0{step}else{0}+if m&2!=0{step>>1}else{0}+if m&1!=0{step>>2}else{0};
    let x=i32::from(self.sample)+if code&8!=0{-delta}else{delta};self.sample=x.clamp(-32768,32767)as i16;
    self.index=(self.index as i32+INDEX_DELTA[m]).clamp(0,88)as usize;self.sample
}}
struct Bits<'a>{bytes:&'a[u8],pos:usize}
impl Bits<'_>{fn read(&mut self,n:usize)->u16{let mut v=0;for _ in 0..n{v=(v<<1)|u16::from((self.bytes[self.pos/8]>>(7-self.pos%8))&1);self.pos+=1;}v}}
fn write(out:&mut[u8],pos:&mut usize,v:u16,n:usize){for i in (0..n).rev(){out[*pos/8]|=(((v>>i)&1)as u8)<<(7-*pos%8);*pos+=1;}}
fn bits(ch:usize)->usize{2+22*ch+4*(FRAMES-1)*ch}
struct Block<'a>{input:&'a[u8],ch:usize,state:[State;2],frames:usize,bytes:usize}
impl<'a> Block<'a>{
 fn parse(input:&'a[u8],channels:u16)->Result<Self>{
  if !matches!(channels,1|2){return Err(unsupported("ADPCM SWF mono/stereo"))}let ch=usize::from(channels);
  let nbits=bits(ch);if input.len()!=nbits.div_ceil(8){return Err(invalid("ADPCM SWF full anchor group extent"))}
  let padding=(8-nbits%8)%8;if input[input.len()-1]&((1<<padding)-1)!=0{return Err(invalid("ADPCM SWF nonzero padding"))}
  let mut rd=Bits{bytes:input,pos:0};if rd.read(2)!=2{return Err(unsupported("ADPCM SWF requires four-bit codes"))}
  let mut state=[State::default();2];for s in &mut state[..ch]{s.sample=rd.read(16)as i16;s.index=usize::from(rd.read(6));}
  Ok(Self{input,ch,state,frames:FRAMES,bytes:FRAMES*ch*2})
 }
 fn visit(&self,mut emit:impl FnMut(i16)){let mut rd=Bits{bytes:self.input,pos:2+22*self.ch};let mut lanes=self.state;for s in &lanes[..self.ch]{emit(s.sample)}for _ in 1..FRAMES{for s in &mut lanes[..self.ch]{emit(s.next(rd.read(4)as u8));}}}
}
fn quantize(state:State,target:i16)->(u8,State,i32){let mut best=(i32::MAX,0u8,state);for code in 0..16{let mut c=state;let decoded=c.next(code);let error=(i32::from(target)-i32::from(decoded)).abs();if error<best.0{best=(error,code,c)}}(best.1,best.2,best.0)}
fn encode_block(pcm:&[i16],channels:u16)->Result<Vec<u8>>{
 if !matches!(channels,1|2)||pcm.len()!=FRAMES*usize::from(channels){return Err(invalid("ADPCM SWF full anchor PCM geometry"))}
 let ch=usize::from(channels);let mut out=vec![0;bits(ch).div_ceil(8)];let mut pos=0;write(&mut out,&mut pos,2,2);
 let mut states=[State::default();2];for c in 0..ch{let mut best=(i64::MAX,0usize);for index in 0..64{let mut trial=State{sample:pcm[c],index};let mut score=0i64;for x in pcm.chunks_exact(ch).skip(1).take(32){let(_,next,e)=quantize(trial,x[c]);trial=next;score+=i64::from(e)*i64::from(e);}if score<best.0{best=(score,index)}}states[c]=State{sample:pcm[c],index:best.1};write(&mut out,&mut pos,pcm[c]as u16,16);write(&mut out,&mut pos,best.1 as u16,6);}
 for x in pcm.chunks_exact(ch).skip(1){for c in 0..ch{let(code,next,_)=quantize(states[c],x[c]);states[c]=next;write(&mut out,&mut pos,u16::from(code),4);}}Ok(out)
}
#[derive(Clone, Copy)]
struct Format { rate:u32, channels:u16, clock:TimeBase }
impl Format {
    fn probe(cfg:&OpenConfig,direction:Direction)->Option<Self> {
        let s=cfg.stream();
        if cfg.direction()!=direction || s.codec_name()!=CODEC || s.kind()!=MediaKind::Audio
            || cfg.options().is_some() || cfg.threads()!=1 || s.codec_tag().is_some() || s.extradata().is_some()
            || !s.metadata().is_empty() || !s.side_data().is_empty() {return None;}
        let params=s.params()?;
        let MediaParams::Audio(a)=&params.media else {return None};
        let rate=a.sample_rate_hz.filter(|r|matches!(r,11025|22050|44100))?;
        let channels=a.channels.filter(|c|matches!(c,1|2))?;
        let clock=s.time_base()?;
        if clock!=TimeBase::new(1,rate).ok()? || a.sample_id!=Some(SampleId::S16Le)
            || a.packing!=Some(SamplePacking::Interleaved)
            || params.coding!=Default::default() {return None;}
        Some(Self {rate,channels,clock})
    }
    fn decode(self,p:&Packet,budget:&MemoryBudget)->Result<Frame> {
        if !p.metadata().is_empty() || !p.side_data().is_empty() || p.flags().corrupt || p.flags().discard {
            return Err(unsupported("ADPCM SWF decoder does not project tags, side data or damaged blocks"));
        }
        let block=Block::parse(p.payload().as_slice(),self.channels)?;
        let pts=p.pts().ok_or_else(||unsupported("ADPCM SWF requires explicit PTS"))?;
        let dur=p.duration().ok_or_else(||unsupported("ADPCM SWF requires explicit duration"))?;
        if pts.base()!=self.clock || dur.base()!=self.clock || dur.ticks()!=block.frames as i64 || pts.ticks().checked_add(dur.ticks()).is_none() {
            return Err(invalid("IMA timestamps do not match sample clock or block frame count"));
        }
        if p.dts().is_some_and(|v|v!=pts) {return Err(unsupported("ADPCM SWF requires coincident DTS and PTS"));}
        // Charge before decoding. No intermediate heap PCM scratch and no
        // unbudgeted fallback on exhaustion. Only the exact used span is copied.
        let mut data=SharedBytes::copy_from_slice(budget,&ZERO_PCM[..block.bytes])?;
        let mut pairs=data.make_mut_in(budget)?.chunks_exact_mut(2);
        // Input shape proves exactly one pair per emitted sample; avoid
        // silently dropping output if a future internal implementation diverges.
        let mut surplus=false;
        block.visit(|sample|match pairs.next() {
            Some(pair)=>pair.copy_from_slice(&sample.to_le_bytes()), None=>surplus=true,
        });
        if surplus || pairs.len()!=0 {return Err(MediaError::new(ErrorKind::Internal,"IMA decoded count mismatch"));}
        let desc=AudioDesc {rate:self.rate,channels:if self.channels==1 {ChannelLayout::Mono} else {ChannelLayout::Stereo},
            samples_per_channel:block.frames,packing:PcmLayout::Interleaved};
        let anns=FrameAnnotations::new(Some(dur),Default::default())?;
        Ok(Frame::Audio(AudioFrame::with_typed_annotations(p.stream(),p.epoch(),Some(pts),desc,SampleId::S16Le,data,anns)?))
    }
}
struct ImaFactory(MemoryBudget);
struct Session {format:Format,budget:MemoryBudget,pending:Option<Frame>,draining:bool}
impl CodecBackend<Packet,Frame> for Session {
    fn submit(&mut self,p:&Packet)->Result<SubmitStatus> {
        if self.draining {return Err(MediaError::new(ErrorKind::InvalidState,"IMA decoder is draining"));}
        if self.pending.is_some() {return Ok(SubmitStatus::NeedOutput);}
        self.pending=Some(self.format.decode(p,&self.budget)?);
        Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self)->Result<PullOutcome<Frame>> {
        Ok(match self.pending.take() {
            Some(frame)=>PullOutcome::Item(frame),None if self.draining=>PullOutcome::Eof,None=>PullOutcome::NeedInput,
        })
    }
    fn finish(&mut self)->Result<()> {self.draining=true; Ok(())}
    fn discard(&mut self,_:Epoch)->Result<()> {self.pending=None; self.draining=false; Ok(())}
}
impl DecodeFactory for ImaFactory {
    fn probe(&self,cfg:&OpenConfig)->Result<Support> {
        Ok(if Format::probe(cfg,Direction::Decode).is_some(){Support::Supported}else{Support::Unsupported})
    }
    fn open(&self,cfg:&OpenConfig)->Result<Box<DecodeBackend>> {
        Ok(Box::new(Session {format:Format::probe(cfg,Direction::Decode).ok_or_else(||unsupported("unsupported ADPCM SWF configuration"))?,
            budget:self.0.clone(),pending:None,draining:false}))
    }
}
struct EncoderSession{fmt:Format,budget:MemoryBudget,pending:Option<Packet>,draining:bool}
impl CodecBackend<Frame,Packet> for EncoderSession{
    fn submit(&mut self,frame:&Frame)->Result<SubmitStatus>{
        if self.draining{return Err(MediaError::new(ErrorKind::InvalidState,"ADPCM SWF encoder draining"))}
        if self.pending.is_some(){return Ok(SubmitStatus::NeedOutput)}
        let Frame::Audio(a)=frame else{return Err(unsupported("ADPCM SWF requires audio"))};
        let d=a.desc();let frames=d.samples_per_channel;
        if d.rate!=self.fmt.rate||d.channels!=(if self.fmt.channels==1{ChannelLayout::Mono}else{ChannelLayout::Stereo})||d.packing!=PcmLayout::Interleaved||a.format()!=SampleId::S16Le||!frame.annotations().metadata().is_empty()||!frame.annotations().side_data().is_empty(){return Err(unsupported("ADPCM SWF frame geometry or annotations"))}
        let pts=frame.pts().ok_or_else(||invalid("ADPCM SWF PTS required"))?;
        let duration=frame.duration().ok_or_else(||invalid("ADPCM SWF duration required"))?;
        if pts.base()!=self.fmt.clock||duration!=Timestamp::new(frames as i64,self.fmt.clock)||frames!=FRAMES||pts.ticks().checked_add(duration.ticks()).is_none(){return Err(invalid("ADPCM SWF frame count or timing"))}
        let mut pcm=Vec::new();pcm.try_reserve_exact(frames*usize::from(self.fmt.channels)).map_err(|_|limit("PCM scratch allocation"))?;
        pcm.extend(a.bytes().chunks_exact(2).map(|x|i16::from_le_bytes([x[0],x[1]])));
        let coded=encode_block(&pcm,self.fmt.channels)?;
        self.pending=Some(Packet::new(frame.stream(),frame.epoch(),SharedBytes::copy_from_slice(&self.budget,&coded)?,fm_core::packet::PacketHeader{pts:Some(pts),dts:Some(pts),duration:Some(duration),flags:fm_core::packet::PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())?);
        Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self)->Result<PullOutcome<Packet>>{Ok(match self.pending.take(){Some(p)=>PullOutcome::Item(p),None if self.draining=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
    fn finish(&mut self)->Result<()>{self.draining=true;Ok(())}
    fn discard(&mut self,_:Epoch)->Result<()>{self.pending=None;self.draining=false;Ok(())}
}
impl EncodeFactory for ImaFactory{
    fn probe(&self,cfg:&OpenConfig)->Result<Support>{Ok(if Format::probe(cfg,Direction::Encode).is_some(){Support::Supported}else{Support::Unsupported})}
    fn open(&self,cfg:&OpenConfig)->Result<Box<EncodeBackend>>{Ok(Box::new(EncoderSession{fmt:Format::probe(cfg,Direction::Encode).ok_or_else(||unsupported("unsupported ADPCM SWF config"))?,budget:self.0.clone(),pending:None,draining:false}))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()> {
    for (op,label,factory) in [(Operation::Decode,"decode",Factory::Decode(Box::new(ImaFactory(budget.clone())))),(Operation::Encode,"encode",Factory::Encode(Box::new(ImaFactory(budget.clone()))))]{
        b.register(Capability::new(format!("native.{CODEC}.{label}"),CODEC.into(),vec![],MediaKind::Audio,op,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,factory)?;
    }Ok(())
}
#[cfg(test)]mod tests{use super::*;#[test]fn anchors_padding_and_geometry(){for ch in [1,2]{let mut raw=vec![0i16;FRAMES*usize::from(ch)];raw[0]=-123;let q=encode_block(&raw,ch).unwrap();let b=Block::parse(&q,ch).unwrap();let mut decoded=vec![];b.visit(|x|decoded.push(x));assert_eq!(decoded.len(),raw.len());assert_eq!(decoded[0],raw[0]);let mut bad=q.clone();*bad.last_mut().unwrap()|=1;assert!(Block::parse(&bad,ch).is_err());assert!(Block::parse(&q[..q.len()-1],ch).is_err());assert!(encode_block(&raw[..raw.len()-1],ch).is_err());}}}
