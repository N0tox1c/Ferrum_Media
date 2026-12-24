//! Native ADX type 3, 500 Hz high-pass, 18-byte blocks /32 samples; explicit named profile. No file header, EOF block, loop or encryption support.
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

type History=[[i32;2];2];
// Fixed signed nearest-integer coefficients for the 500 Hz filter at admitted rates.
const RATES:[(u32,i32,i32);6]=[(8000,4508,-1240),(16000,6048,-2233),(22050,6569,-2634),(32000,7034,-3020),(44100,7334,-3283),(48000,7400,-3343)];
fn coeff(rate:u32)->Option<(i32,i32)>{RATES.iter().find(|x|x.0==rate).map(|x|(x.1,x.2))}
fn predict(h:[i32;2],c:(i32,i32))->i32{(h[0]*c.0+h[1]*c.1)>>12}
fn advance(h:&mut[i32;2],c:(i32,i32),scale:i32,code:i32)->i16{
    let v=(predict(*h,c)+code*scale).clamp(-32768,32767);*h=[v,h[0]];v as i16
}
fn decode_inner(src:&[u8],ch:usize,mut hist:History,c:(i32,i32))->Result<(History,Vec<u8>)>{
    if src.is_empty()||src.len()%(18*ch)!=0||src.len()/18*64>MAX_PACKET_BYTES{return Err(invalid("ADX exact bounded groups required"))}
    let mut out=vec![0;src.len()/18*64];
    for (group,g) in src.chunks_exact(18*ch).enumerate(){
        for (lane,b) in g.chunks_exact(18).enumerate(){
            let scale=i32::from(u16::from_be_bytes([b[0],b[1]]));
            if scale>=32768{return Err(invalid("ADX EOF/encryption not supported"))}
            let mut k=0;
            for x in &b[2..]{for n in [x>>4,x&15]{
                let code=i32::from((n as i8)<<4>>4);
                let idx=((group*32+k)*ch+lane)*2;out[idx..idx+2].copy_from_slice(&advance(&mut hist[lane],c,scale,code).to_le_bytes());k+=1;
            }}
        }
    }
    Ok((hist,out))
}
fn encode_inner(src:&[u8],ch:usize,mut hist:History,c:(i32,i32))->Result<(History,Vec<u8>)>{
    if src.is_empty()||src.len()%(64*ch)!=0||src.len()>MAX_PACKET_BYTES{return Err(invalid("ADX PCM must fill complete groups"))}
    let mut out=vec![0;src.len()/64*18];
    for (group,g) in src.chunks_exact(64*ch).enumerate(){
        for lane in 0..ch{
            let mut samples=[0i32;32];for (i,v) in samples.iter_mut().enumerate(){let off=(i*ch+lane)*2;*v=i32::from(i16::from_le_bytes([g[off],g[off+1]]));}
            let mut ideal=hist[lane];let mut scale=1;
            for s in samples{let e=s-predict(ideal,c);scale=scale.max(if e>0{(e+6)/7}else{(-e+7)/8});ideal=[s,ideal[0]];}
            let mut best=(i64::MAX,[0;18],[0;2]);
            for mul in [3,4,5,6,8,12,16]{let sc=(scale*mul/4).clamp(1,32767);let mut h=hist[lane];let mut codes=[0u8;18];codes[..2].copy_from_slice(&(sc as u16).to_be_bytes());let mut score=0i64;
                for (i,s) in samples.into_iter().enumerate(){let pred=predict(h,c);let mut choice=(i64::MAX,0);for n in -8..=7{let diff=i64::from((pred+n*sc).clamp(-32768,32767)-s);let e=diff*diff;if e<choice.0{choice=(e,n);}}
                    advance(&mut h,c,sc,choice.1);score+=choice.0;let nib=(choice.1&15) as u8;codes[2+i/2]|=nib<<if i%2==0{4}else{0};
                }
                if score<best.0{best=(score,codes,h);}
            }
            hist[lane]=best.2;let off=(group*ch+lane)*18;out[off..off+18].copy_from_slice(&best.1);
        }
    }
    Ok((hist,out))
}

