//! TTA1 packet profile: unencrypted, signed PCM16 mono or stereo, exactly one
//! independently reset audio frame and its little-endian IEEE CRC32. Not a
//! file muxer, seek-table reader, TTA2 implementation, or encrypted profile.
//! Frame duration is supplied by the caller, not encoded as a packet field.
//! A short block is allowed as a single terminal block; without a stream
//! header, file-level sequencing/finality cannot be verified by this API.
use fm_core::codec::{PullOutcome,SubmitStatus};
use fm_core::frame::{AudioDesc,AudioFrame,ChannelLayout,FrameAnnotations,PcmLayout};
use fm_core::layout::{SampleId,SamplePacking};
use fm_core::packet::{PacketHeader,PacketFlags};
use fm_core::params::MediaParams;
use fm_core::provider::{CatalogBuilder,DecodeFactory,Direction,EncodeFactory,Factory,OpenConfig,Support};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,DecodeBackend,EncodeBackend};
use fm_core::{Epoch,ErrorKind,Frame,MediaError,MemoryBudget,Packet,Result,SharedBytes,TimeBase,Timestamp};

pub const MAX_FRAMES:usize=65_536;
pub const MAX_CODED_BYTES:usize=512*1024;
const MAX_BODY:usize=MAX_CODED_BYTES-4;
static ZERO_PCM:[u8;MAX_FRAMES*2*2]=[0;MAX_FRAMES*2*2];
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn cap(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn unsup(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn shape(frames:usize,c:u16)->Result<usize>{
    if c!=1&&c!=2{return Err(unsup("TTA1 requires mono/stereo"));}
    if frames==0{return Err(bad("TTA1 empty packet duration"));}
    if frames>MAX_FRAMES{return Err(cap("TTA1 frame count exceeds draft limit"));}
    Ok(frames*usize::from(c))
}
const fn crc_table()->[u32;256]{
    let mut t=[0;256];let mut i=0;
    while i<256 {let mut r=i as u32;let mut j=0;while j<8{r=(r>>1)^if r&1!=0{0xedb88320}else{0};j+=1;}t[i]=r;i+=1;}t
}
const CRC:[u32;256]=crc_table();
fn crc(data:&[u8])->u32{
    !data.iter().fold(!0u32,|r,&v|(r>>8)^CRC[usize::from((r as u8)^v)])
}
struct Reader<'a>{data:&'a[u8],pos:usize}
impl Reader<'_>{
    fn bits(&mut self,n:u8)->Result<u32>{
        if self.pos+n as usize>self.data.len()*8{return Err(bad("truncated TTA Rice remainder"));}
        let mut out=0u32;let mut taken=0;
        while taken<n{
            let offset=(self.pos%8) as u8;let w=(8-offset).min(n-taken);
            let mask=((1u16<<w)-1) as u8;
            out|=u32::from((self.data[self.pos/8]>>offset)&mask)<<taken;
            self.pos+=usize::from(w);taken+=w;
        }
        Ok(out)
    }
    fn unary(&mut self)->Result<u32>{
        let mut n=0u32;
        loop{
            let &b=self.data.get(self.pos/8).ok_or_else(||bad("unterminated TTA unary code"))?;
            let at=self.pos%8;let k=(b>>at).trailing_ones() as usize;
            self.pos+=k;n+=k as u32; // entire input is <=512 KiB
            if k<8-at{self.pos+=1;return Ok(n);}
        }
    }
    fn finish(&mut self)->Result<()>{
        let pad=((8-self.pos%8)%8) as u8;
        if self.bits(pad)?!=0||self.pos!=self.data.len()*8{return Err(bad("nonzero TTA padding or trailing payload"));}
        Ok(())
    }
}
#[derive(Default)]
struct Writer{data:Vec<u8>,pos:usize}
impl Writer{
    fn ensure(&mut self,n:usize)->Result<()>{
        let end=self.pos.checked_add(n).filter(|v|*v<=MAX_BODY*8).ok_or_else(||cap("TTA frame exceeds coded cap"))?;
        let bytes=end.div_ceil(8);
        if bytes>self.data.capacity(){
            // Amortize growth without preallocating an untrusted quotient.
            let goal=bytes.max(self.data.capacity().saturating_mul(2)).max(32).min(MAX_BODY);
            self.data.try_reserve_exact(goal-self.data.len()).map_err(|_|cap("TTA coded allocation"))?;
        }
        if self.data.len()<bytes{self.data.resize(bytes,0);}
        Ok(())
    }
    fn bits(&mut self,n:u8,mut v:u32)->Result<()>{
        self.ensure(usize::from(n))?;let mut left=n;
        while left!=0{
            let at=(self.pos%8) as u8;let w=(8-at).min(left);
            self.data[self.pos/8]|=((v as u8)&((1u16<<w)-1) as u8)<<at;
            self.pos+=usize::from(w);v>>=w;left-=w;
        }
        Ok(())
    }
    fn unary(&mut self,n:u32)->Result<()>{
        let mut left=usize::try_from(n).map_err(|_|cap("TTA unary limit"))?;
        self.ensure(left.checked_add(1).ok_or_else(||cap("TTA unary limit"))?)?;
        while left!=0{
            let at=self.pos%8;let w=(8-at).min(left);
            self.data[self.pos/8]|=(((1u16<<w)-1) as u8)<<at;
            self.pos+=w;left-=w;
        }
        self.pos+=1;Ok(()) // implicit zero terminator
    }
    fn finish(mut self)->Result<Vec<u8>>{
        let checksum=crc(&self.data).to_le_bytes();
        self.data.try_reserve_exact(4).map_err(|_|cap("TTA footer allocation"))?;
        self.data.extend_from_slice(&checksum);Ok(self.data)
    }
}
#[derive(Clone,Copy)]
struct Rice{k:[u8;2],sum:[u32;2]}
impl Rice{
    fn new()->Self{Self{k:[10;2],sum:[16384;2]}}
    fn update(&mut self,t:usize,x:u32)->Result<()>{
        let s=self.sum[t];let s=(s-(s>>4)).checked_add(x).ok_or_else(||unsup("TTA Rice accumulator exceeds profile domain"))?;
        self.sum[t]=s;let k=self.k[t];
        if k>0&&u64::from(s)<(16u64<<k){self.k[t]-=1;}
        else if u64::from(s)>(32u64<<k){self.k[t]+=1;}
        Ok(())
    }
    fn get(&mut self,r:&mut Reader<'_>)->Result<i32>{
        let u=r.unary()?;let k0=self.k[0];
        let value=if u==0{r.bits(k0)?}else{
            let k=self.k[1];let reduced=(u64::from(u-1)<<k)|u64::from(r.bits(k)?);
            let reduced=u32::try_from(reduced).map_err(|_|bad("TTA Rice value overflow"))?;
            self.update(1,reduced)?;
            reduced.checked_add(1u32<<k0).ok_or_else(||bad("TTA Rice value overflow"))?
        };
        self.update(0,value)?;
        let signed=if value&1!=0 {i64::from(value/2)+1} else {-i64::from(value/2)};
        i32::try_from(signed).map_err(|_|bad("TTA residual exceeds signed range"))
    }
    fn put(&mut self,w:&mut Writer,x:i32)->Result<()>{
        let v=if x>0 {2*i64::from(x)-1} else {-2*i64::from(x)};
        let v=u32::try_from(v).map_err(|_|unsup("TTA signed residual exceeds coded domain"))?;
        let k0=self.k[0];
        if let Some(y)=v.checked_sub(1u32<<k0){
            let k=self.k[1];let u=(y>>k).checked_add(1).ok_or_else(||cap("TTA unary count overflow"))?;
            w.unary(u)?;w.bits(k,y)?;self.update(1,y)?;
        } else {w.unary(0)?;w.bits(k0,v)?;}
        self.update(0,v)
    }
}

