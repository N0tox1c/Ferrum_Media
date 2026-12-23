//! Native mono IMA AMV independently anchored packets, MSB-first nibbles.
use crate::MAX_PACKET_BYTES;
use fm_core::codec::{PullOutcome, SubmitStatus};
use fm_core::frame::{AudioDesc, AudioFrame, ChannelLayout, FrameAnnotations, PcmLayout};
use fm_core::layout::{SampleId, SamplePacking};
use fm_core::params::MediaParams;
use fm_core::provider::{CatalogBuilder, DecodeFactory, EncodeFactory, Direction, Factory, OpenConfig, Support};
use fm_core::registry::{Availability, Capability, MediaKind, Operation, Provider};
use fm_core::session::{CodecBackend, DecodeBackend, EncodeBackend};
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, TimeBase, Timestamp};

const CODEC: &str = "adpcm_ima_amv";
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
        // AMV uses a single integer product before truncating.
        let step = STEP[self.index];
        let delta = ((2*magnitude as i32+1)*step)>>3;
        let next = i32::from(self.sample) + if code & 8 == 0 {delta} else {-delta};
        self.sample = next.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
        self.index = (self.index as i32 + INDEX_DELTA[magnitude]).clamp(0,88) as usize;
        self.sample
    }
}
struct Block<'a>{state:State,groups:&'a [u8],frames:usize,bytes:usize}
impl<'a> Block<'a>{
    fn parse(input:&'a [u8],channels:u16)->Result<Self>{
        if channels!=1{return Err(unsupported("IMA AMV mono only"))}
        if input.len()>MAX_PACKET_BYTES{return Err(limit("IMA AMV coded extent"))}
        if input.len()<9{return Err(invalid("IMA AMV incomplete block"))}
        let frames=u32::from_le_bytes(input[4..8].try_into().unwrap()) as usize;
        let groups=&input[8..];
        if frames!=groups.len()*2 || input[2]>88 || input[3]!=0{return Err(invalid("IMA AMV sample count or initial state"))}
        Ok(Self{state:State{sample:i16::from_le_bytes([input[0],input[1]]),index:usize::from(input[2])},groups,frames,bytes:frames*2})
    }
    fn visit(&self,mut emit:impl FnMut(i16)){
        let mut state=self.state;
        for &g in self.groups{emit(state.next(g>>4));emit(state.next(g&15));}
    }
}
pub fn decode_block(input:&[u8],channels:u16)->Result<Vec<i16>>{
    let b=Block::parse(input,channels)?;
    let mut out=Vec::new();out.try_reserve_exact(b.frames).map_err(|_|limit("IMA AMV decoded allocation"))?;
    b.visit(|x|out.push(x));Ok(out)
}
fn quantize(state:State,target:i16)->(u8,State,i32){
    let mut best=(i32::MAX,0u8,state);
    for code in 0..16{
        let mut candidate=state;let decoded=candidate.next(code);
        let error=(i32::from(target)-i32::from(decoded)).abs();
        if error<best.0{best=(error,code,candidate)}
    }
    (best.1,best.2,best.0)
}
pub fn encode_block(pcm:&[i16])->Result<Vec<u8>>{
    if pcm.is_empty() || pcm.len()%2!=0{return Err(invalid("IMA AMV requires nonempty even mono sample count"))}
    let size=8+pcm.len()/2;if size>MAX_PACKET_BYTES{return Err(limit("IMA AMV coded extent"))}
    // Independently choose the initial step with bounded lookahead. No
    // state depends on the previous packet. At most 89*32*16 trials.
    let mut best=(i64::MAX,0usize);
    for index in 0..=88{
        let mut trial=State{sample:pcm[0],index};let mut error=0i64;
        for &v in pcm.iter().take(32){
            let (_,next,e)=quantize(trial,v);trial=next;error+=i64::from(e)*i64::from(e);
        }
        if error<best.0{best=(error,index)}
    }
    let mut state=State{sample:pcm[0],index:best.1};
    let mut out=Vec::new();out.try_reserve_exact(size).map_err(|_|limit("IMA AMV coded allocation"))?;
    out.extend_from_slice(&pcm[0].to_le_bytes());out.extend_from_slice(&[state.index as u8,0]);out.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
    for x in pcm.chunks_exact(2){
        let mut byte=0;
        for &v in x{
            let (code,next,_)=quantize(state,v);
            byte=(byte<<4)|code;state=next;
        }
        out.push(byte);
    }
    Ok(out)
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
        let rate=a.sample_rate_hz.filter(|r|(1..=384_000).contains(r))?;
        let channels=a.channels.filter(|c|*c==1)?;
        let clock=s.time_base()?;
        if clock!=TimeBase::new(1,rate).ok()? || a.sample_id.is_some_and(|f|f!=SampleId::S16Le)
            || a.packing.is_some_and(|p|p!=SamplePacking::Interleaved)
            || params.coding.profile.is_some() || params.coding.level.is_some() {return None;}
        Some(Self {rate,channels,clock})
    }
    fn decode(self,p:&Packet,budget:&MemoryBudget)->Result<Frame> {
        if !p.metadata().is_empty() || !p.side_data().is_empty() || p.flags().corrupt || p.flags().discard {
            return Err(unsupported("IMA AMV decoder does not project tags, side data or damaged blocks"));
        }
        let block=Block::parse(p.payload().as_slice(),self.channels)?;
        let pts=p.pts().ok_or_else(||unsupported("IMA AMV requires explicit PTS"))?;
        let dur=p.duration().ok_or_else(||unsupported("IMA AMV requires explicit duration"))?;
        if pts.base()!=self.clock || dur.base()!=self.clock || dur.ticks()!=block.frames as i64 {
            return Err(invalid("IMA timestamps do not match sample clock or block frame count"));
        }
        if p.dts().is_some_and(|v|v!=pts) {return Err(unsupported("IMA AMV requires coincident DTS and PTS"));}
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
        Ok(Box::new(Session {format:Format::probe(cfg,Direction::Decode).ok_or_else(||unsupported("unsupported IMA AMV configuration"))?,
            budget:self.0.clone(),pending:None,draining:false}))
    }
}
struct EncoderSession{fmt:Format,budget:MemoryBudget,pending:Option<Packet>,draining:bool}
impl CodecBackend<Frame,Packet> for EncoderSession{
    fn submit(&mut self,frame:&Frame)->Result<SubmitStatus>{
        if self.draining{return Err(MediaError::new(ErrorKind::InvalidState,"IMA AMV encoder draining"))}
        if self.pending.is_some(){return Ok(SubmitStatus::NeedOutput)}
        let Frame::Audio(a)=frame else{return Err(unsupported("IMA AMV requires audio"))};
        let d=a.desc();let frames=d.samples_per_channel;
        if d.rate!=self.fmt.rate||d.channels!=ChannelLayout::Mono||d.packing!=PcmLayout::Interleaved||a.format()!=SampleId::S16Le||!frame.annotations().metadata().is_empty()||!frame.annotations().side_data().is_empty(){return Err(unsupported("IMA AMV frame geometry or annotations"))}
        let pts=frame.pts().ok_or_else(||invalid("IMA AMV PTS required"))?;
        let duration=frame.duration().ok_or_else(||invalid("IMA AMV duration required"))?;
        if pts.base()!=self.fmt.clock||duration!=Timestamp::new(frames as i64,self.fmt.clock)||frames==0||frames%2!=0||8+frames/2>MAX_PACKET_BYTES{return Err(invalid("IMA AMV frame count or timing"))}
        let mut pcm=Vec::new();pcm.try_reserve_exact(frames).map_err(|_|limit("PCM scratch allocation"))?;
        pcm.extend(a.bytes().chunks_exact(2).map(|x|i16::from_le_bytes([x[0],x[1]])));
        let coded=encode_block(&pcm)?;
        self.pending=Some(Packet::new(frame.stream(),frame.epoch(),SharedBytes::copy_from_slice(&self.budget,&coded)?,fm_core::packet::PacketHeader{pts:Some(pts),dts:Some(pts),duration:Some(duration),..Default::default()},Default::default())?);
        Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self)->Result<PullOutcome<Packet>>{Ok(match self.pending.take(){Some(p)=>PullOutcome::Item(p),None if self.draining=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
    fn finish(&mut self)->Result<()>{self.draining=true;Ok(())}
    fn discard(&mut self,_:Epoch)->Result<()>{self.pending=None;self.draining=false;Ok(())}
}
impl EncodeFactory for ImaFactory{
    fn probe(&self,cfg:&OpenConfig)->Result<Support>{Ok(if Format::probe(cfg,Direction::Encode).is_some(){Support::Supported}else{Support::Unsupported})}
    fn open(&self,cfg:&OpenConfig)->Result<Box<EncodeBackend>>{Ok(Box::new(EncoderSession{fmt:Format::probe(cfg,Direction::Encode).ok_or_else(||unsupported("unsupported IMA AMV config"))?,budget:self.0.clone(),pending:None,draining:false}))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()> {
    for (op,label,factory) in [(Operation::Decode,"decode",Factory::Decode(Box::new(ImaFactory(budget.clone())))),(Operation::Encode,"encode",Factory::Encode(Box::new(ImaFactory(budget.clone()))))]{
        b.register(Capability::new(format!("native.{CODEC}.{label}"),CODEC.into(),vec![],MediaKind::Audio,op,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,factory)?;
    }Ok(())
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn block_header_count_and_nibbles(){
        assert_eq!(decode_block(&[0,0,0,0,2,0,0,0,7],1).unwrap(),[0,13]);
        assert!(decode_block(&[0,0,89,0,2,0,0,0,7],1).is_err());
        assert!(decode_block(&[0,0,0,0,3,0,0,0,7],1).is_err());
        assert!(decode_block(&[0,0,0,0,2,0,0,0,7],2).is_err());
        assert!(encode_block(&[1,2,3]).is_err());
    }
    #[test]fn independent_encoder_state_and_saturation(){
        let src=[-32768,32767,0,-1];
        let a=encode_block(&src).unwrap();let b=encode_block(&src).unwrap();
        assert_eq!(a,b);assert_eq!(decode_block(&a,1).unwrap().len(),4);
        let x=encode_block(&[123;882]).unwrap();
        assert_eq!(decode_block(&x,1).unwrap(),vec![123;882]);
    }
}
