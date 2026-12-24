//! Native IMA DK3 stereo sum/difference blocks, low nibble first. Only
//! complete three-byte payload groups after canonical 16-byte anchors.
use crate::MAX_PACKET_BYTES;
use fm_core::codec::{PullOutcome, SubmitStatus};
use fm_core::frame::{AudioDesc, AudioFrame, ChannelLayout, FrameAnnotations, PcmLayout};
use fm_core::layout::{SampleId, SamplePacking};
use fm_core::params::MediaParams;
use fm_core::provider::{CatalogBuilder, DecodeFactory, Direction, Factory, OpenConfig, Support};
use fm_core::registry::{Availability, Capability, MediaKind, Operation, Provider};
use fm_core::session::{CodecBackend, DecodeBackend};
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, TimeBase};

const CODEC: &str = "adpcm_ima_dk3";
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
    fn next(&mut self, code:u8)->i16 {
        let magnitude = usize::from(code & 7);
        // DK3 uses a single integer product before truncating.
        let step = STEP[self.index];
        let delta = ((2*magnitude as i32+1)*step)>>3;
        let next = i32::from(self.sample) + if code & 8 == 0 {delta} else {-delta};
        self.sample = next.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
        self.index = (self.index as i32 + INDEX_DELTA[magnitude]).clamp(0,88) as usize;
        self.sample
    }
}
struct Block<'a>{states:[State;2],groups:&'a[u8],frames:usize,bytes:usize}
impl<'a> Block<'a>{
    fn parse(input:&'a[u8],channels:u16,rate:u32)->Result<Self>{
        if channels!=2{return Err(unsupported("IMA DK3 stereo only"))}
        if input.len()>MAX_PACKET_BYTES{return Err(limit("IMA DK3 packet cap"))}
        if input.len()<19 || (input.len()-16)%3!=0{return Err(invalid("IMA DK3 partial anchor or three-byte group"))}
        // Header bytes 0..2 and 4..10 are outside this bounded canonical profile.
        if input[..2]!=[0;2]||input[4..10]!=[0;6]||u32::from(u16::from_le_bytes([input[2],input[3]]))!=rate{return Err(unsupported("IMA DK3 anchor header or rate"))}
        if input[14]>88||input[15]>88{return Err(invalid("IMA DK3 step indices"))}
        let groups=&input[16..];let frames=groups.len()/3*4;let bytes=frames*4;
        if bytes>MAX_PCM_BYTES{return Err(limit("IMA DK3 decoded cap"))}
        let states=[State{sample:i16::from_le_bytes([input[10],input[11]]),index:usize::from(input[14])},State{sample:i16::from_le_bytes([input[12],input[13]]),index:usize::from(input[15])}];
        Ok(Self{states,groups,frames,bytes})
    }
    fn visit(&self,mut emit:impl FnMut(i16)){
        let [mut sum,mut diff]=self.states;
        for g in self.groups.chunks_exact(3){
            // Every three nibbles encode sum, difference, sum. Two stereo
            // frames share the updated difference. Output rematrix uses
            // signed 16-bit two's-complement wrap; predictors saturate.
            let codes=[g[0]&15,g[0]>>4,g[1]&15,g[1]>>4,g[2]&15,g[2]>>4];
            for q in codes.chunks_exact(3){
                let a=sum.next(q[0]);let d=diff.next(q[1]);
                emit(a.wrapping_add(d));emit(a.wrapping_sub(d));
                let b=sum.next(q[2]);emit(b.wrapping_add(d));emit(b.wrapping_sub(d));
            }
        }
    }
}
#[derive(Clone, Copy)]
struct Format { rate:u32, channels:u16, clock:TimeBase }
impl Format {
    fn probe(cfg:&OpenConfig)->Option<Self> {
        let s=cfg.stream();
        if cfg.direction()!=Direction::Decode || s.codec_name()!=CODEC || s.kind()!=MediaKind::Audio
            || cfg.options().is_some() || cfg.threads()!=1 || s.codec_tag().is_some_and(|t|t!=0x62)
            || !s.metadata().is_empty() || !s.side_data().is_empty() {return None;}
        let params=s.params()?;
        let MediaParams::Audio(a)=&params.media else {return None};
        let rate=a.sample_rate_hz.filter(|r|matches!(r,8000|22050|44100))?;
        let channels=a.channels.filter(|c|*c==2)?;
        let clock=s.time_base()?;
        if clock!=TimeBase::new(1,rate).ok()? || a.sample_id!=Some(SampleId::S16Le)
            || a.packing!=Some(SamplePacking::Interleaved)
            || params.coding!=Default::default() {return None;}
        if s.extradata().is_some(){return None;}
        Some(Self {rate,channels,clock})
    }
    fn decode(self,p:&Packet,budget:&MemoryBudget)->Result<Frame> {
        if !p.metadata().is_empty() || !p.side_data().is_empty() || p.flags().corrupt || p.flags().discard || p.position().is_some() {
            return Err(unsupported("IMA DK3 decoder does not project tags, side data or damaged blocks"));
        }
        let block=Block::parse(p.payload().as_slice(),self.channels,self.rate)?;
        let pts=p.pts().ok_or_else(||unsupported("IMA DK3 requires explicit PTS"))?;
        let dur=p.duration().ok_or_else(||unsupported("IMA DK3 requires explicit duration"))?;
        if pts.base()!=self.clock || dur.base()!=self.clock || dur.ticks()!=block.frames as i64 || pts.ticks().checked_add(dur.ticks()).is_none() {
            return Err(invalid("IMA timestamps do not match sample clock or block frame count"));
        }
        if p.dts().is_some_and(|v|v!=pts) {return Err(unsupported("IMA DK3 requires coincident DTS and PTS"));}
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
        Ok(if Format::probe(cfg).is_some(){Support::Supported}else{Support::Unsupported})
    }
    fn open(&self,cfg:&OpenConfig)->Result<Box<DecodeBackend>> {
        Ok(Box::new(Session {format:Format::probe(cfg).ok_or_else(||unsupported("unsupported IMA DK3 configuration"))?,
            budget:self.0.clone(),pending:None,draining:false}))
    }
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()> {
    b.register(Capability::new("native.adpcm_ima_dk3.decode".into(),CODEC.into(),vec![],
        MediaKind::Audio,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),
        0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(ImaFactory(budget.clone()))))
}


#[cfg(test)]mod tests{use super::*;
#[test]fn sum_difference_and_wrapping(){let mut b=[0u8;19];b[2..4].copy_from_slice(&22050u16.to_le_bytes());b[10..12].copy_from_slice(&1000i16.to_le_bytes());b[12..14].copy_from_slice(&100i16.to_le_bytes());b[16..].fill(0x12);let mut out=vec![];Block::parse(&b,2,22050).unwrap().visit(|v|out.push(v));assert_eq!(out,[1106,902,1110,906,1116,904,1118,906]);b[10..12].copy_from_slice(&32767i16.to_le_bytes());b[12..14].copy_from_slice(&32767i16.to_le_bytes());b[14]=88;b[15]=88;b[16..].fill(0x77);out.clear();Block::parse(&b,2,22050).unwrap().visit(|v|out.push(v));assert_eq!(out,[-2,0,-2,0,-2,0,-2,0]);b[14]=89;assert!(Block::parse(&b,2,22050).is_err());assert!(Block::parse(&b[..18],2,22050).is_err());}}