/// Adaptive 8-tap predictor. The delay vector combines delayed samples and
/// first/second/third differences; error sign *on the previous step* drives
/// the coefficient adjustment. Accumulation is a modulo-32-bit dot product.
#[derive(Clone,Copy,Default)]
struct Filter{coef:[i32;8],delay:[i32;8],adjust:[i32;8],previous_error:i32}
impl Filter{
    fn prediction(&mut self)->i32{
        let direction=self.previous_error.signum();
        let mut total=256i32;
        for i in 0..8{
            self.coef[i]=self.coef[i].wrapping_add(self.adjust[i]*direction);
            total=total.wrapping_add(self.coef[i].wrapping_mul(self.delay[i]));
        }
        total>>9
    }
    fn remember(&mut self,x:i32,error:i32){
        self.previous_error=error;
        self.adjust.copy_within(1..5,0);
        let h=self.delay;
        for (i,w) in [1,2,2,4].into_iter().enumerate(){self.adjust[4+i]=if h[4+i]<0{-w}else{w};}
        let a=x.wrapping_sub(h[7]);let b=a.wrapping_sub(h[6]);
        self.delay=[h[1],h[2],h[3],h[4],b.wrapping_sub(h[5]),b,a,x];
    }
}
#[derive(Clone,Copy)]
struct Lane{rice:Rice,f:Filter,last:i32}
impl Lane{
    fn new()->Self{Self{rice:Rice::new(),f:Filter::default(),last:0}}
    fn linear(&self)->i32{((i64::from(self.last)*31)>>5) as i32}
    fn read(&mut self,r:&mut Reader<'_>)->Result<i32>{
        let e=self.rice.get(r)?;let d=self.f.prediction().wrapping_add(e);
        self.f.remember(d,e);self.last=d.wrapping_add(self.linear());Ok(self.last)
    }
    fn write(&mut self,w:&mut Writer,x:i32)->Result<()>{
        let d=x.wrapping_sub(self.linear());let e=d.wrapping_sub(self.f.prediction());
        self.rice.put(w,e)?;self.f.remember(d,e);self.last=x;Ok(())
    }
}
fn checked_body(input:&[u8])->Result<&[u8]>{
    if input.len()>MAX_CODED_BYTES{return Err(cap("TTA frame exceeds coded cap"));}
    if input.len()<5{return Err(bad("truncated TTA frame/checksum"));}
    let n=input.len()-4;
    if input[n..]!=crc(&input[..n]).to_le_bytes(){return Err(bad("TTA1 frame CRC32 mismatch"));}
    Ok(&input[..n])
}
fn unpack(body:&[u8],ch:u16,n:usize,mut emit:impl FnMut(i16))->Result<()>{
    let mut lane=[Lane::new();2];let mut r=Reader{data:body,pos:0};
    for _ in 0..n{
        let a=i64::from(lane[0].read(&mut r)?);
        if ch==1{emit(i16::try_from(a).map_err(|_|bad("TTA mono sample exceeds PCM16"))?);}
        else{
            let b=i64::from(lane[1].read(&mut r)?);
            let right=b+a/2;let left=right-a;
            emit(i16::try_from(left).map_err(|_|bad("TTA left sample exceeds PCM16"))?);
            emit(i16::try_from(right).map_err(|_|bad("TTA right sample exceeds PCM16"))?);
        }
    }
    r.finish()
}
pub fn decode_block(input:&[u8],channels:u16,frames:usize)->Result<Vec<i16>>{
    let n=shape(frames,channels)?;let body=checked_body(input)?;
    let mut out=Vec::new();out.try_reserve_exact(n).map_err(|_|cap("TTA PCM allocation"))?;
    unpack(body,channels,frames,|v|out.push(v))?;Ok(out)
}
fn pack(frames:usize,ch:u16,at:impl Fn(usize,usize)->i16)->Result<Vec<u8>>{
    let mut lane=[Lane::new();2];let mut w=Writer::default();
    for i in 0..frames{
        let l=i32::from(at(i,0));
        if ch==1 {lane[0].write(&mut w,l)?;}else{
            let r=i32::from(at(i,1));let side=r-l;
            lane[0].write(&mut w,side)?;lane[1].write(&mut w,r-side/2)?;
        }
    }
    w.finish()
}
pub fn encode_block(input:&[i16],channels:u16)->Result<Vec<u8>>{
    if channels!=1&&channels!=2{return Err(unsup("TTA1 requires mono/stereo"));}
    let ch=usize::from(channels);
    let n=input.len()/ch;
    if input.len()!=shape(n,channels)? {return Err(bad("TTA incomplete sample frame"));}
    pack(n,channels,|i,c|input[i*ch+c])
}

