//! Nintendo THP full-frame self-contained ADPCM, BE/LE header variants.
//! Exact 8-byte channel blocks, 14 samples/group, explicit coefficients and history.
//! No THP container, extradata mode, short final group or partial output trim.
use crate::MAX_PACKET_BYTES;
use fm_core::codec::{PullOutcome, SubmitStatus};
use fm_core::frame::{AudioDesc, AudioFrame, ChannelLayout, FrameAnnotations, PcmLayout};
use fm_core::layout::{SampleId, SamplePacking};
use fm_core::params::MediaParams;
use fm_core::provider::{CatalogBuilder, DecodeFactory, Direction, Factory, OpenConfig, Support};
use fm_core::registry::{Availability, Capability, MediaKind, Operation, Provider};
use fm_core::session::{CodecBackend, DecodeBackend};
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, TimeBase};

const MAX_PCM_BYTES:usize=16*1024;
static ZERO_PCM:[u8;MAX_PCM_BYTES]=[0;MAX_PCM_BYTES];
fn invalid(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn unsupported(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn limit(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
#[derive(Clone,Copy)]enum Wire{Be,Le}
impl Wire{
 fn codec(self)->&'static str{match self{Self::Be=>"adpcm_thp",Self::Le=>"adpcm_thp_le"}}
 fn i16(self,b:&[u8])->i16{let a=[b[0],b[1]];match self{Self::Be=>i16::from_be_bytes(a),Self::Le=>i16::from_le_bytes(a)}}
 fn u32(self,b:&[u8])->u32{let a=[b[0],b[1],b[2],b[3]];match self{Self::Be=>u32::from_be_bytes(a),Self::Le=>u32::from_le_bytes(a)}}
}
struct Block<'a>{ch:usize,groups:usize,frames:usize,bytes:usize,coeff:[[i16;16];2],history:[[i16;2];2],data:&'a[u8]}
impl<'a> Block<'a>{
 fn parse(input:&'a[u8],channels:u16,wire:Wire)->Result<Self>{
  if !matches!(channels,1|2){return Err(unsupported("THP mono/stereo only"))}let ch=usize::from(channels);
  if input.len()>MAX_PACKET_BYTES{return Err(limit("THP coded cap"))}let head=8+36*ch;
  if input.len()<head+8*ch{return Err(invalid("THP incomplete header/group"))}
  let lane_bytes=usize::try_from(wire.u32(&input[..4])).map_err(|_|limit("THP lane size"))?;
  if lane_bytes==0||lane_bytes%8!=0||lane_bytes.checked_mul(ch)!=Some(input.len()-head){return Err(invalid("THP canonical lane size/extent"))}
  let groups=lane_bytes/8;let frames=groups*14;let bytes=frames*ch*2;
  if wire.u32(&input[4..8])!=frames as u32||bytes>MAX_PCM_BYTES{return Err(invalid("THP complete sample count or decoded cap"))}
  let mut coeff=[[0i16;16];2];let mut history=[[0i16;2];2];
  for c in 0..ch{for (k,dst) in coeff[c].iter_mut().enumerate(){*dst=wire.i16(&input[8+c*32+k*2..]);if !(-4096..=4096).contains(dst){return Err(unsupported("THP bounded coefficient range"))}}
   for k in 0..2{history[c][k]=wire.i16(&input[8+32*ch+c*4+k*2..]);}}
  let data=&input[head..];for g in data.chunks_exact(8){if g[0]>>4>=8||g[0]&15>12{return Err(unsupported("THP predictor or scale out of bounded profile"))}}
  Ok(Self{ch,groups,frames,bytes,coeff,history,data})
 }
 fn visit(&self,mut emit:impl FnMut(i16)){
  let mut history=self.history;
  for group in 0..self.groups{for i in 0..14{for (c,h) in history.iter_mut().enumerate().take(self.ch){
   let p=(c*self.groups+group)*8;let key=self.data[p];let k=usize::from(key>>4)*2;let shift=key&15;
   let b=self.data[p+1+i/2];let v=if i%2==0{b>>4}else{b&15};let nibble=i64::from((v as i8)<<4>>4);
   // Q11 prediction uses arithmetic truncation, not round-to-nearest.
   let prediction=i64::from(self.coeff[c][k])*i64::from(h[0])+i64::from(self.coeff[c][k+1])*i64::from(h[1]);
   let x=((nibble<<(shift+11))+prediction)>>11;let x=x.clamp(-32768,32767)as i16;
   *h=[x,h[0]];emit(x);
  }}}
 }
}
#[derive(Clone, Copy)]
struct Format { wire:Wire,rate:u32, channels:u16, clock:TimeBase }
impl Format {
    fn probe(cfg:&OpenConfig,wire:Wire)->Option<Self> {
        let s=cfg.stream();
        if cfg.direction()!=Direction::Decode || s.codec_name()!=wire.codec() || s.kind()!=MediaKind::Audio
            || cfg.options().is_some() || cfg.threads()!=1 || s.codec_tag().is_some()
            || !s.metadata().is_empty() || !s.side_data().is_empty() {return None;}
        let params=s.params()?;
        let MediaParams::Audio(a)=&params.media else {return None};
        let rate=a.sample_rate_hz.filter(|r|matches!(r,32000|44100|48000))?;
        let channels=a.channels.filter(|c|matches!(c,1|2))?;
        let clock=s.time_base()?;
        if clock!=TimeBase::new(1,rate).ok()? || a.sample_id!=Some(SampleId::S16Le)
            || a.packing!=Some(SamplePacking::Interleaved)
            || params.coding!=Default::default() {return None;}
        if s.extradata().is_some(){return None;}
        Some(Self {wire,rate,channels,clock})
    }
    fn decode(self,p:&Packet,budget:&MemoryBudget)->Result<Frame> {
        if !p.metadata().is_empty() || !p.side_data().is_empty() || p.flags().corrupt || p.flags().discard || p.position().is_some() {
            return Err(unsupported("THP decoder does not project tags, side data or damaged blocks"));
        }
        let block=Block::parse(p.payload().as_slice(),self.channels,self.wire)?;
        let pts=p.pts().ok_or_else(||unsupported("THP requires explicit PTS"))?;
        let dur=p.duration().ok_or_else(||unsupported("THP requires explicit duration"))?;
        if pts.base()!=self.clock || dur.base()!=self.clock || dur.ticks()!=block.frames as i64 || pts.ticks().checked_add(dur.ticks()).is_none() {
            return Err(invalid("THP timestamps do not match sample clock or block frame count"));
        }
        if p.dts().is_some_and(|v|v!=pts) {return Err(unsupported("THP requires coincident DTS and PTS"));}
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
        if surplus || pairs.len()!=0 {return Err(MediaError::new(ErrorKind::Internal,"THP decoded count mismatch"));}
        let desc=AudioDesc {rate:self.rate,channels:if self.channels==1 {ChannelLayout::Mono} else {ChannelLayout::Stereo},
            samples_per_channel:block.frames,packing:PcmLayout::Interleaved};
        let anns=FrameAnnotations::new(Some(dur),Default::default())?;
        Ok(Frame::Audio(AudioFrame::with_typed_annotations(p.stream(),p.epoch(),Some(pts),desc,SampleId::S16Le,data,anns)?))
    }
}
struct ImaFactory(MemoryBudget,Wire);
struct Session {format:Format,budget:MemoryBudget,pending:Option<Frame>,draining:bool}
impl CodecBackend<Packet,Frame> for Session {
    fn submit(&mut self,p:&Packet)->Result<SubmitStatus> {
        if self.draining {return Err(MediaError::new(ErrorKind::InvalidState,"THP decoder is draining"));}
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
        Ok(if Format::probe(cfg,self.1).is_some(){Support::Supported}else{Support::Unsupported})
    }
    fn open(&self,cfg:&OpenConfig)->Result<Box<DecodeBackend>> {
        Ok(Box::new(Session {format:Format::probe(cfg,self.1).ok_or_else(||unsupported("unsupported THP configuration"))?,
            budget:self.0.clone(),pending:None,draining:false}))
    }
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
 for wire in [Wire::Be,Wire::Le]{b.register(Capability::new(format!("native.{}.decode",wire.codec()),wire.codec().into(),vec![],MediaKind::Audio,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(ImaFactory(budget.clone(),wire))))?;}Ok(())
}
#[cfg(test)]mod tests{use super::*;
#[test]fn headers_nibbles_and_profile_rejections(){for wire in [Wire::Be,Wire::Le]{let mut q=[0u8;52];let put=|n:u32|match wire{Wire::Be=>n.to_be_bytes(),Wire::Le=>n.to_le_bytes()};q[..4].copy_from_slice(&put(8));q[4..8].copy_from_slice(&put(14));q[45..].copy_from_slice(&[0x12,0x34,0x56,0x78,0x9a,0xbc,0xde]);let mut raw=vec![];Block::parse(&q,1,wire).unwrap().visit(|x|raw.push(x));assert_eq!(raw,[1,2,3,4,5,6,7,-8,-7,-6,-5,-4,-3,-2]);q[44]=0x80;assert!(Block::parse(&q,1,wire).is_err());q[44]=0;assert!(Block::parse(&q[..51],1,wire).is_err());q[4..8].copy_from_slice(&put(13));assert!(Block::parse(&q,1,wire).is_err());}}
#[test]fn clock_budget_and_drain(){
 let clock=TimeBase::new(1,32000).unwrap();let budget=MemoryBudget::new(28);let input_budget=MemoryBudget::new(128);let mut session=Session{format:Format{wire:Wire::Be,rate:32000,channels:1,clock},budget:budget.clone(),pending:None,draining:false};
 let mut q=[0u8;52];q[..4].copy_from_slice(&8u32.to_be_bytes());q[4..8].copy_from_slice(&14u32.to_be_bytes());q[45..].fill(0x12);
 let make=|t,d|Packet::new(fm_core::StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&input_budget,&q).unwrap(),fm_core::packet::PacketHeader{pts:Some(fm_core::Timestamp::new(t,clock)),duration:Some(fm_core::Timestamp::new(d,clock)),..Default::default()},Default::default()).unwrap();
 let first=make(0,14);assert!(session.submit(&make(0,13)).is_err());assert!(session.submit(&make(i64::MAX-5,14)).is_err());assert!(matches!(session.submit(&first).unwrap(),SubmitStatus::Accepted));assert!(matches!(session.submit(&first).unwrap(),SubmitStatus::NeedOutput));let PullOutcome::Item(frame)=session.receive().unwrap()else{panic!()};assert!(session.submit(&first).is_err());drop(frame);assert!(matches!(session.submit(&first).unwrap(),SubmitStatus::Accepted));session.finish().unwrap();assert!(matches!(session.receive().unwrap(),PullOutcome::Item(_)));assert!(matches!(session.receive().unwrap(),PullOutcome::Eof));assert!(session.submit(&first).is_err());session.discard(Epoch(1)).unwrap();assert!(matches!(session.submit(&first).unwrap(),SubmitStatus::Accepted));
}
}
