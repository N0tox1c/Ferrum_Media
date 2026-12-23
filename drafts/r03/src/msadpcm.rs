//! Native Microsoft ADPCM WAV blocks, WAVE_FORMAT_ADPCM (0x0002), 4 bits,
//! the seven standard predictors, mono/stereo. No channel padding, trimming,
//! or custom tables. Header sample2 is chronological sample zero. This codec
//! is lossy and has no built-in checksum; neither byte parity with another
//! encoder nor detection of arbitrary payload corruption is implied.
//! Format reference: Microsoft, Multimedia Data Standards Update (1994),
//! "Microsoft ADPCM", pp. 22–26.
use fm_core::codec::{PullOutcome,SubmitStatus};
use fm_core::frame::{AudioDesc,AudioFrame,ChannelLayout,FrameAnnotations,PcmLayout};
use fm_core::layout::{SampleId,SamplePacking};
use fm_core::packet::{PacketHeader,PacketFlags};
use fm_core::params::MediaParams;
use fm_core::provider::{CatalogBuilder,DecodeFactory,Direction,EncodeFactory,Factory,OpenConfig,Support};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,DecodeBackend,EncodeBackend};
use fm_core::{Epoch,ErrorKind,Frame,MediaError,MemoryBudget,Packet,Result,SharedBytes,TimeBase,Timestamp};

