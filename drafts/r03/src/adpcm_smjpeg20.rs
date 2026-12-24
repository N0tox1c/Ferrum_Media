//! Native independently anchored mono IMA packets: SMJPEG (BE, high nibble first) and Funcom ISS (LE, low nibble first).
use crate::MAX_PACKET_BYTES;
use fm_core::codec::{PullOutcome, SubmitStatus};
use fm_core::frame::{AudioDesc, AudioFrame, ChannelLayout, FrameAnnotations, PcmLayout};
use fm_core::layout::{SampleId, SamplePacking};
use fm_core::params::MediaParams;
use fm_core::provider::{CatalogBuilder, DecodeFactory, Direction, Factory, OpenConfig, Support};
use fm_core::registry::{Availability, Capability, MediaKind, Operation, Provider};
use fm_core::session::{CodecBackend, DecodeBackend};
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, TimeBase};

#[derive(Clone,Copy,PartialEq,Eq)]
enum Wire { Smjpeg, Iss }
impl Wire {
    fn codec(self)->&'static str { match self { Self::Smjpeg=>"adpcm_ima_smjpeg", Self::Iss=>"adpcm_ima_iss" } }
}
const MAX_PCM_BYTES: usize = 16 * 1024;
static ZERO_PCM: [u8; MAX_PCM_BYTES] = [0; MAX_PCM_BYTES];
use crate::ima::STEP;
const INDEX_DELTA: [i32;8] = [-1,-1,-1,-1,2,4,6,8];
fn invalid(s: &'static str)->MediaError { MediaError::new(ErrorKind::InvalidData,s) }
fn unsupported(s: &'static str)->MediaError { MediaError::new(ErrorKind::Unsupported,s) }
fn limit(s: &'static str)->MediaError { MediaError::new(ErrorKind::ResourceLimit,s) }

#[derive(Clone, Copy, Default)]
struct State { sample:i16, index:usize }
impl State {
    fn next(&mut self, code:u8,wire:Wire)->i16 {
        let magnitude = usize::from(code & 7);
        // SMJPEG uses independent truncated step fractions.
        let step = STEP[self.index];
        let delta=if wire==Wire::Iss {((2*magnitude as i32+1)*step)>>3} else {(step>>3)+(if magnitude&4!=0{step}else{0})+(if magnitude&2!=0{step>>1}else{0})+(if magnitude&1!=0{step>>2}else{0})};
        let next = i32::from(self.sample) + if code & 8 == 0 {delta} else {-delta};
        self.sample = next.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
        self.index = (self.index as i32 + INDEX_DELTA[magnitude]).clamp(0,88) as usize;
        self.sample
    }
}
struct Block<'a>{wire:Wire,state:State,groups:&'a [u8],frames:usize,bytes:usize}
impl<'a> Block<'a>{
    fn parse(input:&'a [u8],channels:u16,wire:Wire)->Result<Self>{
        if channels!=1{return Err(unsupported("IMA anchored mono only"))}
        if input.len()>MAX_PACKET_BYTES{return Err(limit("IMA anchored coded extent"))}
        if input.len()<5{return Err(invalid("IMA anchored incomplete block"))}
        let groups=&input[4..];let frames=groups.len()*2;
        if input[2]>88 || input[3]!=0{return Err(invalid("IMA anchored index or reserved byte"))}
        let predictor=[input[0],input[1]];
        Ok(Self{wire,state:State{sample:match wire {Wire::Iss=>i16::from_le_bytes(predictor),Wire::Smjpeg=>i16::from_be_bytes(predictor)},index:usize::from(input[2])},groups,frames,bytes:frames*2})
    }
    fn visit(&self,mut emit:impl FnMut(i16)){
        let mut state=self.state;
        for &g in self.groups{let pair=match self.wire {Wire::Iss=>[g&15,g>>4],Wire::Smjpeg=>[g>>4,g&15]};for code in pair{emit(state.next(code,self.wire))}}
    }
}
pub fn decode_block(input:&[u8],channels:u16)->Result<Vec<i16>>{
    let b=Block::parse(input,channels,Wire::Smjpeg)?;
    let mut out=Vec::new();out.try_reserve_exact(b.frames).map_err(|_|limit("IMA anchored decoded allocation"))?;
    b.visit(|x|out.push(x));Ok(out)
}
#[derive(Clone, Copy)]
struct Format { wire:Wire,rate:u32, channels:u16, clock:TimeBase }
impl Format {
    fn probe(cfg:&OpenConfig,direction:Direction,wire:Wire)->Option<Self> {
        let s=cfg.stream();
        if cfg.direction()!=direction || s.codec_name()!=wire.codec() || s.kind()!=MediaKind::Audio
            || cfg.options().is_some() || cfg.threads()!=1 || s.codec_tag().is_some_and(|t|wire!=Wire::Smjpeg || t!=u32::from_le_bytes(*b"APCM")) || s.extradata().is_some()
            || !s.metadata().is_empty() || !s.side_data().is_empty() {return None;}
        let params=s.params()?;
        let MediaParams::Audio(a)=&params.media else {return None};
        let rate=a.sample_rate_hz.filter(|r|(1..=384_000).contains(r))?;
        let channels=a.channels.filter(|c|*c==1)?;
        let clock=s.time_base()?;
        if clock!=TimeBase::new(1,rate).ok()? || a.sample_id.is_some_and(|f|f!=SampleId::S16Le)
            || a.packing.is_some_and(|p|p!=SamplePacking::Interleaved)
            || params.coding.profile.is_some() || params.coding.level.is_some() {return None;}
        Some(Self {wire,rate,channels,clock})
    }
    fn decode(self,p:&Packet,budget:&MemoryBudget)->Result<Frame> {
        if !p.metadata().is_empty() || !p.side_data().is_empty() || p.flags().corrupt || p.flags().discard {
            return Err(unsupported("IMA anchored decoder does not project tags, side data or damaged blocks"));
        }
        let block=Block::parse(p.payload().as_slice(),self.channels,self.wire)?;
        let pts=p.pts().ok_or_else(||unsupported("IMA anchored requires explicit PTS"))?;
        let dur=p.duration().ok_or_else(||unsupported("IMA anchored requires explicit duration"))?;
        if pts.base()!=self.clock || dur.base()!=self.clock || dur.ticks()!=block.frames as i64 {
            return Err(invalid("IMA timestamps do not match sample clock or block frame count"));
        }
        if p.dts().is_some_and(|v|v!=pts) {return Err(unsupported("IMA anchored requires coincident DTS and PTS"));}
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
struct ImaFactory(MemoryBudget,Wire);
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
        Ok(if Format::probe(cfg,Direction::Decode,self.1).is_some(){Support::Supported}else{Support::Unsupported})
    }
    fn open(&self,cfg:&OpenConfig)->Result<Box<DecodeBackend>> {
        Ok(Box::new(Session {format:Format::probe(cfg,Direction::Decode,self.1).ok_or_else(||unsupported("unsupported anchored IMA configuration"))?,
            budget:self.0.clone(),pending:None,draining:false}))
    }
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()> {
    for wire in [Wire::Smjpeg,Wire::Iss] { b.register(Capability::new(format!("native.{}.decode",wire.codec()),wire.codec().into(),vec![],
        MediaKind::Audio,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),
        0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(ImaFactory(budget.clone(),wire))))?; }
    Ok(())
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test] fn iss_anchor_nibble_order_and_rejections() {
        let input=[0x34,0x12,0,0,0x12,0x34,0x56,0x78];
        let b=Block::parse(&input,1,Wire::Iss).unwrap();let mut pcm=Vec::new();b.visit(|v|pcm.push(v));
        assert_eq!(pcm,[4664,4666,4673,4680,4693,4712,4710,4745]);
        for invalid in [&[0,0,89,0,7][..], &[0,0,0,1,7], &[0;4]] {
            assert!(Block::parse(invalid,1,Wire::Iss).is_err());
        }
        assert!(Block::parse(&input,2,Wire::Iss).is_err());
    }
    #[test]fn predictor_is_big_endian_and_not_emitted(){
        assert_eq!(decode_block(&[0x12,0x34,0,0,0x12,0x34,0x56,0x78],1).unwrap(),[4661,4664,4668,4675,4687,4707,4748,4742]);
        assert!(decode_block(&[0,0,89,0,7],1).is_err());
        assert!(decode_block(&[0,0,0,1,7],1).is_err());
        assert!(decode_block(&[0,0,0,0,7],2).is_err());
        assert!(decode_block(&[0,0,0,0],1).is_err());
    }
    #[test]fn block_header_reanchors_persistent_predictor(){
        let src=[0x80,0,88,0,0xff,0xff];
        assert_eq!(decode_block(&src,1).unwrap(),vec![-32768;4]);
        let src=[0x7f,0xff,88,0,0x77,0x77];
        assert_eq!(decode_block(&src,1).unwrap(),vec![32767;4]);
    }
}
