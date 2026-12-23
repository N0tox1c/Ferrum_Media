//! Independent-block, lossy 4-bit IMA ADPCM encoding for Microsoft WAV.
//! One interleaved S16LE frame becomes one block; no padding or tail trimming.
//! The header predictor is exact. Choose the initial step index by bounded
//! lookahead; quantize subsequent scalars against the reconstructed predictor.
use crate::ima::STEP;
use crate::MAX_PACKET_BYTES;
use fm_core::codec::{PullOutcome, SubmitStatus};
use fm_core::frame::{ChannelLayout, PcmLayout};
use fm_core::layout::{SampleId, SamplePacking};
use fm_core::packet::{PacketFlags, PacketHeader};
use fm_core::params::MediaParams;
use fm_core::provider::{CatalogBuilder, Direction, EncodeFactory, Factory, OpenConfig, Support};
use fm_core::registry::{Availability, Capability, MediaKind, Operation, Provider};
use fm_core::session::{CodecBackend, EncodeBackend};
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, TimeBase};

const CODEC: &str = "adpcm_ima_wav";
const LOOKAHEAD: usize = 16;
fn bad(s:&'static str)->MediaError { MediaError::new(ErrorKind::InvalidData,s) }
fn unsupported(s:&'static str)->MediaError { MediaError::new(ErrorKind::Unsupported,s) }
fn limit(s:&'static str)->MediaError { MediaError::new(ErrorKind::ResourceLimit,s) }

#[derive(Clone,Copy)]
struct Layout { channels:usize, frames:usize, encoded:usize }
impl Layout {
    fn new(samples:usize,channels:u16)->Result<Self> {
        if !(1..=2).contains(&channels) {return Err(unsupported("IMA encoder needs mono/stereo"));}
        if samples>MAX_PACKET_BYTES/2 {return Err(limit("IMA raw block exceeds 4096 bytes"));}
        let channels=usize::from(channels);
        if samples==0 || samples%channels!=0 {return Err(bad("incomplete IMA sample frame"));}
        let frames=samples/channels;
        if (frames-1)%8!=0 {return Err(bad("IMA WAV requires 1 + 8*n frames; no implicit padding"));}
        // samples <= MAX_PACKET_BYTES/2 and channels in 1..=2.
        let encoded=4*channels*(1+(frames-1)/8);
        if encoded>MAX_PACKET_BYTES {return Err(limit("IMA coded packet limit"));}
        Ok(Self{channels,frames,encoded})
    }
}

#[derive(Clone,Copy)]
struct State { predictor:i32, index:u8 }
impl State {
    fn quantize(&mut self, target:i16)->u8 {
        let target=i32::from(target);
        let step=STEP[usize::from(self.index)];
        let mut best=(i32::MAX,0u8,0i32);
        for m in 0..8u8 {
            let d=(step>>3) + if m&4!=0 {step}else{0}
                            + if m&2!=0 {step>>1}else{0}
                            + if m&1!=0 {step>>2}else{0};
            // Considering both signs matters at the saturation endpoints:
            // the opposite-direction candidate may clamp closer to the target.
            for (code,v) in [(m,self.predictor+d),(m|8,self.predictor-d)] {
                let pred=v.clamp(-32768,32767);
                let err=(pred-target).abs();
                if err<best.0 {best=(err,code,pred);}
            }
        }
        let (_,code,pred)=best;
        let m=code&7;
        self.predictor=pred;
        let adj=if m<4 {-1}else{2*i32::from(m-3)};
        self.index=(i32::from(self.index)+adj).clamp(0,88) as u8;
        code
    }
}

fn write_block(l:Layout, at:impl Fn(usize,usize)->i16, out:&mut[u8]) {
    for ch in 0..l.channels {
        let first=at(0,ch);
        let mut best_index=0;
        let mut best_cost=u64::MAX;
        for index in 0..=88u8 {
            let mut s=State{predictor:i32::from(first),index};
            let mut cost=0u64;
            for k in 1..=LOOKAHEAD.min(l.frames-1) {
                let v=at(k,ch);
                s.quantize(v);
                let error=i64::from(s.predictor-i32::from(v));
                cost+=(error*error) as u64;
            }
            if cost<best_cost {best_cost=cost;best_index=index;}
            if best_cost==0 {break;}
        }
        let h=4*ch;
        out[h..h+2].copy_from_slice(&first.to_le_bytes());
        out[h+2]=best_index;
        out[h+3]=0;
        let mut s=State{predictor:i32::from(first),index:best_index};
        for g in 0..(l.frames-1)/8 {
            let base=4*l.channels*(g+1)+4*ch;
            for j in 0..4 {
                let k=1+8*g+2*j;
                let lo=s.quantize(at(k,ch));
                let hi=s.quantize(at(k+1,ch));
                out[base+j]=lo|(hi<<4);
            }
        }
    }
}

/// Encode exactly one block of interleaved scalar i16 samples.
pub fn encode_block(input:&[i16],channels:u16)->Result<Vec<u8>> {
    let l=Layout::new(input.len(),channels)?;
    let mut out=Vec::new();
    out.try_reserve_exact(l.encoded).map_err(|_|limit("IMA block allocation"))?;
    out.resize(l.encoded,0);
    write_block(l,|f,ch|input[f*l.channels+ch],&mut out);
    Ok(out)
}

#[derive(Clone,Copy)]
struct Format { rate:u32, channels:u16, clock:TimeBase, fixed:Option<usize> }
impl Format {
    fn probe(cfg:&OpenConfig)->Option<Self> {
        let s=cfg.stream();
        if s.codec_name()!=CODEC || s.kind()!=MediaKind::Audio || cfg.direction()!=Direction::Encode
            || cfg.options().is_some() || cfg.threads()!=1 || s.codec_tag().is_some_and(|t|t!=0x11)
            || !s.metadata().is_empty() || !s.side_data().is_empty() {return None;}
        let p=s.params()?;
        let MediaParams::Audio(a)=&p.media else {return None};
        let rate=a.sample_rate_hz.filter(|r|(1..=384_000).contains(r))?;
        let channels=a.channels.filter(|n|(1..=2).contains(n))?;
        let clock=s.time_base()?;
        if clock!=TimeBase::new(1,rate).ok()? || a.sample_id!=Some(SampleId::S16Le)
            || a.packing!=Some(SamplePacking::Interleaved) || p.coding.profile.is_some()
            || p.coding.level.is_some() || p.coding.bitrate_bps.is_some() {return None;}
        let fixed=match s.extradata() {
            None=>None,
            Some(extra)=>{
                let n=usize::from(u16::from_le_bytes(extra.as_slice().try_into().ok()?));
                Layout::new(n.checked_mul(usize::from(channels))?,channels).ok()?;
                Some(n)
            }
        };
        Some(Self {rate,channels,clock,fixed})
    }

    fn encode(self,f:&Frame,budget:&MemoryBudget)->Result<Packet>{
        let Frame::Audio(a)=f else{return Err(unsupported("IMA encoder expects audio"));};
        let d=a.desc();
        let layout=if self.channels==1 {ChannelLayout::Mono}else{ChannelLayout::Stereo};
        if a.format()!=SampleId::S16Le || d.rate!=self.rate || d.channels.positions()!=layout.positions()
            || d.packing!=PcmLayout::Interleaved || !f.annotations().metadata().is_empty()
            || !f.annotations().side_data().is_empty() {return Err(unsupported("IMA frame format or annotations unsupported"));}
        let bytes=a.bytes();
        if bytes.len()%2!=0 {return Err(bad("IMA incomplete S16LE sample"));}
        let l=Layout::new(bytes.len()/2,self.channels)?;
        if l.frames!=d.samples_per_channel || self.fixed.is_some_and(|n|n!=l.frames) {
            return Err(bad("IMA frame count differs from selected block shape"));
        }
        let pts=f.pts().ok_or_else(||unsupported("IMA encoder needs explicit PTS"))?;
        let duration=f.duration().ok_or_else(||unsupported("IMA encoder needs explicit duration"))?;
        if pts.base()!=self.clock || duration.base()!=self.clock || duration.ticks()!=l.frames as i64 {
            return Err(bad("IMA encoder requires exact sample clock and duration"));
        }
        static ZERO:[u8;MAX_PACKET_BYTES]=[0;MAX_PACKET_BYTES];
        let mut data=SharedBytes::copy_from_slice(budget,&ZERO[..l.encoded])?;
        write_block(l,|k,ch|{
            let p=2*(k*l.channels+ch);
            i16::from_le_bytes([bytes[p],bytes[p+1]])
        },data.make_mut_in(budget)?);
        Packet::new(f.stream(),f.epoch(),data,PacketHeader {pts:Some(pts),dts:Some(pts),
            duration:Some(duration),position:None,flags:PacketFlags {key:true,..Default::default()}},
            Default::default())
    }
}

struct Native(MemoryBudget);
struct Session {format:Format,budget:MemoryBudget,pending:Option<Packet>,sealed:bool}
impl CodecBackend<Frame,Packet> for Session {
    fn submit(&mut self,frame:&Frame)->Result<SubmitStatus>{
        if self.sealed {return Err(MediaError::new(ErrorKind::InvalidState,"IMA encoder is draining"));}
        if self.pending.is_some() {return Ok(SubmitStatus::NeedOutput);}
        self.pending=Some(self.format.encode(frame,&self.budget)?);
        Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self)->Result<PullOutcome<Packet>> {
        Ok(match self.pending.take() {
            Some(p)=>PullOutcome::Item(p),None if self.sealed=>PullOutcome::Eof,None=>PullOutcome::NeedInput,
        })
    }
    fn finish(&mut self)->Result<()> {self.sealed=true;Ok(())}
    fn discard(&mut self,_:Epoch)->Result<()> {self.pending=None;self.sealed=false;Ok(())}
}
impl EncodeFactory for Native {
    fn probe(&self,cfg:&OpenConfig)->Result<Support>{
        Ok(if Format::probe(cfg).is_some(){Support::Supported}else{Support::Unsupported})
    }
    fn open(&self,cfg:&OpenConfig)->Result<Box<EncodeBackend>> {
        Ok(Box::new(Session {format:Format::probe(cfg).ok_or_else(||unsupported("IMA WAV encoder configuration"))?,
            budget:self.0.clone(),pending:None,sealed:false}))
    }
}

pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()> {
    b.register(Capability::new("native.adpcm_ima_wav.encode".into(),CODEC.into(),vec![],
        MediaKind::Audio,Operation::Encode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),
        0,Availability::DeclaredAvailable)?,Factory::Encode(Box::new(Native(budget.clone()))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_core::{StreamDesc,StreamId,Timestamp};
    use fm_core::codec::{Encoder,PushOutcome};
    use fm_core::frame::{AudioDesc,AudioFrame,FrameAnnotations};
    use fm_core::packet::{MetadataEntry,PacketAnnotations};
    use fm_core::params::{AudioParams,CodecParams};
    use fm_core::provider::{BackendPolicy,Instance};
    use fm_core::stream::StreamOptions;

    fn bytes(b:&[u8])->SharedBytes {SharedBytes::copy_from_slice(&MemoryBudget::new(b.len()),b).unwrap()}
    fn clock()->TimeBase {TimeBase::new(1,8_000).unwrap()}
    fn stamp(n:i64)->Timestamp {Timestamp::new(n,clock())}
    fn opts(ch:u16)->StreamOptions {
        StreamOptions {time_base:Some(clock()),codec_tag:Some(0x11),
            params:Some(CodecParams {media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(8_000),
            channels:Some(ch),sample_id:Some(SampleId::S16Le),packing:Some(SamplePacking::Interleaved)}),
            coding:Default::default()}),..Default::default()}
    }
    fn cfg(o:StreamOptions)->OpenConfig {
        OpenConfig::new(StreamDesc::new(StreamId(3),Epoch(1),MediaKind::Audio,CODEC,o).unwrap(),
            Direction::Encode,BackendPolicy::Exact(Provider::NativeRust),1).unwrap()
    }
    fn frame(epoch:u64,n:usize,pts:Option<Timestamp>,duration:Option<Timestamp>,tags:PacketAnnotations)->Frame {
        let d=AudioDesc{rate:8_000,channels:ChannelLayout::Mono,samples_per_channel:n,packing:PcmLayout::Interleaved};
        Frame::Audio(AudioFrame::with_typed_annotations(StreamId(3),Epoch(epoch),pts,d,SampleId::S16Le,
            bytes(&vec![0;n*2]),FrameAnnotations::new(duration,tags).unwrap()).unwrap())
    }

    #[test]
    fn exact_header_and_zero_error_constant_lanes() {
        for c in [1u16,2] {
            for n in [1usize,9,65] {
                let input=(0..n*usize::from(c)).map(|k|if k%usize::from(c)==0 {i16::MIN}else{i16::MAX}).collect::<Vec<_>>();
                let block=encode_block(&input,c).unwrap();
                assert_eq!(block.len(),4*usize::from(c)*(1+(n-1)/8));
                for (ch,header) in block[..4*usize::from(c)].chunks_exact(4).enumerate() {
                    assert_eq!(&header[..2],&input[ch].to_le_bytes());
                    assert_eq!(&header[2..],&[0,0]);
                }
                assert!(block[4*usize::from(c)..].iter().all(|&b|b==0));
                assert_eq!(crate::ima::decode_block(&block,c).unwrap(),input);
            }
        }
    }

    #[test]
    fn stereo_quantization_deterministic_with_measured_error_bounds(){
        let mut input=Vec::new();
        for n in 0..257i32 {
            // Different full-scale slopes, directions and periods on both channels.
            input.push((((n%64)-32).abs()*1400-22_400) as i16);
            input.push((15_000-((n%40)-20).abs()*1500) as i16);
        }
        let b=encode_block(&input,2).unwrap();
        assert_eq!(b,encode_block(&input,2).unwrap());
        let y=crate::ima::decode_block(&b,2).unwrap();
        assert_eq!(y.len(),input.len()); assert_eq!(&y[..2],&input[..2]);
        let errors=input.iter().zip(&y).map(|(&l,&r)|i64::from(l)-i64::from(r)).collect::<Vec<_>>();
        let sq:i64=errors.iter().map(|d|d*d).sum();
        assert!(sq>0 && sq<=i64::try_from(errors.len()).unwrap()*400*400);
        assert!(errors.iter().all(|v|v.abs()<1200));
        // WAV lane grouping: each mono encode independently matches stereo.
        for ch in [0,1] {
            let lane=input.iter().skip(ch).step_by(2).copied().collect::<Vec<_>>();
            let m=encode_block(&lane,1).unwrap();
            assert_eq!(m[..4],b[4*ch..4*(ch+1)]);
            for (g,w) in m[4..].chunks_exact(4).enumerate() {
                let k=8+8*g+4*ch; assert_eq!(w,&b[k..k+4]);
            }
        }
    }

    #[test]
    fn both_saturated_endpoints_are_valid_candidates_at_large_step() {
        for (target,code) in [(i16::MIN,8),(i16::MAX,0)] {
            let mut s=State{predictor:i32::from(target),index:88};
            assert_eq!(s.quantize(target),code);
            assert_eq!((s.predictor,s.index),(i32::from(target),87));
        }
    }

    #[test]
    fn rejects_partial_frames_groups_and_oversize_without_padding() {
        for c in [0,3] { assert_eq!(encode_block(&[0],c).unwrap_err().kind,ErrorKind::Unsupported); }
        for (c,n) in [(1,0),(1,8),(2,3),(2,16)] {
            assert_eq!(encode_block(&vec![0;n],c).unwrap_err().kind,ErrorKind::InvalidData);
        }
        assert!(encode_block(&vec![0;2041],1).is_ok());
        assert_eq!(encode_block(&vec![0;2049],1).unwrap_err().kind,ErrorKind::ResourceLimit);
    }

    #[test]
    fn real_registry_one_slot_budget_timing_drain_and_new_epoch(){
        let budget=MemoryBudget::new(8);
        let mut builder=CatalogBuilder::new(); register(&mut builder,&budget).unwrap();
        let cat=builder.freeze();
        let s=cfg(StreamOptions {extradata:Some(bytes(&9u16.to_le_bytes())),..opts(1)});
        let Instance::Encode(mut enc)=cat.select(&s).unwrap().open().unwrap().instance else {panic!()};
        let f=|e| frame(e,9,Some(stamp(-8)),Some(stamp(9)),Default::default());
        assert!(matches!(enc.push(f(1)),Ok(PushOutcome::Accepted)));
        assert_eq!(budget.used(),8);
        let Ok(PushOutcome::NeedOutput(untouched))=enc.push(f(1)) else {panic!()};
        assert_eq!(untouched.pts(),Some(stamp(-8)));
        let PullOutcome::Item(p)=enc.pull().unwrap() else {panic!()};
        enc.finish().unwrap();
        assert_eq!((p.stream(),p.epoch(),p.pts(),p.dts(),p.duration()),(StreamId(3),Epoch(1),Some(stamp(-8)),Some(stamp(-8)),Some(stamp(9))));
        assert!(p.flags().key); assert_eq!(p.payload().len(),8);
        assert_eq!(crate::ima::decode_block(p.payload().as_slice(),1).unwrap(),vec![0;9]);
        assert!(matches!(enc.pull().unwrap(),PullOutcome::Eof));
        enc.reset(Epoch(2)).unwrap();
        assert_eq!(enc.push(f(2)).unwrap_err().error.kind,ErrorKind::ResourceLimit);
        drop(p);assert_eq!(budget.used(),0);
        enc.reset(Epoch(3)).unwrap();
        assert!(matches!(enc.push(f(3)),Ok(PushOutcome::Accepted)));
        assert_eq!(budget.used(),8);
        enc.reset(Epoch(4)).unwrap(); assert_eq!(budget.used(),0);
    }

    #[test]
    fn no_implicit_timing_extradata_metadata_or_tail_truncation() {
        for extra in [&[0][..],&[8,0][..],&[0xff,0xff][..]] {
            assert!(Format::probe(&cfg(StreamOptions{extradata:Some(bytes(extra)),..opts(1)})).is_none());
        }
        assert!(Format::probe(&cfg(StreamOptions{codec_tag:Some(3),..opts(1)})).is_none());
        let f=Format::probe(&cfg(StreamOptions{extradata:Some(bytes(&[9,0])),..opts(1)})).unwrap();
        let budget=MemoryBudget::new(8);
        for (n,pts,dur) in [(1,Some(stamp(1)),Some(stamp(1))), (9,None,Some(stamp(9))), (9,Some(stamp(-1)),None),
            (9,Some(stamp(-1)),Some(stamp(8))), (9,Some(Timestamp::new(0,TimeBase::new(1,4_000).unwrap())),Some(stamp(9)))] {
            assert!(f.encode(&frame(1,n,pts,dur,Default::default()),&budget).is_err());
        }
        let mut tags=PacketAnnotations::default();
        tags.push_tag(MetadataEntry{namespace:*b"test",key:bytes(b"x"),value:bytes(b"y")}).unwrap();
        assert_eq!(f.encode(&frame(1,9,Some(stamp(0)),Some(stamp(9)),tags),&budget).unwrap_err().kind,ErrorKind::Unsupported);
        assert_eq!(budget.used(),0);
    }
}