const CODEC:&str="adpcm_ms";
const MAX_CODED:usize=crate::MAX_PACKET_BYTES;
const MAX_PCM:usize=16*1024;
static ZERO:[u8;MAX_PCM]=[0;MAX_PCM];
const COEFF:[(i16,i16);7]=[(256,0),(512,-256),(0,0),(192,64),(240,0),(460,-208),(392,-232)];
const ADAPT:[i64;16]=[230,230,230,230,307,409,512,614,768,614,512,409,307,230,230,230];
fn bad(m:&'static str)->MediaError {MediaError::new(ErrorKind::InvalidData,m)}
fn unsupported(m:&'static str)->MediaError {MediaError::new(ErrorKind::Unsupported,m)}
fn limit(m:&'static str)->MediaError {MediaError::new(ErrorKind::ResourceLimit,m)}
fn channels(c:u16)->Result<usize>{if c==1||c==2 {Ok(usize::from(c))}else{Err(unsupported("MS ADPCM supports mono/stereo"))}}
fn s16(b:&[u8],off:usize)->i16{i16::from_le_bytes([b[off],b[off+1]])}
#[derive(Clone,Copy)]
struct Shape {ch:usize,frames:usize,coded:usize}
impl Shape {
    fn coded(n:usize,c:u16)->Result<Self>{
        let ch=channels(c)?;
        if n>MAX_CODED {return Err(limit("MS ADPCM exceeds coded block limit"));}
        let data=n.checked_sub(7*ch).ok_or_else(||bad("short MS ADPCM channel headers"))?;
        let frames=2+2*data/ch;
        if frames*ch*2>MAX_PCM {return Err(limit("MS ADPCM decoded payload limit"));}
        Ok(Self{ch,frames,coded:n})
    }
    fn pcm(n:usize,c:u16)->Result<Self>{
        let ch=channels(c)?;
        if n>MAX_PCM/2{return Err(limit("MS ADPCM PCM payload limit"));}
        if n%ch!=0 || n<2*ch{return Err(bad("MS ADPCM requires two complete initial sample frames"));}
        let codes=n-2*ch;
        if codes%2!=0{return Err(bad("MS ADPCM would require an unrequested padding nibble"));}
        Self::coded(7*ch+codes/2,c)
    }
    fn samples(self)->usize{self.ch*self.frames}
}
#[derive(Clone,Copy)]
struct State {predictor:usize,delta:i64,last:i16,older:i16}
impl State {
    fn prediction(self)->i64 {
        let (a,b)=COEFF[self.predictor];
        // The signed 8.8 predictor divides toward zero, not arithmetic shift.
        (i64::from(a)*i64::from(self.last)+i64::from(b)*i64::from(self.older))/256
    }
    fn reconstructed(self,n:u8)->i16{
        let error=if n<8{i64::from(n)}else{i64::from(n)-16};
        (self.prediction()+error*self.delta).clamp(i64::from(i16::MIN),i64::from(i16::MAX)) as i16
    }
    fn advance(&mut self,code:u8)->Result<i16>{
        let sample=self.reconstructed(code);
        // Bound the *next* step so even multiplication by the largest
        // adaptation factor (768) fits signed 32-bit arithmetic. Clamping
        // only the reconstructed PCM is insufficient: this state can remain
        // audible many nibbles after a long overload.
        const MAX_STEP:i64=i32::MAX as i64/768;
        self.delta=(self.delta*ADAPT[usize::from(code)]/256).clamp(16,MAX_STEP);
        self.older=self.last; self.last=sample; Ok(sample)
    }
    fn quantize(&mut self,target:i16)->Result<u8>{
        let mut best=(i64::MAX,9u8,0u8);
        for n in 0..16 {
            let d=i64::from(self.reconstructed(n))-i64::from(target);
            let cost=d*d;
            let rank=(cost,if n<8 {n} else {16-n},n);
            if rank<best {best=rank;}
        }
        self.advance(best.2)?;Ok(best.2)
    }
}
const INIT:State=State{predictor:0,delta:16,last:0,older:0};

fn dec_into(input:&[u8],s:Shape,mut emit:impl FnMut(i16))->Result<()>{
    let mut states=[INIT;2];
    for (i,p) in states[..s.ch].iter_mut().enumerate(){
        let pred=usize::from(input[i]); let delta=s16(input,s.ch+2*i);
        if pred>=COEFF.len(){return Err(bad("unknown MS ADPCM predictor index"));}
        // This profile rejects negative initial steps. The first nibble uses
        // the block's stated nonnegative step, even below 16; the minimum
        // applies to subsequent adaptation.
        if delta<0{return Err(unsupported("MS ADPCM negative initial step"));}
        *p=State{predictor:pred,delta:i64::from(delta),last:s16(input,3*s.ch+2*i),older:s16(input,5*s.ch+2*i)};
    }
    for p in &states[..s.ch]{emit(p.older);}
    for p in &states[..s.ch]{emit(p.last);}
    for &byte in &input[7*s.ch..]{
        emit(states[0].advance(byte>>4)?);
        emit(states[s.ch-1].advance(byte&15)?);
    }
    Ok(())
}
pub fn decode_block(input:&[u8],channels:u16)->Result<Vec<i16>>{
    let s=Shape::coded(input.len(),channels)?;
    let mut out=Vec::new();out.try_reserve_exact(s.samples()).map_err(|_|limit("MS ADPCM PCM allocation"))?;
    dec_into(input,s,|sample|out.push(sample))?;Ok(out)
}

fn select(s:Shape,ch:usize,at:&impl Fn(usize,usize)->i16)->Result<State>{
    let older=at(0,ch);let last=at(1,ch);let end=s.frames.min(26);
    let mut best=(u64::MAX,State{older,last,..INIT});
    for predictor in 0..COEFF.len(){
        let baseline=State{predictor,last,older,..INIT};
        let mut history=baseline;let mut total=0i64;let mut peak=0i64;let mut first=0i64;
        for i in 2..end {
            let target=at(i,ch);
            let e=(i64::from(target)-history.prediction()).abs();
            if i==2{first=e;}
            total+=e;peak=peak.max(e);history.older=history.last;history.last=target;
        }
        for d in [16,first/4,total/((end-2).max(1) as i64*4),peak/7]{
            let init=State{delta:d.clamp(16,i64::from(i16::MAX)),..baseline};
            let mut probe=init;let mut cost=0u64;
            for i in 2..end{
                let target=at(i,ch);probe.quantize(target)?;
                let error=i64::from(probe.last)-i64::from(target);
                cost+=(error*error) as u64;
            }
            if cost<best.0{best=(cost,init);}
            if best.0==0{return Ok(best.1);}
        }
    }
    Ok(best.1)
}
fn enc_into(s:Shape,at:impl Fn(usize,usize)->i16,out:&mut[u8])->Result<()>{
    let mut states=[INIT;2];
    for (i,chan) in states[..s.ch].iter_mut().enumerate(){
        let p=select(s,i,&at)?;
        out[i]=p.predictor as u8;
        for (off,v) in [(s.ch,p.delta as i16),(3*s.ch,p.last),(5*s.ch,p.older)]{
            out[off+2*i..off+2*i+2].copy_from_slice(&v.to_le_bytes());
        }
        *chan=p;
    }
    for (j,byte) in out[7*s.ch..].iter_mut().enumerate(){
        let scalar=2*s.ch+2*j;
        let hi=states[0].quantize(at(scalar/s.ch,0))?;
        let lo=states[s.ch-1].quantize(at((scalar+1)/s.ch,s.ch-1))?;
        *byte=(hi<<4)|lo;
    }
    Ok(())
}
pub fn encode_block(input:&[i16],channels:u16)->Result<Vec<u8>>{
    let s=Shape::pcm(input.len(),channels)?;
    let mut out=Vec::new();out.try_reserve_exact(s.coded).map_err(|_|limit("MS ADPCM coded allocation"))?;
    out.resize(s.coded,0);
    enc_into(s,|frame,ch|input[frame*s.ch+ch],&mut out)?;
    Ok(out)
}

#[derive(Clone,Copy)]
struct Format{rate:u32,channels:u16,clock:TimeBase,fixed:Option<usize>}
impl Format{
    fn probe(cfg:&OpenConfig,d:Direction)->Option<Self>{
        let s=cfg.stream();
        if s.kind()!=MediaKind::Audio||s.codec_name()!=CODEC||cfg.direction()!=d||cfg.options().is_some()||cfg.threads()!=1
            ||s.codec_tag().is_some_and(|t|t!=2)||!s.metadata().is_empty()||!s.side_data().is_empty(){return None;}
        let p=s.params()?;let MediaParams::Audio(a)=&p.media else{return None};
        let rate=a.sample_rate_hz.filter(|r|(1..=384_000).contains(r))?;
        let channels=a.channels.filter(|c|*c==1||*c==2)?;
        let clock=s.time_base()?;
        if clock!=TimeBase::new(1,rate).ok()?||a.sample_id!=Some(SampleId::S16Le)
            ||a.packing!=Some(SamplePacking::Interleaved)||p.coding.profile.is_some()||p.coding.level.is_some(){return None;}
        let fixed=match s.extradata(){
            None=>None,
            Some(extra)=>{
                let x=extra.as_slice();
                if x.len()!=32||u16::from_le_bytes([x[2],x[3]])!=7{return None;}
                if COEFF.iter().enumerate().any(|(i,&pair)|pair!=(s16(x,4+i*4),s16(x,6+i*4))){return None;}
                let n=usize::from(u16::from_le_bytes([x[0],x[1]]));
                Shape::pcm(n.checked_mul(usize::from(channels))?,channels).ok()?;
                Some(n)
            }
        };
        // This narrow factory does not negotiate a requested bitrate.
        if p.coding.bitrate_bps.is_some(){return None;}
        Some(Self{rate,channels,clock,fixed})
    }
    fn layout(self)->ChannelLayout{if self.channels==1{ChannelLayout::Mono}else{ChannelLayout::Stereo}}
    fn timing(self,p:Option<Timestamp>,d:Option<Timestamp>,n:usize)->Result<(Timestamp,Timestamp)>{
        let p=p.ok_or_else(||unsupported("MS ADPCM requires explicit PTS"))?;
        let d=d.ok_or_else(||unsupported("MS ADPCM requires explicit duration"))?;
        if p.base()!=self.clock||d.base()!=self.clock||d.ticks()!=n as i64||self.fixed.is_some_and(|v|v!=n){
            return Err(bad("MS ADPCM timing or fixed block size mismatch"));
        }
        Ok((p,d))
    }
    fn decode(self,p:&Packet,budget:&MemoryBudget)->Result<Frame>{
        if p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty(){
            return Err(unsupported("MS ADPCM cannot project marked/annotated packet"));}
        let s=Shape::coded(p.payload().len(),self.channels)?;
        let (pts,dur)=self.timing(p.pts(),p.duration(),s.frames)?;
        if p.dts().is_some_and(|v|v!=pts){return Err(unsupported("MS ADPCM requires equal PTS and DTS"));}
        let mut data=SharedBytes::copy_from_slice(budget,&ZERO[..s.samples()*2])?;
        let dst=data.make_mut_in(budget)?;let mut i=0;
        dec_into(p.payload().as_slice(),s,|v|{dst[i..i+2].copy_from_slice(&v.to_le_bytes());i+=2;})?;
        let desc=AudioDesc{rate:self.rate,channels:self.layout(),samples_per_channel:s.frames,packing:PcmLayout::Interleaved};
        Ok(Frame::Audio(AudioFrame::with_typed_annotations(p.stream(),p.epoch(),Some(pts),desc,SampleId::S16Le,data,
            FrameAnnotations::new(Some(dur),Default::default())?)?))
    }
    fn encode(self,f:&Frame,budget:&MemoryBudget)->Result<Packet>{
        let Frame::Audio(a)=f else{return Err(unsupported("MS ADPCM accepts only audio frames"));};
        let d=a.desc();
        if a.format()!=SampleId::S16Le||d.rate!=self.rate||d.channels.positions()!=self.layout().positions()
            ||d.packing!=PcmLayout::Interleaved||!f.annotations().metadata().is_empty()||!f.annotations().side_data().is_empty(){
            return Err(unsupported("MS ADPCM incompatible PCM frame/annotations"));}
        let src=a.bytes();let s=Shape::pcm(src.len()/2,self.channels)?;
        if src.len()!=s.samples()*2||d.samples_per_channel!=s.frames{return Err(bad("MS ADPCM frame shape mismatch"));}
        let (pts,dur)=self.timing(f.pts(),f.duration(),s.frames)?;
        let mut data=SharedBytes::copy_from_slice(budget,&ZERO[..s.coded])?;
        enc_into(s,|f,ch|s16(src,2*(f*s.ch+ch)),data.make_mut_in(budget)?)?;
        Packet::new(f.stream(),f.epoch(),data,PacketHeader{pts:Some(pts),dts:Some(pts),duration:Some(dur),
            position:None,flags:PacketFlags{key:true,..Default::default()}},Default::default())
    }
}
struct Slot<O,F>{out:Option<O>,end:bool,f:F}
impl<I,O,F:Fn(&I)->Result<O>> CodecBackend<I,O> for Slot<O,F>{
    fn submit(&mut self,input:&I)->Result<SubmitStatus>{
        if self.end{return Err(MediaError::new(ErrorKind::InvalidState,"MS ADPCM session is sealed"));}
        if self.out.is_some(){return Ok(SubmitStatus::NeedOutput);}
        self.out=Some((self.f)(input)?);Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self)->Result<PullOutcome<O>>{Ok(match self.out.take(){Some(x)=>PullOutcome::Item(x),None if self.end=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
    fn finish(&mut self)->Result<()>{self.end=true;Ok(())}
    fn discard(&mut self,_:Epoch)->Result<()>{self.end=false;self.out=None;Ok(())}
}
#[derive(Clone)]
struct Native(MemoryBudget);
macro_rules! factory{
    ($factory:ident,$backend:ident,$input:ty,$d:ident,$map:ident)=>{
        impl $factory for Native {
            fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if Format::probe(c,Direction::$d).is_some(){Support::Supported}else{Support::Unsupported})}
            fn open(&self,c:&OpenConfig)->Result<Box<$backend>>{
                let fmt=Format::probe(c,Direction::$d).ok_or_else(||unsupported("unsupported MS ADPCM configuration"))?;
                let budget=self.0.clone();Ok(Box::new(Slot{out:None,end:false,f:move|i:&$input|fmt.$map(i,&budget)}))
            }
        }
    }
}
factory!(DecodeFactory,DecodeBackend,Packet,Decode,decode);
factory!(EncodeFactory,EncodeBackend,Frame,Encode,encode);
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
    let f=Native(budget.clone());
    for (name,op,factory) in [("native.adpcm_ms.decode",Operation::Decode,Factory::Decode(Box::new(f.clone()))),
        ("native.adpcm_ms.encode",Operation::Encode,Factory::Encode(Box::new(f)))]{
        b.register(Capability::new(name.into(),CODEC.into(),vec![],MediaKind::Audio,op,Provider::NativeRust,
            env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,factory)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests{
    use super::*;
    use fm_core::{StreamDesc,StreamId,codec::{Decoder,Encoder,PushOutcome},params::{AudioParams,CodecParams},
        provider::{BackendPolicy,Instance},stream::StreamOptions};
    fn bytes(b:&[u8])->SharedBytes{SharedBytes::copy_from_slice(&MemoryBudget::new(b.len()),b).unwrap()}
    fn clock()->TimeBase{TimeBase::new(1,8000).unwrap()}
    fn cfg(d:Direction,extra:Option<SharedBytes>)->OpenConfig{
        OpenConfig::new(StreamDesc::new(StreamId(7),Epoch(1),MediaKind::Audio,CODEC,StreamOptions {time_base:Some(clock()),codec_tag:Some(2),
            extradata:extra,params:Some(CodecParams {media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(8000),channels:Some(1),
                sample_id:Some(SampleId::S16Le),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),..Default::default()}).unwrap(),
            d,BackendPolicy::Exact(Provider::NativeRust),1).unwrap()
    }
    fn extra(n:u16)->Vec<u8>{
        let mut v=n.to_le_bytes().to_vec();v.extend_from_slice(&7u16.to_le_bytes());
        for (x,y) in COEFF {v.extend_from_slice(&x.to_le_bytes());v.extend_from_slice(&y.to_le_bytes());}v
    }
    #[test]
    fn golden_seed_chronology_negative_division_and_nibble_order(){
        // Predictor 3: (-1*192 + 0*64)/256 truncates to 0.
        assert_eq!(decode_block(&[3,16,0,255,255,0,0,0x1f],1).unwrap(),[0,-1,16,-5]);
        // Signed sample near each clamp bound, positive/negative adaptation.
        assert_eq!(decode_block(&[0,0xff,0x7f,0xfe,0x7f,0,0,0x78],1).unwrap(),[0,32766,i16::MAX,i16::MIN]);
    }
    #[test]
    fn stereo_header_fields_and_high_left_low_right(){
        let b=[0,2,16,0,32,0,100,0, 0x9c,0xff,1,0, 0xff,0xff,0x2f,0x13];
        assert_eq!(decode_block(&b,2).unwrap(),[1,-1,100,-100,132,-32,148,84]);
        let literal=[1,-1,100,-100];
        let header=encode_block(&literal,2).unwrap();
        assert_eq!(header.len(),14);assert_eq!(decode_block(&header,2).unwrap(),literal);
    }
    #[test]
    fn reject_invalid_shape_signed_step_predictor_and_dynamic_range(){
        for c in [0,3]{assert!(decode_block(&[0;14],c).is_err());}
        assert!(decode_block(&[0;6],1).is_err());assert!(decode_block(&[0;13],2).is_err());
        assert_eq!(decode_block(&[7,16,0,0,0,0,0],1).unwrap_err().kind,ErrorKind::InvalidData);
        assert_eq!(decode_block(&[1,0,128,0,0,0,0],1).unwrap_err().kind,ErrorKind::Unsupported);
        let mut high=vec![0,255,127,0,0,0,0];high.extend_from_slice(&[0x88;32]);
        assert!(decode_block(&high,1).unwrap()[2..].iter().all(|&v|v==i16::MIN));
        assert!(encode_block(&[1,2,3],1).is_err());assert!(encode_block(&[1,2,3],2).is_err());
        assert!(decode_block(&vec![0;4097],2).is_err());
        assert!(encode_block(&vec![0;8192],1).is_err()); // PCM fits 16 KiB, coded data too large
    }
    #[test]
    fn step_ceiling_is_observable_after_overload_and_quiet_tail(){
        let mut codes=vec![8;5];codes.extend_from_slice(&[0;80]);
        for _ in 0..20 {codes.extend_from_slice(&[1,15]);} codes.push(0);
        let mut block=vec![0,255,127,0x20,3,0x0c,0xfe]; // last=800, older=-500
        block.extend(codes.chunks_exact(2).map(|p|p[0]<<4|p[1]));
        let pcm=decode_block(&block,1).unwrap();
        assert_eq!(&pcm[..2], &[-500,800]);
        assert!(pcm[2..87].iter().all(|&s|s==i16::MIN));
        assert_eq!(pcm[87],-32241); // uncapped widened arithmetic gives -31259
        let mut st=State {delta:32_767,..INIT};
        for _ in 0..5 {st.advance(8).unwrap();}
        assert_eq!(st.delta,2_796_202);
        st.advance(0).unwrap();
        assert_eq!(st.delta,2_512_212);
    }
    #[test]
    fn raw_deterministic_exact_seeds_boundaries_and_useful_approximation(){
        for ch in [1_u16,2]{
            let frames=2+2*(MAX_CODED-7*usize::from(ch))/usize::from(ch);
            let mut input=vec![];
            for i in 0..frames {for c in 0..ch {input.push(((i as i32*17+997*i32::from(c))%10_000-5000) as i16);}}
            let out=encode_block(&input,ch).unwrap();assert_eq!(out.len(),MAX_CODED);
            assert_eq!(encode_block(&input,ch).unwrap(),out);
            let pcm=decode_block(&out,ch).unwrap();assert_eq!(pcm.len(),input.len());
            assert_eq!(&pcm[..usize::from(ch)*2],&input[..usize::from(ch)*2]);
            let error:i64=pcm.iter().zip(&input).map(|(&a,&b)|(i64::from(a)-i64::from(b)).abs()).sum();
            assert!(error<100*pcm.len() as i64); // fixture-specific; no general quality claim
            let extremes:Vec<_>=(0..1000).map(|i|if i%3==0{i16::MIN}else{i16::MAX}).collect();
            assert!(encode_block(&extremes,ch).is_ok());
        }
    }
    #[test]
    fn factory_checks_standard_coefficients_clock_count_and_exact_payload_budget(){
        let budget=MemoryBudget::new(8);let mut b=CatalogBuilder::new();register(&mut b,&budget).unwrap();let cat=b.freeze();
        let mut custom=extra(4);custom[4]^=1;
        for d in [Direction::Decode,Direction::Encode] {
            for x in [vec![4,0],custom.clone(),extra(3)] {assert!(cat.select(&cfg(d,Some(bytes(&x)))).is_err());}
        }
        let conf=cfg(Direction::Decode,Some(bytes(&extra(4))));
        let Instance::Decode(mut dec)=cat.select(&conf).unwrap().open().unwrap().instance else{panic!()};
        let base=clock();let stamp=|n|Some(Timestamp::new(n,base));
        let packet=|epoch,ns|Packet::new(StreamId(7),Epoch(epoch),bytes(&[3,16,0,255,255,0,0,0x1f]),
            PacketHeader{pts:stamp(-10),duration:stamp(ns),..Default::default()},Default::default()).unwrap();
        assert!(matches!(dec.push(packet(1,4)),Ok(PushOutcome::Accepted)));
        assert_eq!(budget.used(),8);
        let Ok(PushOutcome::NeedOutput(waiting))=dec.push(packet(1,4)) else{panic!()};
        let PullOutcome::Item(frame)=dec.pull().unwrap() else{panic!()};
        assert_eq!((frame.pts(),frame.duration()),(stamp(-10),stamp(4)));
        assert_eq!(dec.push(waiting).unwrap_err().error.kind,ErrorKind::ResourceLimit);
        let conf=cfg(Direction::Encode,Some(bytes(&extra(4))));
        let Instance::Encode(mut enc)=cat.select(&conf).unwrap().open().unwrap().instance else{panic!()};
        // A separate output charge cannot evict this live frame.
        let e=enc.push(frame).unwrap_err();assert_eq!(e.error.kind,ErrorKind::ResourceLimit);drop(e);
        dec.reset(Epoch(2)).unwrap();assert_eq!(budget.used(),0);
        assert_eq!(dec.push(packet(2,3)).unwrap_err().error.kind,ErrorKind::InvalidData);
    }
}
