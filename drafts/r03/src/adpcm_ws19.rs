//! Native IMA Westwood ADPCM 4-bit; persistent predictor and explicit contiguous sample clock.
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes,
              TimeBase, Timestamp};
use fm_core::codec::{PullOutcome, SubmitStatus};
use fm_core::frame::{AudioDesc, AudioFrame, ChannelLayout, FrameAnnotations, PcmLayout};
use fm_core::layout::{SampleId, SamplePacking};
use fm_core::packet::{PacketFlags, PacketHeader};
use fm_core::params::MediaParams;
use fm_core::provider::{CatalogBuilder, DecodeFactory, EncodeFactory, Factory, OpenConfig, Support};
use fm_core::registry::{Availability, Capability, MediaKind, Operation, Provider};
use fm_core::session::{CodecBackend, DecodeBackend, EncodeBackend};
use crate::MAX_PACKET_BYTES;

#[derive(Clone, Copy,Debug,Eq,PartialEq)]
struct Channel { sample:i32, index:usize }
impl Default for Channel {fn default()->Self {Self{sample:0,index:0}}}
impl Channel {
    fn advance(&mut self,code:u8)->i16{
        let n=usize::from(code&7);
        let delta=((2*n as i32+1)*crate::ima::STEP[self.index])>>3;
        self.sample=(self.sample+if code&8==0{delta}else{-delta}).clamp(-32768,32767);
        self.index=(self.index as i32+[-1,-1,-1,-1,2,4,6,8][n]).clamp(0,88) as usize;
        self.sample as i16
    }
    fn choose(&mut self,target:i16)->u8 {
        let mut best=(i32::MAX,0u8);
        for n in 0..16 {let mut next=*self;let err=(i32::from(next.advance(n))-i32::from(target)).abs();
            if (err,n)<best {best=(err,n);}
        }
        self.advance(best.1);best.1
    }
}
type History=[Channel;2];
fn decode_inner(src:&[u8],ch:usize,mut history:History,out:&mut[u8])->History {
    // Each group contains one octet per channel. Its lower/upper nibble
    // are two successive samples of that channel, not two channels.
    for (group,dst) in src.chunks_exact(ch).zip(out.chunks_exact_mut(4*ch)){
        for (c,&b) in group.iter().enumerate(){
            dst[c*2..c*2+2].copy_from_slice(&history[c].advance(b&15).to_le_bytes());
            let i=(ch+c)*2;dst[i..i+2].copy_from_slice(&history[c].advance(b>>4).to_le_bytes());
        }
    }history
}
fn encode_inner(src:&[u8],ch:usize,mut history:History,out:&mut[u8])->History {
    for (group,dst) in src.chunks_exact(4*ch).zip(out.chunks_exact_mut(ch)){
        for (c,b) in dst.iter_mut().enumerate(){
            let i=c*2;let j=(ch+c)*2;
            let a=history[c].choose(i16::from_le_bytes([group[i],group[i+1]]));
            let z=history[c].choose(i16::from_le_bytes([group[j],group[j+1]]));
            *b=a|(z<<4);
        }
    }history
}
pub fn decode_block(src:&[u8],channels:u16)->Result<Vec<u8>> {
    if !matches!(channels,1|2)||src.is_empty()||src.len()>MAX_PACKET_BYTES/4||src.len()%usize::from(channels)!=0{return Err(invalid("invalid IMA Westwood block geometry"));}
    let mut out=vec![0;src.len()*4];decode_inner(src,channels as usize,Default::default(),&mut out);Ok(out)
}
pub fn encode_block(src:&[u8],channels:u16)->Result<Vec<u8>> {
    if !matches!(channels,1|2)||src.is_empty()||src.len()>MAX_PACKET_BYTES||src.len()%(4*usize::from(channels))!=0{return Err(invalid("invalid IMA Westwood PCM geometry"));}
    let mut out=vec![0;src.len()/4];encode_inner(src,channels as usize,Default::default(),&mut out);Ok(out)
}