fn unsupported(text: &'static str) -> MediaError { MediaError::new(ErrorKind::Unsupported, text) }
fn invalid(text: &'static str) -> MediaError { MediaError::new(ErrorKind::InvalidData, text) }

#[derive(Clone, Copy)]
struct Format { rate: u32, layout: ChannelLayout, clock: TimeBase }

struct Native { budget: MemoryBudget }
impl Native {
    fn format(&self, cfg: &OpenConfig) -> Option<Format> {
        let s = cfg.stream();
        if s.kind() != MediaKind::Audio || s.codec_name() != "adpcm_adx" || cfg.threads() != 1
            || cfg.options().is_some() || s.codec_tag().is_some() || s.extradata().is_some()
            || !s.side_data().is_empty() || !s.metadata().is_empty() { return None; }
        let params = s.params()?;
        let MediaParams::Audio(a) = &params.media else { return None; };
        let rate = a.sample_rate_hz.filter(|v| coeff(*v).is_some())?;
        let channels = a.channels?;
        let layout = match channels { 1 => ChannelLayout::Mono, 2 => ChannelLayout::Stereo, _ => return None };
        let clock = TimeBase::new(1, rate).ok()?;
        if a.sample_id != Some(SampleId::S16Le) || a.packing != Some(SamplePacking::Interleaved)
            || s.time_base() != Some(clock)
            || params.coding.profile.as_ref()!=Some(&fm_core::params::ProfileId::Named("adx-v3-500hz".into())) || params.coding.level.is_some()
            || params.coding.bitrate_bps.is_some_and(|b| b != 144 * u64::from(rate) * u64::from(channels)/32) {
            return None;
        }
        Some(Format { rate, layout, clock })
    }
    fn support(&self, cfg: &OpenConfig) -> Result<Support> {
        Ok(if self.format(cfg).is_some() { Support::Supported } else { Support::Unsupported })
    }
    fn backend<T>(&self, cfg: &OpenConfig) -> Result<Slot<T>> {
        Ok(Slot { format: self.format(cfg).ok_or_else(|| unsupported("ADX ADPCM profile"))?,
            budget: self.budget.clone(), pending: None, ended: false, history:Default::default(), next_pts:None, identity:None })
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
        let cap = Capability::new(format!("native.adpcm_adx.{suffix}"), "adpcm_adx".into(),
            Vec::new(), MediaKind::Audio, op, Provider::NativeRust, "r03-draft1".into(), 0,
            Availability::DeclaredAvailable)?;
        b.register(cap, factory)?;
    }
    Ok(())
}

struct Slot<T> { format: Format, budget: MemoryBudget, pending: Option<T>, ended: bool, history:History, next_pts:Option<i64>, identity:Option<(fm_core::StreamId,Epoch)> }
impl<T> Slot<T> {
    fn poll(&mut self) -> PullOutcome<T> {
        match self.pending.take() { Some(x) => PullOutcome::Item(x), None if self.ended => PullOutcome::Eof,
                                    None => PullOutcome::NeedInput }
    }
    fn reset(&mut self) { self.pending = None; self.ended = false; self.history=Default::default();self.next_pts=None;self.identity=None; }
    fn duration(&self, samples: usize, pts: Option<Timestamp>, duration: Option<Timestamp>) -> Result<(Timestamp,i64)> {
        let d = Timestamp::new(samples as i64, self.format.clock); // <= MAX_PACKET_BYTES
        let pts = pts.ok_or_else(|| unsupported("ADX ADPCM requires explicit PTS"))?;
        let duration = duration.ok_or_else(|| unsupported("ADX ADPCM requires explicit duration"))?;
        if pts.base() != self.format.clock || duration != d {
            return Err(invalid("ADX ADPCM requires sample-clock timing consistent with access unit length"));
        }
        if self.next_pts.is_some_and(|p|p!=pts.ticks()){return Err(invalid("ADX discontinuity requires epoch reset"));}
        Ok((d,pts.ticks().checked_add(d.ticks()).ok_or_else(||invalid("ADX clock overflow"))?))
    }
}
impl CodecBackend<Packet,Frame> for Slot<Frame> {
    fn submit(&mut self, p: &Packet) -> Result<SubmitStatus> {
        if self.ended{return Err(MediaError::new(ErrorKind::InvalidState,"ADX draining"));}
        if self.pending.is_some() { return Ok(SubmitStatus::NeedOutput); }
        let src = p.payload().as_slice();
        let channels = self.format.layout.channels();
        if src.len()/18*64 > MAX_PACKET_BYTES {
            return Err(MediaError::new(ErrorKind::ResourceLimit,"ADX ADPCM decoded access unit exceeds 4096 bytes"));
        }
        if src.is_empty()||src.len()%(18*channels)!=0 { return Err(invalid("empty or incomplete ADX ADPCM sample frame")); }
        if p.flags().discard || p.flags().corrupt || !p.side_data().is_empty() || !p.metadata().is_empty()
            || p.position().is_some() || p.dts().is_some_and(|d| Some(d) != p.pts()) {
            return Err(unsupported("ADX ADPCM packet metadata/flags not representable by draft"));
        }
        let n = src.len()/(18*channels)*32;
        if self.identity.is_some_and(|x|x!=(p.stream(),p.epoch())){return Err(invalid("ADX stream identity requires reset"))}
        let (d,next_pts)=self.duration(n,p.pts(),p.duration())?;
        let (history,scratch)=decode_inner(src,channels,self.history,coeff(self.format.rate).expect("validated ADX rate"))?;
        let bytes=SharedBytes::copy_from_slice(&self.budget,&scratch)?;
        let desc = AudioDesc { rate: self.format.rate, channels: self.format.layout, samples_per_channel: n,
            packing: PcmLayout::Interleaved };
        let frame = AudioFrame::with_annotations(p.stream(),p.epoch(),p.pts(),desc,bytes,
                                                FrameAnnotations::new(Some(d),Default::default())?)?;
        self.pending = Some(Frame::Audio(frame));self.history=history;self.next_pts=Some(next_pts);self.identity=Some((p.stream(),p.epoch()));
        Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self) -> Result<PullOutcome<Frame>> { Ok(self.poll()) }
    fn finish(&mut self) -> Result<()> { self.ended=true; Ok(()) }
    fn discard(&mut self, _:Epoch) -> Result<()> { self.reset(); Ok(()) }
}
impl CodecBackend<Frame,Packet> for Slot<Packet> {
    fn submit(&mut self, f: &Frame) -> Result<SubmitStatus> {
        if self.ended{return Err(MediaError::new(ErrorKind::InvalidState,"ADX draining"));}
        if self.pending.is_some() { return Ok(SubmitStatus::NeedOutput); }
        let Frame::Audio(a) = f else { return Err(unsupported("ADX ADPCM expected audio frame")); };
        if a.bytes().len() > MAX_PACKET_BYTES {
            return Err(MediaError::new(ErrorKind::ResourceLimit,"ADX ADPCM raw access unit exceeds 4096 bytes"));
        }
        if a.format() != SampleId::S16Le || a.desc().rate != self.format.rate ||
            a.desc().channels.positions() != self.format.layout.positions() || a.desc().packing != PcmLayout::Interleaved
            || !f.annotations().metadata().is_empty() || !f.annotations().side_data().is_empty() {
            return Err(unsupported("ADX ADPCM input format/layout or frame annotations unsupported"));
        }
        if a.bytes().is_empty()||a.bytes().len()%(64*self.format.layout.channels())!=0{return Err(invalid("ADX PCM must fill complete octets"));}
        if self.identity.is_some_and(|x|x!=(f.stream(),f.epoch())){return Err(invalid("ADX stream identity requires reset"))}
        let (d,next_pts)=self.duration(a.desc().samples_per_channel,f.pts(),f.duration())?;
        let (history,scratch)=encode_inner(a.bytes(),self.format.layout.channels(),self.history,coeff(self.format.rate).expect("validated ADX rate"))?;
        let bytes=SharedBytes::copy_from_slice(&self.budget,&scratch)?;
        let h = PacketHeader { pts:f.pts(), dts:f.pts(), duration:Some(d), position:None,
                               flags: PacketFlags { key:self.next_pts.is_none(), ..Default::default() } };
        self.pending = Some(Packet::new(f.stream(),f.epoch(),bytes,h,Default::default())?);self.history=history;self.next_pts=Some(next_pts);self.identity=Some((f.stream(),f.epoch()));
        Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self) -> Result<PullOutcome<Packet>> { Ok(self.poll()) }
    fn finish(&mut self) -> Result<()> { self.ended=true; Ok(()) }
    fn discard(&mut self, _:Epoch) -> Result<()> { self.reset(); Ok(()) }
}

#[cfg(test)]mod tests{use super::*;#[test]fn predictor_roundtrip_and_group_rejection(){
let raw:Vec<u8>=(0..128).flat_map(|i|((i*175-13000)as i16).to_le_bytes()).collect();
let (h,q)=encode_inner(&raw,2,Default::default(),coeff(44100).unwrap()).unwrap();
let (d,x)=decode_inner(&q,2,Default::default(),coeff(44100).unwrap()).unwrap();assert_eq!(h,d);assert_eq!(x.len(),raw.len());
assert!(decode_inner(&q[..q.len()-1],2,Default::default(),coeff(44100).unwrap()).is_err());
let mut b=q.clone();b[0]=0x80;assert!(decode_inner(&b,2,Default::default(),coeff(44100).unwrap()).is_err());
}
#[test]fn state_is_streamed_transactionally(){
 let rate=48000;let base=TimeBase::new(1,rate).unwrap();let budget=MemoryBudget::new(4096);
 let mut slot=Slot::<Frame>{format:Format{rate,layout:ChannelLayout::Mono,clock:base},budget:budget.clone(),pending:None,ended:false,history:Default::default(),next_pts:None,identity:None};
 let bytes=[0,24,0x77,0x88,0x1f,0x79,0x78,0,0x89,0,0x78,0x78,0xaa,0x91,3,7,9,0x91];
 let packet=|epoch,pts,raw:&[u8]|Packet::new(fm_core::StreamId(0),Epoch(epoch),SharedBytes::copy_from_slice(&budget,raw).unwrap(),PacketHeader{pts:Some(Timestamp::new(pts,base)),duration:Some(Timestamp::new(32,base)),..Default::default()},Default::default()).unwrap();
 let p=packet(0,0,&bytes);let next=packet(0,32,&bytes);
 assert_eq!(slot.submit(&p).unwrap(),SubmitStatus::Accepted);assert_eq!(slot.submit(&next).unwrap(),SubmitStatus::NeedOutput);
 let PullOutcome::Item(Frame::Audio(a))=slot.receive().unwrap()else{panic!("first frame")};assert_eq!(slot.submit(&packet(0,31,&bytes)).unwrap_err().kind,ErrorKind::InvalidData);
 assert!(slot.submit(&packet(1,32,&bytes)).is_err());assert!(slot.submit(&packet(0,32,&bytes[..17])).is_err());
 assert_eq!(slot.submit(&next).unwrap(),SubmitStatus::Accepted);let PullOutcome::Item(Frame::Audio(b))=slot.receive().unwrap()else{panic!("second frame")};
 let mut full=bytes.to_vec();full.extend_from_slice(&bytes);
 let (_,expected)=decode_inner(&full,1,Default::default(),coeff(rate).unwrap()).unwrap();assert_eq!([a.bytes(),b.bytes()].concat(),expected);
 slot.finish().unwrap();assert!(matches!(slot.receive().unwrap(),PullOutcome::Eof));slot.discard(Epoch(1)).unwrap();assert_eq!(slot.submit(&packet(1,100,&bytes)).unwrap(),SubmitStatus::Accepted);
}
}