#[derive(Clone,Copy)]
struct Profile{rate:u32,ch:u16,clock:TimeBase,total:Option<u32>}
impl Profile{
    fn probe(cfg:&OpenConfig,d:Direction)->Option<Self>{
        let s=cfg.stream();
        if s.kind()!=MediaKind::Audio||s.codec_name()!="tta"||cfg.direction()!=d||cfg.options().is_some()
            ||cfg.threads()!=1||s.codec_tag().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None;}
        let p=s.params()?;let MediaParams::Audio(a)=&p.media else{return None};
        let rate=a.sample_rate_hz.filter(|v|(1..=384_000).contains(v))?;let ch=a.channels.filter(|c|*c==1||*c==2)?;
        let clock=s.time_base()?;
        if clock!=TimeBase::new(1,rate).ok()?||a.sample_id!=Some(SampleId::S16Le)
            ||a.packing!=Some(SamplePacking::Interleaved)||p.coding!=Default::default(){return None;}
        let total=match s.extradata(){
            None=>None,
            Some(extra)=>{
                let h=extra.as_slice();
                if h.len()!=22||&h[..4]!=b"TTA1"||h[4..6]!=1u16.to_le_bytes()||h[6..8]!=ch.to_le_bytes()
                    ||h[8..10]!=16u16.to_le_bytes()||h[10..14]!=rate.to_le_bytes()||h[18..]!=crc(&h[..18]).to_le_bytes(){return None;}
                let total=u32::from_le_bytes(h[14..18].try_into().ok()?);
                // With a whole-stream header the first required frame is
                // known. Do not select a provider incapable of decoding it.
                if u64::from(total).min(u64::from(rate)*256/245)>MAX_FRAMES as u64{return None;}
                Some(total)
            }
        };
        Some(Self{rate,ch,clock,total})
    }
    fn layout(self)->ChannelLayout{if self.ch==1{ChannelLayout::Mono}else{ChannelLayout::Stereo}}
    fn timing(self,pts:Option<Timestamp>,duration:Option<Timestamp>)->Result<(Timestamp,Timestamp,usize)>{
        let p=pts.ok_or_else(||bad("TTA requires explicit PTS"))?;
        let d=duration.ok_or_else(||bad("TTA requires explicit sample count"))?;
        if p.base()!=self.clock||d.base()!=self.clock||d.ticks()<=0{return Err(bad("TTA timestamp outside sample clock"));}
        let n=usize::try_from(d.ticks()).map_err(|_|cap("TTA duration range"))?;shape(n,self.ch)?;
        let nominal=u64::from(self.rate)*256/245;
        if n as u64>nominal{return Err(bad("TTA packet exceeds nominal frame duration"));}
        if let Some(total)=self.total{
            let start=u64::try_from(p.ticks()).map_err(|_|bad("TTA header-bound sample index is negative"))?;
            let remain=u64::from(total).checked_sub(start).ok_or_else(||bad("TTA packet past stream end"))?;
            if start%nominal!=0||n as u64!=remain.min(nominal){return Err(bad("TTA packet does not fit supplied whole-stream header"));}
        }
        Ok((p,d,n))
    }
    fn decode(self,p:&Packet,budget:&MemoryBudget)->Result<Frame>{
        if p.flags().corrupt||p.flags().discard||!p.side_data().is_empty()||!p.metadata().is_empty(){
            return Err(unsup("TTA refuses marked or annotated packets"));}
        let (pts,dur,n)=self.timing(p.pts(),p.duration())?;
        if p.dts().is_some_and(|v|v!=pts){return Err(unsup("TTA requires coincident PTS and DTS"));}
        let body=checked_body(p.payload().as_slice())?;
        let bytes=2*n*usize::from(self.ch);
        let mut data=SharedBytes::copy_from_slice(budget,&ZERO_PCM[..bytes])?;
        let dst=data.make_mut_in(budget)?;let mut pos=0;
        unpack(body,self.ch,n,|v|{dst[pos..pos+2].copy_from_slice(&v.to_le_bytes());pos+=2;})?;
        let desc=AudioDesc{rate:self.rate,channels:self.layout(),samples_per_channel:n,packing:PcmLayout::Interleaved};
        Ok(Frame::Audio(AudioFrame::with_typed_annotations(p.stream(),p.epoch(),Some(pts),desc,SampleId::S16Le,data,
            FrameAnnotations::new(Some(dur),Default::default())?)?))
    }
    fn encode(self,f:&Frame,budget:&MemoryBudget)->Result<Packet>{
        let Frame::Audio(a)=f else{return Err(unsup("TTA expects packed audio"));};
        let desc=a.desc();let (pts,dur,n)=self.timing(f.pts(),f.duration())?;
        if desc.samples_per_channel!=n||desc.rate!=self.rate||desc.channels.positions()!=self.layout().positions()
            ||a.format()!=SampleId::S16Le||desc.packing!=PcmLayout::Interleaved{return Err(bad("TTA PCM input geometry mismatch"));}
        if !f.annotations().side_data().is_empty()||!f.annotations().metadata().is_empty(){return Err(unsup("TTA refuses annotated frames"));}
        let src=a.bytes();let ch=usize::from(self.ch);
        if src.len()!=n*ch*2{return Err(bad("TTA invalid packed PCM length"));}
        let compressed=pack(n,self.ch,|i,c|{let p=2*(ch*i+c);i16::from_le_bytes([src[p],src[p+1]])})?;
        Packet::new(f.stream(),f.epoch(),SharedBytes::copy_from_slice(budget,&compressed)?,
            PacketHeader{pts:Some(pts),dts:Some(pts),duration:Some(dur),position:None,flags:PacketFlags{key:true,..Default::default()}},Default::default())
    }
}
struct Slot<O,F>{out:Option<O>,end:bool,f:F}
impl<I,O,F:Fn(&I)->Result<O>> CodecBackend<I,O> for Slot<O,F>{
    fn submit(&mut self,input:&I)->Result<SubmitStatus>{
        if self.end{return Err(MediaError::new(ErrorKind::InvalidState,"TTA session closed"));}
        if self.out.is_some(){return Ok(SubmitStatus::NeedOutput);}
        self.out=Some((self.f)(input)?);Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self)->Result<PullOutcome<O>>{Ok(match self.out.take(){Some(x)=>PullOutcome::Item(x),None if self.end=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
    fn finish(&mut self)->Result<()>{self.end=true;Ok(())}
    fn discard(&mut self,_:Epoch)->Result<()>{self.out=None;self.end=false;Ok(())}
}
#[derive(Clone)]
struct Native(MemoryBudget);
macro_rules! factory{
    ($factory:ident,$backend:ident,$input:ty,$d:ident,$map:ident)=>{
        impl $factory for Native {
            fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if Profile::probe(c,Direction::$d).is_some(){Support::Supported}else{Support::Unsupported})}
            fn open(&self,c:&OpenConfig)->Result<Box<$backend>>{
                let p=Profile::probe(c,Direction::$d).ok_or_else(||unsup("unsupported TTA configuration"))?;
                let b=self.0.clone();Ok(Box::new(Slot{out:None,end:false,f:move|i:&$input|p.$map(i,&b)}))
            }
        }
    }
}
factory!(DecodeFactory,DecodeBackend,Packet,Decode,decode);
factory!(EncodeFactory,EncodeBackend,Frame,Encode,encode);
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
    let f=Native(budget.clone());
    for (name,op,factory) in [("native.tta.decode",Operation::Decode,Factory::Decode(Box::new(f.clone()))),
        ("native.tta.encode",Operation::Encode,Factory::Encode(Box::new(f)))]{
        b.register(Capability::new(name.into(),"tta".into(),vec![],MediaKind::Audio,op,Provider::NativeRust,
            env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,factory)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests{
    use super::*;
    use fm_core::{StreamDesc,StreamId,codec::{Decoder,Encoder,PushOutcome},params::{AudioParams,CodecParams},
        provider::{BackendPolicy,Instance},stream::StreamOptions};
    fn footer(mut b:Vec<u8>)->Vec<u8>{let c=crc(&b);b.extend_from_slice(&c.to_le_bytes());b}
    fn bytes(b:&[u8])->SharedBytes{SharedBytes::copy_from_slice(&MemoryBudget::new(b.len()),b).unwrap()}
    fn cfg(d:Direction,extra:Option<&[u8]>)->OpenConfig{
        cfg_rate(d,extra,8000)
    }
    fn cfg_rate(d:Direction,extra:Option<&[u8]>,rate:u32)->OpenConfig{
        OpenConfig::new(StreamDesc::new(StreamId(3),Epoch(1),MediaKind::Audio,"tta",StreamOptions{
            time_base:Some(TimeBase::new(1,rate).unwrap()),params:Some(CodecParams{
                media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(rate),channels:Some(1),
                    sample_id:Some(SampleId::S16Le),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),
            extradata:extra.map(bytes),..Default::default()}).unwrap(),d,BackendPolicy::Exact(Provider::NativeRust),1).unwrap()
    }
    #[test]
    fn golden_single_samples_map_zero_positive_negative_and_crc(){
        assert_eq!(crc(b"123456789"),0xcbf43926);
        for (v,golden) in [(0,[0,0,0xff,0x12,0xd9,0x41]),(1,[2,0,0x7d,0x70,0xef,0x73]),(-1,[4,0,0xfb,0xd7,0xb5,0x25])]{
            assert_eq!(encode_block(&[v],1).unwrap(),golden);
            assert_eq!(decode_block(&golden,1,1).unwrap(),[v]);
        }
    }
    #[test]
    fn roundtrip_rice_thresholds_stereo_extremes_and_midpoint_sign(){
        for c in [1u16,2]{
            let mut rng=777u32;let mut src=Vec::new();
            for i in 0..4096{for ch in 0..c{
                rng=rng.wrapping_mul(1664525).wrapping_add(1013904223);
                src.push(match i%9{0=>i16::MIN,1=>i16::MAX,2=>-1,3=>0,4=>1,5=>-(c as i16)+ch as i16,_=>(rng>>16) as i16});
            }}
            let data=encode_block(&src,c).unwrap();assert_eq!(decode_block(&data,c,4096).unwrap(),src);
            assert_eq!(encode_block(&src,c).unwrap(),data);
        }
        let silence=vec![0;MAX_FRAMES];let e=encode_block(&silence,1).unwrap();
        assert!(e.len()<silence.len()/4);assert_eq!(decode_block(&e,1,MAX_FRAMES).unwrap(),silence);
    }
    #[test]
    fn crc_wrong_count_padding_truncated_unary_and_caps_reject(){
        let mut bad_crc=encode_block(&[1],1).unwrap();bad_crc[0]^=1;
        assert!(decode_block(&bad_crc,1,1).is_err());
        for body in [vec![0xff;64],vec![0],vec![2,128],vec![2,0,0]]{
            assert!(decode_block(&footer(body),1,1).is_err());
        }
        assert!(decode_block(&encode_block(&[17,20000],1).unwrap(),1,1).is_err());
        assert!(decode_block(&[0;5],3,1).is_err());assert!(decode_block(&[0;5],1,0).is_err());
        assert!(encode_block(&[1,2,3],2).is_err());assert!(encode_block(&[],1).is_err());
        assert_eq!(decode_block(&vec![0;MAX_CODED_BYTES+1],2,10).unwrap_err().kind,ErrorKind::ResourceLimit);
        assert!(encode_block(&vec![0;MAX_FRAMES+1],1).is_err());
        let mut w=Writer::default();assert_eq!(w.unary(u32::MAX).unwrap_err().kind,ErrorKind::ResourceLimit);
        assert!(w.data.is_empty());
    }
    #[test]
    fn whole_stream_header_rejects_encrypted_mismatches_and_wrong_frame_position(){
        let mut h=b"TTA1".to_vec();h.extend_from_slice(&[1,0,1,0,16,0]);h.extend_from_slice(&8000u32.to_le_bytes());h.extend_from_slice(&9000u32.to_le_bytes());
        let full=footer(h.clone());let p=Profile::probe(&cfg(Direction::Decode,Some(&full)),Direction::Decode).unwrap();
        let st=|x|Some(Timestamp::new(x,p.clock));let n=8000*256/245;
        assert!(p.timing(st(0),st(n),).is_ok());assert!(p.timing(st(n),st(9000-n)).is_ok());
        for (start,dur) in [(0,n-1),(n+1,9000-n-1),(n,9000-n+1),(-1,n)]{assert!(p.timing(st(start),st(dur)).is_err());}
        for (pos,value) in [(3,b'2'),(4,2),(6,2),(8,24),(10,0)]{
            let mut m=h.clone();m[pos]=value;
            assert!(Profile::probe(&cfg(Direction::Decode,Some(&footer(m))),Direction::Decode).is_none());
        }
        let mut wrong=full;wrong[21]^=1;
        assert!(Profile::probe(&cfg(Direction::Decode,Some(&wrong)),Direction::Decode).is_none());
    }
    #[test]
    fn header_with_impossible_nominal_frame_is_not_advertised(){
        let rate=96_000u32;
        for (total,fits) in [(96_000u32,false),(65_536,true),(127,true)]{
            let mut h=b"TTA1".to_vec();h.extend_from_slice(&[1,0,1,0,16,0]);
            h.extend_from_slice(&rate.to_le_bytes());h.extend_from_slice(&total.to_le_bytes());
            let h=footer(h);
            for d in [Direction::Encode,Direction::Decode]{
                assert_eq!(Profile::probe(&cfg_rate(d,Some(&h),rate),d).is_some(),fits);
            }
        }
    }
    #[test]
    fn catalog_backpressure_drain_reset_timing_and_budget_admission(){
        let budget=MemoryBudget::new(12);let mut b=CatalogBuilder::new();register(&mut b,&budget).unwrap();let cat=b.freeze();
        let config=cfg(Direction::Decode,None);let Instance::Decode(mut d)=cat.select(&config).unwrap().open().unwrap().instance else{panic!()};
        let base=TimeBase::new(1,8000).unwrap();let stamp=|n|Some(Timestamp::new(n,base));
        let src=[0,80,-800,0,2,1234];let coded=encode_block(&src,1).unwrap();
        let packet=|epoch|Packet::new(StreamId(3),Epoch(epoch),bytes(&coded),PacketHeader{pts:stamp(-2),duration:stamp(6),..Default::default()},Default::default()).unwrap();
        assert!(matches!(d.push(packet(1)),Ok(PushOutcome::Accepted)));
        let Ok(PushOutcome::NeedOutput(waiting))=d.push(packet(1)) else{panic!()};
        let PullOutcome::Item(frame)=d.pull().unwrap()else{panic!()};
        assert_eq!((frame.pts(),frame.duration(),budget.used()),(stamp(-2),stamp(6),12));
        assert_eq!(d.push(waiting).unwrap_err().error.kind,ErrorKind::ResourceLimit);
        let config=cfg(Direction::Encode,None);let Instance::Encode(mut e)=cat.select(&config).unwrap().open().unwrap().instance else{panic!()};
        assert_eq!(e.push(frame).unwrap_err().error.kind,ErrorKind::ResourceLimit);
        d.reset(Epoch(2)).unwrap();assert!(matches!(d.push(packet(2)),Ok(PushOutcome::Accepted)));
        d.finish().unwrap();assert!(matches!(d.pull().unwrap(),PullOutcome::Item(_)));assert!(matches!(d.pull().unwrap(),PullOutcome::Eof));
    }
}