fn unsupported(text: &'static str) -> MediaError { MediaError::new(ErrorKind::Unsupported, text) }
fn invalid(text: &'static str) -> MediaError { MediaError::new(ErrorKind::InvalidData, text) }

#[derive(Clone, Copy)]
struct Format { rate: u32, layout: ChannelLayout, clock: TimeBase }

struct Native { budget: MemoryBudget }
impl Native {
    fn format(&self, cfg: &OpenConfig) -> Option<Format> {
        let s = cfg.stream();
        if s.kind() != MediaKind::Audio || s.codec_name() != "adpcm_ima_ws" || cfg.threads() != 1
            || cfg.options().is_some() || s.codec_tag().is_some() || s.extradata().is_some()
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
        Some(Format { rate, layout, clock })
    }
    fn support(&self, cfg: &OpenConfig) -> Result<Support> {
        Ok(if self.format(cfg).is_some() { Support::Supported } else { Support::Unsupported })
    }
    fn backend<T>(&self, cfg: &OpenConfig) -> Result<Slot<T>> {
        Ok(Slot { format: self.format(cfg).ok_or_else(|| unsupported("IMA Westwood ADPCM profile"))?,
            budget: self.budget.clone(), pending: None, ended: false, history:Default::default(), next_pts:None })
    }
}
impl DecodeFactory for Native {
    fn probe(&self, cfg: &OpenConfig) -> Result<Support> { self.support(cfg) }
    fn open(&self, cfg: &OpenConfig) -> Result<Box<DecodeBackend>> { Ok(Box::new(self.backend::<Frame>(cfg)?)) }
}
impl EncodeFactory for Native {
    fn probe(&self, cfg: &OpenConfig) -> Result<Support> { self.support(cfg) }
    fn open(&self, cfg: &OpenConfig) -> Result<Box<EncodeBackend>> { Ok(Box::new(self.backend::<Packet>(cfg)?)) }
}

pub fn register(b: &mut CatalogBuilder, budget: &MemoryBudget) -> Result<()> {
    for (op, suffix) in [(Operation::Decode,"decode"), (Operation::Encode,"encode")] {
        let native = Native { budget: budget.clone() };
        let factory = if op == Operation::Decode { Factory::Decode(Box::new(native)) }
            else { Factory::Encode(Box::new(native)) };
        let cap = Capability::new(format!("native.adpcm_ima_ws.{suffix}"), "adpcm_ima_ws".into(),
            Vec::new(), MediaKind::Audio, op, Provider::NativeRust, "r03-draft1".into(), 0,
            Availability::DeclaredAvailable)?;
        b.register(cap, factory)?;
    }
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
        let pts = pts.ok_or_else(|| unsupported("IMA Westwood ADPCM requires explicit PTS"))?;
        let duration = duration.ok_or_else(|| unsupported("IMA Westwood ADPCM requires explicit duration"))?;
        if pts.base() != self.format.clock || duration != d {
            return Err(invalid("IMA Westwood ADPCM requires sample-clock timing consistent with access unit length"));
        }
        if self.next_pts.is_some_and(|p|p!=pts.ticks()){return Err(invalid("IMA Westwood discontinuity requires epoch reset"));}
        Ok((d,pts.ticks().checked_add(d.ticks()).ok_or_else(||invalid("IMA Westwood clock overflow"))?))
    }
}
impl CodecBackend<Packet,Frame> for Slot<Frame> {
    fn submit(&mut self, p: &Packet) -> Result<SubmitStatus> {
        if self.ended{return Err(MediaError::new(ErrorKind::InvalidState,"IMA Westwood draining"));}
        if self.pending.is_some() { return Ok(SubmitStatus::NeedOutput); }
        let src = p.payload().as_slice();
        let channels = self.format.layout.channels();
        if src.len() > MAX_PACKET_BYTES/4 {
            return Err(MediaError::new(ErrorKind::ResourceLimit,"IMA Westwood ADPCM decoded access unit exceeds 4096 bytes"));
        }
        if src.is_empty()||src.len()%channels!=0 { return Err(invalid("empty or incomplete IMA Westwood ADPCM sample frame")); }
        if p.flags().discard || p.flags().corrupt || !p.side_data().is_empty() || !p.metadata().is_empty()
            || p.position().is_some() || p.dts().is_some_and(|d| Some(d) != p.pts()) {
            return Err(unsupported("IMA Westwood ADPCM packet metadata/flags not representable by draft"));
        }
        let n = src.len()*2/channels;
        let (d,next_pts)=self.duration(n,p.pts(),p.duration())?;
        let mut scratch=[0;MAX_PACKET_BYTES];
        let history=decode_inner(src,channels,self.history,&mut scratch[..4*src.len()]);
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
impl CodecBackend<Frame,Packet> for Slot<Packet> {
    fn submit(&mut self, f: &Frame) -> Result<SubmitStatus> {
        if self.ended{return Err(MediaError::new(ErrorKind::InvalidState,"IMA Westwood draining"));}
        if self.pending.is_some() { return Ok(SubmitStatus::NeedOutput); }
        let Frame::Audio(a) = f else { return Err(unsupported("IMA Westwood ADPCM expected audio frame")); };
        if a.bytes().len() > MAX_PACKET_BYTES {
            return Err(MediaError::new(ErrorKind::ResourceLimit,"IMA Westwood ADPCM raw access unit exceeds 4096 bytes"));
        }
        if a.format() != SampleId::S16Le || a.desc().rate != self.format.rate ||
            a.desc().channels.positions() != self.format.layout.positions() || a.desc().packing != PcmLayout::Interleaved
            || !f.annotations().metadata().is_empty() || !f.annotations().side_data().is_empty() {
            return Err(unsupported("IMA Westwood ADPCM input format/layout or frame annotations unsupported"));
        }
        if a.bytes().is_empty()||a.bytes().len()%(4*self.format.layout.channels())!=0{return Err(invalid("IMA Westwood PCM must fill complete octets"));}
        let (d,next_pts)=self.duration(a.desc().samples_per_channel,f.pts(),f.duration())?;
        let mut scratch=[0;MAX_PACKET_BYTES/4];
        let history=encode_inner(a.bytes(),self.format.layout.channels(),self.history,&mut scratch[..a.bytes().len()/4]);
        let bytes=SharedBytes::copy_from_slice(&self.budget,&scratch[..a.bytes().len()/4])?;
        let h = PacketHeader { pts:f.pts(), dts:f.pts(), duration:Some(d), position:None,
                               flags: PacketFlags { key:self.next_pts.is_none(), ..Default::default() } };
        self.pending = Some(Packet::new(f.stream(),f.epoch(),bytes,h,Default::default())?);self.history=history;self.next_pts=Some(next_pts);
        Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self) -> Result<PullOutcome<Packet>> { Ok(self.poll()) }
    fn finish(&mut self) -> Result<()> { self.ended=true; Ok(()) }
    fn discard(&mut self, _:Epoch) -> Result<()> { self.reset(); Ok(()) }
}



#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn westwood_low_first_and_stereo_groups(){
        let src=[0x7f,0x7f];
        let raw=decode_block(&src,1).unwrap();
        let actual:Vec<_>=raw.chunks_exact(2).map(|p|i16::from_le_bytes([p[0],p[1]])).collect();
        assert_eq!(actual,[-13,17,-46,90]);
        let raw=decode_block(&[0xff,0x77,0xff,0x77],2).unwrap();
        let actual:Vec<_>=raw.chunks_exact(2).map(|p|i16::from_le_bytes([p[0],p[1]])).collect();
        assert_eq!(actual,[-13,13,-43,43,-106,106,-242,242]);
        assert!(decode_block(&[0x12],2).is_err());
    }
    #[test]fn continuity_of_persistent_channel_histories(){
        let src=[0x45,0x78,0x34,0x56,0x54,0x32,0x78,0xff];
        for ch in [1,2]{
            let one=decode_block(&src,ch).unwrap();let mut two=[0u8;32];
            let h=decode_inner(&src[..4],usize::from(ch),Default::default(),&mut two[..16]);
            decode_inner(&src[4..],usize::from(ch),h,&mut two[16..]);
            assert_eq!(one,two);
        }
    }
}
