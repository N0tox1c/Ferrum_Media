//! Native Dialogic OKI ADPCM 4-bit; persistent predictor and explicit contiguous sample clock.
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes,
              TimeBase, Timestamp};
use fm_core::codec::{PullOutcome, SubmitStatus};
use fm_core::frame::{AudioDesc, AudioFrame, ChannelLayout, FrameAnnotations, PcmLayout};
use fm_core::layout::{SampleId, SamplePacking};
use fm_core::params::MediaParams;
use fm_core::provider::{CatalogBuilder, DecodeFactory, Factory, OpenConfig, Support};
use fm_core::registry::{Availability, Capability, MediaKind, Operation, Provider};
use fm_core::session::{CodecBackend, DecodeBackend};
use crate::MAX_PACKET_BYTES;

#[derive(Clone, Copy,Debug,Eq,PartialEq)]
struct Channel { sample:i32, index:usize }
impl Default for Channel {fn default()->Self {Self{sample:0,index:0}}}
impl Channel {
    fn advance(&mut self,code:u8)->i16{
        let n=usize::from(code&7);
        let delta=((2*n as i32+1)*crate::ima::STEP[self.index+8])>>3;
        self.sample=(self.sample+if code&8==0{delta}else{-delta}).clamp(-2048,2047);
        self.index=(self.index as i32+[-1,-1,-1,-1,2,4,6,8][n]).clamp(0,48) as usize;
        (self.sample*16) as i16
    }

}
type History=[Channel;2];
fn decode_inner(src:&[u8],ch:usize,mut history:History,out:&mut[u8])->History {
    for (&b,dst) in src.iter().zip(out.chunks_exact_mut(4)) {
        dst[..2].copy_from_slice(&history[0].advance(b>>4).to_le_bytes());
        dst[2..].copy_from_slice(&history[ch-1].advance(b&15).to_le_bytes());
    }history
}
pub fn decode_block(src:&[u8],channels:u16)->Result<Vec<u8>> {
    if !matches!(channels,1|2)||src.is_empty()||src.len()>MAX_PACKET_BYTES/4{return Err(invalid("invalid Dialogic OKI block geometry"));}
    let mut out=vec![0;src.len()*4];decode_inner(src,channels as usize,Default::default(),&mut out);Ok(out)
}
fn unsupported(text: &'static str) -> MediaError { MediaError::new(ErrorKind::Unsupported, text) }
fn invalid(text: &'static str) -> MediaError { MediaError::new(ErrorKind::InvalidData, text) }

#[derive(Clone, Copy)]
struct Format { rate: u32, layout: ChannelLayout, clock: TimeBase }

struct Native { budget: MemoryBudget }
impl Native {
    fn format(&self, cfg: &OpenConfig) -> Option<Format> {
        let s = cfg.stream();
        if s.kind() != MediaKind::Audio || s.codec_name() != "adpcm_ima_oki" || cfg.threads() != 1
            || cfg.options().is_some() || s.codec_tag().is_some_and(|tag|tag!=0x10) || s.extradata().is_some()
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
        Ok(Slot { format: self.format(cfg).ok_or_else(|| unsupported("Dialogic OKI ADPCM profile"))?,
            budget: self.budget.clone(), pending: None, ended: false, history:Default::default(), next_pts:None })
    }
}
impl DecodeFactory for Native {
    fn probe(&self, cfg: &OpenConfig) -> Result<Support> { self.support(cfg) }
    fn open(&self, cfg: &OpenConfig) -> Result<Box<DecodeBackend>> { Ok(Box::new(self.backend::<Frame>(cfg)?)) }
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()> {
    b.register(Capability::new("native.adpcm_ima_oki.decode".into(),"adpcm_ima_oki".into(),vec![],
        MediaKind::Audio,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),
        0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native{budget:budget.clone()})))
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
        let pts = pts.ok_or_else(|| unsupported("Dialogic OKI ADPCM requires explicit PTS"))?;
        let duration = duration.ok_or_else(|| unsupported("Dialogic OKI ADPCM requires explicit duration"))?;
        if pts.base() != self.format.clock || duration != d {
            return Err(invalid("Dialogic OKI ADPCM requires sample-clock timing consistent with access unit length"));
        }
        if self.next_pts.is_some_and(|p|p!=pts.ticks()){return Err(invalid("Dialogic OKI discontinuity requires epoch reset"));}
        Ok((d,pts.ticks().checked_add(d.ticks()).ok_or_else(||invalid("Dialogic OKI clock overflow"))?))
    }
}
impl CodecBackend<Packet,Frame> for Slot<Frame> {
    fn submit(&mut self, p: &Packet) -> Result<SubmitStatus> {
        if self.ended{return Err(MediaError::new(ErrorKind::InvalidState,"Dialogic OKI draining"));}
        if self.pending.is_some() { return Ok(SubmitStatus::NeedOutput); }
        let src = p.payload().as_slice();
        let channels = self.format.layout.channels();
        if src.len() > MAX_PACKET_BYTES/4 {
            return Err(MediaError::new(ErrorKind::ResourceLimit,"Dialogic OKI ADPCM decoded access unit exceeds 4096 bytes"));
        }
        if src.is_empty() { return Err(invalid("empty or incomplete Dialogic OKI ADPCM sample frame")); }
        if p.flags().discard || p.flags().corrupt || !p.side_data().is_empty() || !p.metadata().is_empty()
            || p.position().is_some() || p.dts().is_some_and(|d| Some(d) != p.pts()) {
            return Err(unsupported("Dialogic OKI ADPCM packet metadata/flags not representable by draft"));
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

#[cfg(test)]
mod tests{
    use super::*;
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
            let h=decode_inner(&src[..4],usize::from(ch),Default::default(),&mut two[..16]);
            decode_inner(&src[4..],usize::from(ch),h,&mut two[16..]);
            assert_eq!(one,two);
        }
    }
}
