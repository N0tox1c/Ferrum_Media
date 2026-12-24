//! Native Dialogic OKI, SSI and zero-initialized headerless CRYO APC ADPCM. Persistent
//! predictor and explicit contiguous sample clock. No APC initial-state extradata.
//! SSI also provides a bounded native encoder using the identical predictor.
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes,
              TimeBase, Timestamp};
use fm_core::codec::{PullOutcome, SubmitStatus};
use fm_core::frame::{AudioDesc, AudioFrame, ChannelLayout, FrameAnnotations, PcmLayout};
use fm_core::layout::{SampleId, SamplePacking};
use fm_core::params::MediaParams;
use fm_core::provider::{CatalogBuilder, DecodeFactory, Direction, EncodeFactory, Factory, OpenConfig, Support};
use fm_core::registry::{Availability, Capability, MediaKind, Operation, Provider};
use fm_core::session::{CodecBackend, DecodeBackend, EncodeBackend};
use crate::MAX_PACKET_BYTES;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Wire {Oki,Ssi,Apc}
impl Wire {
    fn codec(self)->&'static str{match self{Self::Oki=>"adpcm_ima_oki",Self::Ssi=>"adpcm_ima_ssi",Self::Apc=>"adpcm_ima_apc"}}
}
#[derive(Clone, Copy,Debug,Eq,PartialEq)]
struct Channel { sample:i32, index:usize }
impl Default for Channel {fn default()->Self {Self{sample:0,index:0}}}
impl Channel {
    fn advance(&mut self,code:u8,wire:Wire)->i16{
        let n=usize::from(code&7);
        let step=crate::ima::STEP[self.index+if wire==Wire::Oki{8}else{0}];
        let delta=if wire==Wire::Ssi {(step>>3)+(if n&4!=0{step}else{0})+(if n&2!=0{step>>1}else{0})+(if n&1!=0{step>>2}else{0})}else{((2*n as i32+1)*step)>>3};
        let (min,max,max_index,scale)=if wire==Wire::Oki{(-2048,2047,48,16)}else{(-32768,32767,88,1)};
        self.sample=(self.sample+if code&8==0{delta}else{-delta}).clamp(min,max);
        self.index=(self.index as i32+[-1,-1,-1,-1,2,4,6,8][n]).clamp(0,max_index) as usize;
        (self.sample*scale) as i16
    }

}
type History=[Channel;2];
fn decode_inner(src:&[u8],ch:usize,mut history:History,out:&mut[u8],wire:Wire)->History {
    for (&b,dst) in src.iter().zip(out.chunks_exact_mut(4)) {
        dst[..2].copy_from_slice(&history[0].advance(b>>4,wire).to_le_bytes());
        dst[2..].copy_from_slice(&history[ch-1].advance(b&15,wire).to_le_bytes());
    }history
}
pub fn decode_block(src:&[u8],channels:u16)->Result<Vec<u8>> {
    if !matches!(channels,1|2)||src.is_empty()||src.len()>MAX_PACKET_BYTES/4{return Err(invalid("invalid Dialogic OKI block geometry"));}
    let mut out=vec![0;src.len()*4];decode_inner(src,channels as usize,Default::default(),&mut out,Wire::Oki);Ok(out)
}
fn unsupported(text: &'static str) -> MediaError { MediaError::new(ErrorKind::Unsupported, text) }
fn invalid(text: &'static str) -> MediaError { MediaError::new(ErrorKind::InvalidData, text) }

#[derive(Clone, Copy)]
struct Format { wire:Wire,rate: u32, layout: ChannelLayout, clock: TimeBase }

struct Native { budget: MemoryBudget,wire:Wire }
impl Native {
    fn format(&self, cfg: &OpenConfig) -> Option<Format> {
        let s = cfg.stream();
        if s.kind() != MediaKind::Audio || s.codec_name() != self.wire.codec() || cfg.threads() != 1
            || cfg.options().is_some() || s.codec_tag().is_some_and(|tag|self.wire!=Wire::Oki||tag!=0x10) || s.extradata().is_some()
            || !s.side_data().is_empty() || !s.metadata().is_empty() { return None; }
        let params = s.params()?;
        let MediaParams::Audio(a) = &params.media else { return None; };
        let rate = a.sample_rate_hz.filter(|v| (1..=384_000).contains(v))?;
        let channels = a.channels?;
        let layout = match channels { 1 => ChannelLayout::Mono, 2 => ChannelLayout::Stereo, _ => return None };
        let clock = TimeBase::new(1, rate).ok()?;
        if a.sample_id != Some(SampleId::S16Le) || a.packing != Some(SamplePacking::Interleaved)
            || s.time_base() != Some(clock)
            || params.coding.profile.is_some() || params.coding.level.is_some()
            || params.coding.bitrate_bps.is_some_and(|b| b != 4 * u64::from(rate) * u64::from(channels)) {
            return None;
        }
        Some(Format { wire:self.wire,rate, layout, clock })
    }
    fn support(&self, cfg: &OpenConfig) -> Result<Support> {
        Ok(if self.format(cfg).is_some() { Support::Supported } else { Support::Unsupported })
    }
    fn backend<T>(&self, cfg: &OpenConfig) -> Result<Slot<T>> {
        Ok(Slot { format: self.format(cfg).ok_or_else(|| unsupported("headerless ADPCM profile"))?,
            budget: self.budget.clone(), pending: None, ended: false, history:Default::default(), next_pts:None })
    }
}
impl DecodeFactory for Native {
    fn probe(&self, cfg: &OpenConfig) -> Result<Support> { self.support(cfg) }
    fn open(&self, cfg: &OpenConfig) -> Result<Box<DecodeBackend>> { Ok(Box::new(self.backend::<Frame>(cfg)?)) }
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()> {
    for wire in [Wire::Oki,Wire::Ssi,Wire::Apc]{
        b.register(Capability::new(format!("native.{}.decode",wire.codec()),wire.codec().into(),vec![],
            MediaKind::Audio,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),
            0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native{budget:budget.clone(),wire})))?;
    }
    b.register(Capability::new("native.adpcm_ima_ssi.encode".into(),"adpcm_ima_ssi".into(),vec![],
        MediaKind::Audio,Operation::Encode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,
        Factory::Encode(Box::new(Native{budget:budget.clone(),wire:Wire::Ssi})))?;
    Ok(())
}

struct Slot<T> { format: Format, budget: MemoryBudget, pending: Option<T>, ended: bool, history:History, next_pts:Option<i64> }
impl<T> Slot<T> {
    fn poll(&mut self) -> PullOutcome<T> {
        match self.pending.take() { Some(x) => PullOutcome::Item(x), None if self.ended => PullOutcome::Eof,
                                    None => PullOutcome::NeedInput }
    }
    fn reset(&mut self) { self.pending = None; self.ended = false; self.history=Default::default();self.next_pts=None; }
    fn duration(&self, samples: usize, pts: Option<Timestamp>, duration: Option<Timestamp>) -> Result<(Timestamp,i64)> {
        let d = Timestamp::new(samples as i64, self.format.clock); // <= MAX_PACKET_BYTES
        let pts = pts.ok_or_else(|| unsupported("headerless ADPCM requires explicit PTS"))?;
        let duration = duration.ok_or_else(|| unsupported("headerless ADPCM requires explicit duration"))?;
        if pts.base() != self.format.clock || duration != d {
            return Err(invalid("headerless ADPCM requires sample-clock timing consistent with access unit length"));
        }
        if self.next_pts.is_some_and(|p|p!=pts.ticks()){return Err(invalid("headerless ADPCM discontinuity requires epoch reset"));}
        Ok((d,pts.ticks().checked_add(d.ticks()).ok_or_else(||invalid("headerless ADPCM clock overflow"))?))
    }
}
impl CodecBackend<Packet,Frame> for Slot<Frame> {
    fn submit(&mut self, p: &Packet) -> Result<SubmitStatus> {
        if self.ended{return Err(MediaError::new(ErrorKind::InvalidState,"headerless ADPCM draining"));}
        if self.pending.is_some() { return Ok(SubmitStatus::NeedOutput); }
        let src = p.payload().as_slice();
        let channels = self.format.layout.channels();
        if src.len() > MAX_PACKET_BYTES/4 {
            return Err(MediaError::new(ErrorKind::ResourceLimit,"headerless ADPCM decoded access unit exceeds 4096 bytes"));
        }
        if src.is_empty() { return Err(invalid("empty or incomplete headerless ADPCM sample frame")); }
        if p.flags().discard || p.flags().corrupt || !p.side_data().is_empty() || !p.metadata().is_empty()
            || p.position().is_some() || p.dts().is_some_and(|d| Some(d) != p.pts()) {
            return Err(unsupported("headerless ADPCM packet metadata/flags not representable by draft"));
        }
        let n = src.len()*2/channels;
        let (d,next_pts)=self.duration(n,p.pts(),p.duration())?;
        let mut scratch=[0;MAX_PACKET_BYTES];
        let history=decode_inner(src,channels,self.history,&mut scratch[..4*src.len()],self.format.wire);
        let bytes=SharedBytes::copy_from_slice(&self.budget,&scratch[..4*src.len()])?;
        let desc = AudioDesc { rate: self.format.rate, channels: self.format.layout, samples_per_channel: n,
            packing: PcmLayout::Interleaved };
        let frame = AudioFrame::with_annotations(p.stream(),p.epoch(),p.pts(),desc,bytes,
                                                FrameAnnotations::new(Some(d),Default::default())?)?;
        self.pending = Some(Frame::Audio(frame));self.history=history;self.next_pts=Some(next_pts);
        Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self) -> Result<PullOutcome<Frame>> { Ok(self.poll()) }
    fn finish(&mut self) -> Result<()> { self.ended=true; Ok(()) }
    fn discard(&mut self, _:Epoch) -> Result<()> { self.reset(); Ok(()) }
}

// Greedy minimum squared-error code selection; ties deterministically choose
// the lowest nibble. State uses the same split-fraction quantizer as SSI decode.
fn ssi_quantize(state:&mut Channel,target:i16)->u8{
    let mut best=(i32::MAX,0u8,*state);
    for code in 0..16{let mut candidate=*state;let decoded=candidate.advance(code,Wire::Ssi);let error=(i32::from(target)-i32::from(decoded)).abs();if error<best.0{best=(error,code,candidate)}}
    *state=best.2;best.1
}
fn ssi_encode_inner(raw:&[u8],ch:usize,mut history:History,out:&mut[u8])->History{
    for (samples,b) in raw.chunks_exact(4).zip(out){
        let hi=ssi_quantize(&mut history[0],i16::from_le_bytes([samples[0],samples[1]]));
        let lo=ssi_quantize(&mut history[ch-1],i16::from_le_bytes([samples[2],samples[3]]));
        *b=(hi<<4)|lo;
    }history
}
impl EncodeFactory for Native{
    fn probe(&self,cfg:&OpenConfig)->Result<Support>{Ok(if cfg.direction()==Direction::Encode && self.wire==Wire::Ssi && self.format(cfg).is_some_and(|f|matches!(f.rate,8000|22050|44100|48000)){Support::Supported}else{Support::Unsupported})}
    fn open(&self,cfg:&OpenConfig)->Result<Box<EncodeBackend>>{
        if cfg.direction()!=Direction::Encode||self.wire!=Wire::Ssi||!self.format(cfg).is_some_and(|f|matches!(f.rate,8000|22050|44100|48000)){return Err(unsupported("SSI encoder profile"))}
        Ok(Box::new(self.backend::<Packet>(cfg)?))
    }
}
impl CodecBackend<Frame,Packet> for Slot<Packet>{
    fn submit(&mut self,frame:&Frame)->Result<SubmitStatus>{
        if self.ended{return Err(MediaError::new(ErrorKind::InvalidState,"SSI encoder draining"))}
        if self.pending.is_some(){return Ok(SubmitStatus::NeedOutput)}
        let Frame::Audio(a)=frame else{return Err(unsupported("SSI encoder requires AudioFrame"))};
        let d=a.desc();let ch=self.format.layout.channels();let raw=a.bytes();
        if self.format.wire!=Wire::Ssi||d.rate!=self.format.rate||d.channels!=self.format.layout||d.packing!=PcmLayout::Interleaved||a.format()!=SampleId::S16Le||!frame.annotations().metadata().is_empty()||!frame.annotations().side_data().is_empty(){return Err(unsupported("SSI encoder geometry or annotations"))}
        if raw.is_empty()||raw.len()>MAX_PACKET_BYTES||raw.len()%4!=0||d.samples_per_channel.checked_mul(ch*2)!=Some(raw.len()){return Err(invalid("SSI encoder needs full nibble pairs and bounded PCM extent"))}
        let (duration,next_pts)=self.duration(d.samples_per_channel,frame.pts(),frame.duration())?;
        let mut scratch=[0u8;MAX_PACKET_BYTES/4];let count=raw.len()/4;
        let history=ssi_encode_inner(raw,ch,self.history,&mut scratch[..count]);
        let bytes=SharedBytes::copy_from_slice(&self.budget,&scratch[..count])?;
        let header=fm_core::packet::PacketHeader{pts:frame.pts(),dts:frame.pts(),duration:Some(duration),flags:fm_core::packet::PacketFlags{key:self.next_pts.is_none(),..Default::default()},..Default::default()};
        let packet=Packet::new(frame.stream(),frame.epoch(),bytes,header,Default::default())?;
        self.pending=Some(packet);self.history=history;self.next_pts=Some(next_pts);Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self)->Result<PullOutcome<Packet>>{Ok(self.poll())}
    fn finish(&mut self)->Result<()>{self.ended=true;Ok(())}
    fn discard(&mut self,_:Epoch)->Result<()>{self.reset();Ok(())}
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn ssi_encoder_history_backpressure_budget_reset(){
        use fm_core::StreamId;
        for layout in [ChannelLayout::Mono,ChannelLayout::Stereo]{
            let clock=TimeBase::new(1,8000).unwrap();let budget=MemoryBudget::new(16);
            let mut slot=Slot::<Packet>{format:Format{wire:Wire::Ssi,rate:8000,layout,clock},budget:budget.clone(),pending:None,ended:false,history:Default::default(),next_pts:None};
            let n=8/layout.channels();let make=|t:i64,seed:i16|{
                let raw:Vec<u8>=(0..8).flat_map(|i|(seed+i*1000).to_le_bytes()).collect();
                Frame::Audio(AudioFrame::with_typed_annotations(StreamId(0),Epoch(0),Some(Timestamp::new(t,clock)),AudioDesc{rate:8000,channels:layout,samples_per_channel:n,packing:PcmLayout::Interleaved},SampleId::S16Le,SharedBytes::copy_from_slice(&MemoryBudget::new(64),&raw).unwrap(),FrameAnnotations::new(Some(Timestamp::new(n as i64,clock)),Default::default()).unwrap()).unwrap())};
            let a=make(-20,100);let b=make(-20+n as i64,8100);
            assert!(matches!(slot.submit(&a).unwrap(),SubmitStatus::Accepted));assert!(matches!(slot.submit(&b).unwrap(),SubmitStatus::NeedOutput));
            let PullOutcome::Item(p)=slot.receive().unwrap()else{panic!()};let first=p.payload().as_slice().to_vec();assert!(p.flags().key);drop(p);
            let h=slot.history;assert!(slot.submit(&make(10,8100)).is_err());assert_eq!(slot.history,h);
            let hold=SharedBytes::copy_from_slice(&budget,&[0;16]).unwrap();assert!(slot.submit(&b).is_err());assert_eq!(slot.history,h);drop(hold);
            assert!(matches!(slot.submit(&b).unwrap(),SubmitStatus::Accepted));let PullOutcome::Item(p)=slot.receive().unwrap()else{panic!()};assert!(!p.flags().key);
            let mut raw=Vec::new();for f in [&a,&b]{let Frame::Audio(x)=f else{panic!()};raw.extend(x.bytes())};let mut expected=[0;8];ssi_encode_inner(&raw,layout.channels(),Default::default(),&mut expected);assert_eq!([first.clone(),p.payload().as_slice().to_vec()].concat(),expected);
            slot.finish().unwrap();assert!(matches!(slot.receive().unwrap(),PullOutcome::Eof));slot.discard(Epoch(1)).unwrap();assert!(matches!(slot.submit(&a).unwrap(),SubmitStatus::Accepted));let PullOutcome::Item(p)=slot.receive().unwrap()else{panic!()};assert_eq!(p.payload().as_slice(),first);assert!(p.flags().key);
        }
    }
    #[test]fn i16_ima_rounding_and_state(){
        let src=[0x12,0x34,0x56,0x78];
        for (wire,expected) in [(Wire::Ssi,[1,4,8,15,27,47,88,82]),(Wire::Apc,[2,6,12,19,31,52,95,89])]{
            let mut raw=[0;16];
            decode_inner(&src,1,Default::default(),&mut raw,wire);
            let actual:Vec<_>=raw.chunks_exact(2).map(|p|i16::from_le_bytes([p[0],p[1]])).collect();
            assert_eq!(actual,expected);
            for ch in [1,2]{
                let mut whole=[0;16];let mut split=[0;16];
                decode_inner(&src,ch,Default::default(),&mut whole,wire);
                let h=decode_inner(&src[..2],ch,Default::default(),&mut split[..8],wire);
                decode_inner(&src[2..],ch,h,&mut split[8..],wire);
                assert_eq!(whole,split);
            }
        }
    }
    #[test]fn packet_history_commits_only_after_budget_and_clock_admission(){
        let clock=TimeBase::new(1,8000).unwrap();
        for wire in [Wire::Ssi,Wire::Apc]{
            let budget=MemoryBudget::new(64);
            let mut slot=Slot::<Frame>{format:Format{wire,rate:8000,layout:ChannelLayout::Mono,clock},
                budget:budget.clone(),pending:None,ended:false,history:Default::default(),next_pts:None};
            let make=|bytes:&[u8],tick:i64|Packet::new(fm_core::StreamId(0),Epoch(0),
                SharedBytes::copy_from_slice(&MemoryBudget::new(64),bytes).unwrap(),
                fm_core::packet::PacketHeader{pts:Some(Timestamp::new(tick,clock)),
                duration:Some(Timestamp::new((bytes.len()*2) as i64,clock)),..Default::default()},Default::default()).unwrap();
            let a=make(&[0x12,0x34],0);let b=make(&[0x56,0x78],4);
            assert!(matches!(slot.submit(&a).unwrap(),SubmitStatus::Accepted));
            assert!(matches!(slot.submit(&b).unwrap(),SubmitStatus::NeedOutput));
            let PullOutcome::Item(Frame::Audio(first))=slot.receive().unwrap()else{panic!("missing first frame")};
            let good_state=slot.history;
            assert!(slot.submit(&make(&[0x56,0x78],5)).is_err());
            let used=budget.used();let _hold=SharedBytes::copy_from_slice(&budget,&vec![0;64-used]).unwrap();
            assert!(slot.submit(&b).is_err());assert_eq!(slot.history,good_state);assert_eq!(slot.next_pts,Some(4));
            drop(_hold);
            assert!(matches!(slot.submit(&b).unwrap(),SubmitStatus::Accepted));
            let PullOutcome::Item(Frame::Audio(second))=slot.receive().unwrap()else{panic!("missing second frame")};
            let mut expected=[0;16];
            decode_inner(&[0x12,0x34,0x56,0x78],1,Default::default(),&mut expected,wire);
            assert_eq!(first.bytes(),&expected[..8]);assert_eq!(second.bytes(),&expected[8..]);
            slot.discard(Epoch(1)).unwrap();assert_eq!(slot.history,History::default());assert!(slot.next_pts.is_none());
        }
    }
    #[test]fn dialogic_twelve_bit_saturation_and_nibble_order(){
        let src=[0x00,0x01,0x02,0x03];
        let raw=decode_block(&src,1).unwrap();
        let actual:Vec<_>=raw.chunks_exact(2).map(|p|i16::from_le_bytes([p[0],p[1]])).collect();
        assert_eq!(actual,[32,64,96,192,224,384,416,640]);
        let raw=decode_block(&src,2).unwrap();
        let actual:Vec<_>=raw.chunks_exact(2).map(|p|i16::from_le_bytes([p[0],p[1]])).collect();
        assert_eq!(actual,[32,32,64,128,96,288,128,512]);
        let raw=decode_block(&[0x77;128],1).unwrap();
        assert_eq!(i16::from_le_bytes(raw[raw.len()-2..].try_into().unwrap()),32752);
        let raw=decode_block(&[0xff;128],1).unwrap();
        assert_eq!(i16::from_le_bytes(raw[raw.len()-2..].try_into().unwrap()),-32768);
    }
    #[test]fn contiguous_history_matches_whole_packet(){
        let src=[0x45,0x78,0x34,0x56,0x54,0x32,0x78,0xff];
        for ch in [1,2]{
            let one=decode_block(&src,ch).unwrap();let mut two=[0u8;32];
            let h=decode_inner(&src[..4],usize::from(ch),Default::default(),&mut two[..16],Wire::Oki);
            decode_inner(&src[4..],usize::from(ch),h,&mut two[16..],Wire::Oki);
            assert_eq!(one,two);
        }
    }
}
