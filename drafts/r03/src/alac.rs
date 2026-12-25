//! Apple Lossless packet codec. Canonical 16/24-bit SCE/CPE groups for 1–8 channels, with optional shifted
//! low bytes for 24-bit decode; no extra or reordered channel elements. Adaptive Rice zero runs and type-0 FIR;
//! PCM escape packets use the same timing and signed integer contract. PCM32 decode
//! admits type-0 order 0/31 with 0/8/16 shifted low bits for SCE; CPE requires compressed 8/16 shifted bits, no weighted interlacing. No muxer.
use fm_core::codec::{PullOutcome,SubmitStatus};
use fm_core::frame::{AudioDesc,AudioFrame,ChannelLayout,FrameAnnotations,PcmLayout};
use fm_core::layout::{SampleId,SamplePacking};
use fm_core::packet::{PacketHeader,PacketFlags};
use fm_core::params::MediaParams;
use fm_core::provider::{CatalogBuilder,DecodeFactory,Direction,EncodeFactory,Factory,OpenConfig,Support};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,DecodeBackend,EncodeBackend};
use fm_core::{Epoch,ErrorKind,Frame,MediaError,MemoryBudget,Packet,Result,SharedBytes,TimeBase,Timestamp};

pub const MAX_FRAMES:usize=16_384;
pub const MAX_CODED_BYTES:usize=512*1024;
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn cap(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}
fn unsup(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct Config{frames:usize,pb:u32,mb:u32,kb:u8,ch:u16,rate:u32,max_packet:usize,bits:u8}
pub fn channel_layout(ch:u16)->Result<ChannelLayout>{
    use fm_core::frame::Speaker::*; match ch{
      4=>ChannelLayout::ordered(&[FrontLeft,FrontRight,FrontCenter,BackCenter]),
      7=>ChannelLayout::ordered(&[FrontLeft,FrontRight,FrontCenter,LowFrequency,BackLeft,BackRight,BackCenter]),
      8=>ChannelLayout::ordered(&[FrontLeft,FrontRight,FrontCenter,LowFrequency,BackLeft,BackRight,FrontLeftOfCenter,FrontRightOfCenter]),
      1|2|3|5|6=>crate::flac::channel_layout(ch),_=>Err(unsup("ALAC layout"))}
}
impl Config{
    pub fn parse(h:&[u8])->Result<Self>{
        let h=match h.len(){24=>h,36 if h[..12]==[0,0,0,36,b'a',b'l',b'a',b'c',0,0,0,0]=>&h[12..],
            _=>return Err(bad("expected 24-byte ALAC cookie or 36-byte alac FullBox"))};
        let u32at=|i:usize|u32::from_be_bytes([h[i],h[i+1],h[i+2],h[i+3]]);
        let frames=u32at(0) as usize;let ch=u16::from(h[9]);let rate=u32at(20);
        if frames==0||frames>MAX_FRAMES{return Err(cap("ALAC configured block extent"))}
        if h[4]!=0||!matches!(h[5],16|24|32)||!(1..=8).contains(&ch)||!(1..=384_000).contains(&rate)
            ||!(1..=14).contains(&h[8]){return Err(unsup("ALAC requires v0 PCM16/24 one to eight canonical channels or PCM32 canonical decode and bounded Rice parameters"))}
        // maxRun is informational; maxFrameBytes=0 denotes unknown.
        let stated=u32at(12) as usize;
        // A selected configuration must admit at least the canonical one-sample
        // escape frame (23 header bits, optional explicit 32-bit count, PCM,
        // three END bits, then byte alignment). More constrained bespoke
        // descriptors are unsupported, not declared intrinsically malformed.
        let min_escape=((23+32*usize::from(frames!=1))*elements(ch)?.len()+usize::from(h[5])*usize::from(ch)+3+7)/8;
        if stated!=0 && stated<min_escape{return Err(unsup("ALAC configured packet cap below supported one-sample escape"))}
        Ok(Self{frames,ch,rate,bits:h[5],pb:h[6].into(),mb:h[7].into(),kb:h[8],max_packet:if stated==0{MAX_CODED_BYTES}else{stated.min(MAX_CODED_BYTES)}})
    }
}
struct Bits<'a>{buf:&'a[u8],pos:usize}
impl Bits<'_>{
    fn get(&mut self,n:u8)->Result<u32>{
        if n>32||usize::from(n)>self.buf.len()*8-self.pos{return Err(bad("truncated ALAC bit field"))}
        let mut v=0;let mut left=usize::from(n);
        while left>0{
            let avail=8-self.pos%8;let take=avail.min(left);
            let mask=(1u32<<take)-1;v=(v<<take)|((u32::from(self.buf[self.pos/8])>>(avail-take))&mask);
            self.pos+=take;left-=take;
        }Ok(v)
    }
    fn signed(&mut self,n:u8)->Result<i32>{Ok(sign_extend(self.get(n)? as i64,n))}
    fn rice(&mut self,k:u8,width:u8)->Result<u32>{
        let mut q=0u32;
        while q<9 && self.get(1)?!=0{q+=1}
        if q==9{return self.get(width)}
        if k==1{return Ok(q)}
        let base=q*((1u32<<k)-1);
        let r=self.get(k)?;
        if r<2{self.pos-=1;Ok(base)}else{Ok(base+r-1)}
    }
}
fn sign_extend(v:i64,b:u8)->i32{let shift=32-u32::from(b);((v as u32)<<shift) as i32>>shift}
fn lg(v:u32)->u8{(31-v.max(1).leading_zeros()) as u8}
fn rice_k(hist:u32,c:Config)->u8{lg(3+(hist>>9)).min(c.kb)}
fn zero_k(hist:u32,c:Config)->u8{(7-lg(hist)+((hist+16)>>6) as u8).min(c.kb)}
fn history(h:u32,v:u32,m:u32)->u32{
    if v>65535{65535}else{(i64::from(h)+i64::from(v)*i64::from(m)-((i64::from(h)*i64::from(m))>>9)).clamp(0,i64::from(u32::MAX)) as u32}
}
fn vec_n<T:Default+Clone>(n:usize)->Result<Vec<T>>{
    let mut v=Vec::new();v.try_reserve_exact(n).map_err(|_|cap("ALAC scratch allocation"))?;v.resize(n,T::default());Ok(v)
}
fn entropy(bits:&mut Bits<'_>,n:usize,width:u8,c:Config,m:u8)->Result<Vec<i32>>{
    let mut out=vec_n(n)?;let mut p=0;let mut h=c.mb;let mut offset=0;
    while p<n{
        let v=bits.rice(rice_k(h,c),width)?.checked_add(offset).ok_or_else(||bad("ALAC Rice sign offset overflow"))?;offset=0;
        out[p]=((v>>1) as i32)^(-((v&1) as i32));p+=1;
        h=history(h,v,c.pb*u32::from(m)/4);
        if h<128&&p<n{
            let run=bits.rice(zero_k(h,c),16)? as usize;
            if run>n-p{return Err(bad("ALAC zero run exceeds channel extent"))}
            p+=run;offset=1;h=0;
        }
    }Ok(out)
}
#[derive(Clone,Default)]
struct Pred{shift:u8,modifier:u8,taps:Vec<i16>}
impl Pred{
    fn read(b:&mut Bits<'_>,n:usize)->Result<Self>{
        if b.get(4)?!=0{return Err(unsup("unsupported ALAC predictor mode"))}
        let shift=b.get(4)? as u8;let modifier=b.get(3)? as u8;let order=b.get(5)? as usize;
        if order!=0 && order!=31 && (shift==0||order>=n){return Err(unsup("ALAC FIR order or precision outside profile"))}
        let mut taps=vec_n(order)?;for t in &mut taps{*t=b.signed(16)? as i16}
        Ok(Self{shift,modifier,taps})
    }
    fn center(&self,pcm:&[i32],i:usize)->(i32,i64){
        let n=self.taps.len();
        if n==0||i==0{return (0,0)}
        if n==31||i<=n{return (0,i64::from(pcm[i-1]))}
        let anchor=pcm[i-n-1];let mut sum=0i64;
        for (lag,&c) in self.taps.iter().enumerate(){sum+=i64::from(pcm[i-1-lag]-anchor)*i64::from(c);}
        (anchor,i64::from(anchor)+((sum+(1i64<<(self.shift-1)))>>self.shift))
    }
    fn learn(&mut self,pcm:&[i32],i:usize,anchor:i32,error:i32){
        let n=self.taps.len();
        if i<=n||n==31||error==0{return}
        let sign=i64::from(error.signum());let mut remainder=i64::from(error);
        for lag in (0..n).rev(){
            if remainder*sign<=0{break}
            let delta=i64::from(anchor-pcm[i-1-lag]);
            let change=delta.signum()*sign;
            self.taps[lag]=self.taps[lag].wrapping_sub(change as i16);
            remainder-=((delta*change)>>self.shift)*(n-lag) as i64;
        }
    }
}
pub fn decode_block(c:Config,buf:&[u8],expected:usize)->Result<Vec<i16>>{
    if c.bits!=16{return Err(unsup("ALAC PCM16 API requires 16-bit cookie"))}
    let wide=decode_wide(c,buf,expected)?;
    let mut out=vec_n(wide.len())?;
    for (dst,src) in out.iter_mut().zip(wide){*dst=src as i16}
    Ok(out)
}
pub fn decode_wide(c:Config,buf:&[u8],expected:usize)->Result<Vec<i32>>{
    if buf.is_empty()||buf.len()>c.max_packet{return Err(cap("ALAC packet size outside configured cap"))}
    if expected==0||expected>c.frames{return Err(bad("ALAC sample count outside configuration"))}
    let mut b=Bits{buf,pos:0};let ch=c.ch as usize;let mut out=vec_n(expected*ch)?;
    for &(instance,lanes) in elements(c.ch)?{
        let part=element(Config{ch:lanes.len() as u16,..c},&mut b,expected,instance)?;
        for (frame,x) in part.chunks_exact(lanes.len()).enumerate(){for (j,&k) in lanes.iter().enumerate(){out[frame*ch+k]=x[j];}}
    }
    if b.get(3)?!=7{return Err(bad("missing ALAC end element"))}
    let pad=(8-b.pos%8)%8;
    if b.get(pad as u8)?!=0||b.pos!=buf.len()*8{return Err(bad("ALAC trailing data or nonzero padding"))}
    Ok(out)
}
fn elements(ch:u16)->Result<&'static [(u32,&'static [usize])]>{
    Ok(match ch{1=>&[(0,&[0])],2=>&[(0,&[0,1])],3=>&[(0,&[2]),(0,&[0,1])],
    4=>&[(0,&[2]),(0,&[0,1]),(1,&[3])],5=>&[(0,&[2]),(0,&[0,1]),(1,&[3,4])],
    6=>&[(0,&[2]),(0,&[0,1]),(1,&[4,5]),(1,&[3])],
    7=>&[(0,&[2]),(0,&[0,1]),(1,&[4,5]),(1,&[6]),(2,&[3])],
    // Canonical Apple eight-channel wide layout: FC, FLC/FRC, FL/FR, BL/BR, LFE.
    8=>&[(0,&[2]),(0,&[6,7]),(1,&[0,1]),(2,&[4,5]),(1,&[3])],_=>return Err(unsup("ALAC layout"))})
}
fn element(c:Config,b:&mut Bits<'_>,expected:usize,instance:u32)->Result<Vec<i32>>{
    if b.get(3)?!=u32::from(c.ch-1)||b.get(4)?!=instance||b.get(12)?!=0{return Err(unsup("ALAC requires one matching element with instance zero"))}
    let partial=b.get(1)?!=0;let low_bits=b.get(2)? as u8*8;
    if low_bits>(if c.bits==32{16}else{8}) || (c.bits==16&&low_bits!=0){return Err(unsup("ALAC unsupported shifted low-byte extent"))}
    let escape=b.get(1)?!=0;
    if c.bits==32 && c.ch==2 && (escape || low_bits==0){return Err(unsup("ALAC PCM32 CPE requires compressed shifted low bytes"))}
    if escape && low_bits!=0{return Err(unsup("ALAC escape must not signal shifted low bytes"))}
    let n=if partial{b.get(32)? as usize}else{c.frames};
    if n!=expected{return Err(bad("ALAC packet duration mismatch"))}
    let channels=usize::from(c.ch);let mut out=vec_n::<i32>(n*channels)?;
    if escape{for v in &mut out{*v=b.signed(c.bits)?}}
    else{
        let shift=b.get(8)? as u8;let weight=b.get(8)? as i64;
        if shift>31 || ((channels==1||c.bits==32)&&(weight!=0||shift!=0)){return Err(unsup("unsupported ALAC interlacing parameters"))}
        let width=c.bits-low_bits-1+c.ch as u8;
        let mut preds=Vec::with_capacity(channels);
        for _ in 0..channels{let p=Pred::read(b,n)?;if c.bits==32 && (!matches!(p.taps.len(),0|31)||(p.taps.len()==31&&n<=31)||p.shift==0){return Err(unsup("ALAC PCM32 admits only type-zero order 0/31"))}preds.push(p)}
        let mut low=vec_n::<u32>(n*channels)?;
        if low_bits!=0{for x in &mut low{*x=b.get(low_bits)?}}
        let mut lanes=Vec::with_capacity(channels);
        for mut pred in preds{
            let mut lane=entropy(b,n,width,c,pred.modifier)?;
            for i in 0..n{
                let e=lane[i];let (a,p)=pred.center(&lane,i);pred.learn(&lane,i,a,e);
                lane[i]=sign_extend(p+i64::from(e),width);
            }
            lanes.push(lane)
        }
        for i in 0..n{
            if channels==1{out[i]=lanes[0][i]}else{
                let a=i64::from(lanes[0][i]);let d=i64::from(lanes[1][i]);
                let (l,r)=if weight==0{(a,d)}else{let r=a-((d*weight)>>shift);(r+d,r)};
                let half=1i64<<(c.bits-low_bits-1);
                if !(-half..half).contains(&l)||!(-half..half).contains(&r){return Err(bad("ALAC restored sample out of range"))}
                out[2*i]=l as i32;
                out[2*i+1]=r as i32;
            }
        }
        if low_bits!=0{for (dst,l) in out.iter_mut().zip(low){*dst=(*dst<<low_bits)|l as i32;}}
    }
    Ok(out)
}
struct Put{buf:Vec<u8>,pos:usize,limit:usize}
impl Put{
    fn new(limit:usize)->Self{Self{buf:Vec::new(),pos:0,limit}}
    fn write(&mut self,n:u8,v:u32)->Result<()>{
        if self.pos+usize::from(n)>self.limit*8{return Err(cap("ALAC writer bound"))}
        let mut remaining=usize::from(n);
        while remaining>0{
            if self.pos%8==0{self.buf.try_reserve(1).map_err(|_|cap("ALAC writer allocation"))?;self.buf.push(0)}
            let avail=8-self.pos%8;let take=avail.min(remaining);
            let part=((v>>(remaining-take))&((1u32<<take)-1)) as u8;
            self.buf[self.pos/8]|=part<<(avail-take);
            self.pos+=take;remaining-=take;
        }Ok(())
    }
    fn rice(&mut self,v:u32,k:u8,width:u8)->Result<()>{
        let d=(1u32<<k)-1;let q=v/d;
        if q>=9{
            if v>=(1u32<<width){return Err(bad("oversize ALAC Rice escape"))}
            self.write(9,511)?;return self.write(width,v)
        }
        self.write(q as u8,(1<<q)-1)?;self.write(1,0)?;
        if k!=1{let rem=v%d;if rem==0{self.write(k-1,0)?}else{self.write(k,rem+1)?}}
        Ok(())
    }
    fn preamble(&mut self,c:Config,n:usize,raw:bool)->Result<()>{
        self.write(3,u32::from(c.ch-1))?;self.write(16,0)?;
        self.write(1,u32::from(n!=c.frames))?;self.write(2,0)?;self.write(1,u32::from(raw))?;
        if n!=c.frames{self.write(32,n as u32)?}Ok(())
    }
    fn end(mut self)->Result<Vec<u8>>{self.write(3,7)?;Ok(self.buf)}
}
fn write_lane(w:&mut Put,c:Config,pcm:&[i32],mut pred:Pred)->Result<()>{
    let width=c.bits-1+c.ch as u8;let mut residual=vec_n::<i32>(pcm.len())?;
    for (i,&sample) in pcm.iter().enumerate(){
        let (a,p)=pred.center(pcm,i);let e=sign_extend(i64::from(sample)-p,width);
        pred.learn(pcm,i,a,e);residual[i]=e;
    }
    let mut i=0;let mut h=c.mb;let mut offset=0;
    while i<residual.len(){
        let e=residual[i];let v=((e as u32)<<1)^((e>>31) as u32);
        let x=v.checked_sub(offset).ok_or_else(||bad("ALAC zero-run sign offset"))?;
        w.rice(x,rice_k(h,c),width)?;i+=1;offset=0;
        h=history(h,v,c.pb*u32::from(pred.modifier)/4);
        if h<128&&i<residual.len(){
            let start=i;while i<residual.len()&&residual[i]==0{i+=1}
            w.rice((i-start) as u32,zero_k(h,c),16)?;offset=1;h=0;
        }
    }Ok(())
}
pub fn encode_block(c:Config,src:&[i16])->Result<Vec<u8>>{
    if c.bits!=16{return Err(unsup("ALAC PCM16 API requires 16-bit cookie"))}
    encode_wide_inner(c,src)
}
pub fn encode_block24(c:Config,src:&[i32])->Result<Vec<u8>>{
    if c.bits!=24{return Err(unsup("ALAC PCM24 API requires 24-bit cookie"))}
    if src.iter().any(|&v|!(-8388608..=8388607).contains(&v)){return Err(bad("ALAC PCM24 sample out of range"))}
    encode_wide_inner(c,src)
}
fn encode_wide_inner<T:Copy+Into<i32>>(c:Config,src:&[T])->Result<Vec<u8>>{
    let ch=usize::from(c.ch);let n=src.len()/ch;
    if n==0||n>c.frames||n*ch!=src.len(){return Err(bad("invalid ALAC input extent"))}
    if ch>2{
        let mut w=Put::new(c.max_packet);
        for &(instance,lanes) in elements(c.ch)?{
            let sub=Config{ch:lanes.len() as u16,..c};let mut pcm=Vec::with_capacity(n*lanes.len());
            for frame in src.chunks_exact(ch){for &k in lanes{pcm.push(frame[k]);}}
            let coded=encode_wide_inner(sub,&pcm)?;let mut r=Bits{buf:&coded,pos:0};
            element(sub,&mut r,n,0)?;let end=r.pos;
            r.pos=0;w.write(3,r.get(3)?)?;r.get(4)?;w.write(4,instance)?;
            while r.pos<end{let count=(end-r.pos).min(24) as u8;w.write(count,r.get(count)?)?;}
        }
        return w.end()
    }
    // Encoded choice is based on actual packet size, including end and padding.
    // Even when maxFrameBytes is smaller than the escape representation,
    // a compressible frame may still be admitted.
    let mut raw=Put::new(MAX_CODED_BYTES);raw.preamble(c,n,true)?;
    for &sample in src{raw.write(c.bits,sample.into() as u32)?}
    let escape=raw.end()?;
    let limit=escape.len().min(c.max_packet);let mut packed=Put::new(limit);
    let compressed=(||->Result<Vec<u8>>{
        packed.preamble(c,n,false)?;packed.write(16,0)?;
        let pred=if n>4{Pred{shift:6,modifier:4,taps:vec![64,0,0,0]}}else{Pred{shift:6,modifier:4,taps:Vec::new()}};
        for _ in 0..ch{
            packed.write(4,0)?;packed.write(4,pred.shift.into())?;packed.write(3,pred.modifier.into())?;
            packed.write(5,pred.taps.len() as u32)?;
            for &a in &pred.taps{packed.write(16,u32::from(a as u16))?}
        }
        for cnum in 0..ch{
            let mut pcm=vec_n(n)?;for (dst,s) in pcm.iter_mut().zip(src[cnum..].iter().step_by(ch)){*dst=(*s).into()}
            write_lane(&mut packed,c,&pcm,pred.clone())?;
        }
        packed.end()
    })();
    match compressed{
        Ok(b) if b.len()<escape.len()||escape.len()>c.max_packet=>Ok(b),
        Ok(_) if escape.len()<=c.max_packet=>Ok(escape),
        Err(e) if e.kind==ErrorKind::ResourceLimit&&escape.len()<=c.max_packet=>Ok(escape),
        Err(e)=>Err(e),_=>Err(cap("ALAC coded result exceeds cookie maximum")),
    }
}
impl Config{
    fn sample(self)->SampleId{match self.bits{16=>SampleId::S16Le,24=>SampleId::S24Le,_=>SampleId::S32Le}}
    fn probe(cfg:&OpenConfig,d:Direction)->Option<Self>{
        let s=cfg.stream();
        if s.kind()!=MediaKind::Audio||s.codec_name()!="alac"||cfg.direction()!=d||cfg.options().is_some()
            ||cfg.threads()!=1||s.codec_tag().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
        let p=s.params()?;let MediaParams::Audio(a)=&p.media else{return None};
        let c=Self::parse(s.extradata()?.as_slice()).ok()?;
        if c.bits==32 && d!=Direction::Decode{return None}
        if a.sample_rate_hz!=Some(c.rate)||a.channels!=Some(c.ch)||a.sample_id!=Some(c.sample())
            ||a.packing!=Some(SamplePacking::Interleaved)||p.coding!=Default::default()
            ||s.time_base()!=Some(TimeBase::new(1,c.rate).ok()?){return None}Some(c)
    }
    fn layout(self)->ChannelLayout{channel_layout(self.ch).expect("validated ALAC channels")}
    fn timing(self,pts:Option<Timestamp>,duration:Option<Timestamp>)->Result<(Option<Timestamp>,Timestamp,usize)>{
        let clock=TimeBase::new(1,self.rate)?;let d=duration.ok_or_else(||bad("ALAC requires sample duration"))?;
        if pts.is_some_and(|p|p.base()!=clock)||d.base()!=clock||d.ticks()<=0||d.ticks()>self.frames as i64{
            return Err(bad("ALAC bad sample duration/time base"))
        }Ok((pts,d,d.ticks() as usize))
    }
    fn decode(self,p:&Packet,budget:&MemoryBudget)->Result<Frame>{
        if p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty(){return Err(unsup("ALAC refuses marked or annotated packets"))}
        let (pts,d,n)=self.timing(p.pts(),p.duration())?;
        if p.dts().is_some()&&p.dts()!=pts{return Err(unsup("ALAC reordered PTS/DTS unsupported"))}
        let lane=usize::from(self.bits/8);let extent=n*usize::from(self.ch)*lane;
        if extent>budget.limit().saturating_sub(budget.used()){return Err(cap("ALAC decoded output quota"))}
        let pcm=decode_wide(self,p.payload().as_slice(),n)?;
        let mut bytes=vec_n(extent)?;for (dst,v) in bytes.chunks_exact_mut(lane).zip(pcm){dst.copy_from_slice(&v.to_le_bytes()[..lane])}
        let desc=AudioDesc{rate:self.rate,channels:self.layout(),samples_per_channel:n,packing:PcmLayout::Interleaved};
        Ok(Frame::Audio(AudioFrame::with_typed_annotations(p.stream(),p.epoch(),pts,desc,self.sample(),
            SharedBytes::copy_from_slice(budget,&bytes)?,FrameAnnotations::new(Some(d),Default::default())?)?))
    }
    fn encode(self,f:&Frame,budget:&MemoryBudget)->Result<Packet>{
        if self.bits==32{return Err(unsup("ALAC PCM32 encode not admitted"))}
        let Frame::Audio(a)=f else{return Err(unsup("ALAC expects audio"))};
        let (pts,d,n)=self.timing(f.pts(),f.duration())?;let desc=a.desc();
        if desc.samples_per_channel!=n||desc.rate!=self.rate||desc.channels.positions()!=self.layout().positions()
            ||a.format()!=self.sample()||desc.packing!=PcmLayout::Interleaved{return Err(bad("ALAC packed PCM input geometry mismatch"))}
        if !f.annotations().side_data().is_empty()||!f.annotations().metadata().is_empty(){return Err(unsup("ALAC refuses annotated frames"))}
        let bytes=a.bytes();let extent=n*usize::from(self.ch);
        let lane=usize::from(self.bits/8);
        if bytes.len()!=extent*lane{return Err(bad("invalid ALAC input length"))}
        let coded=if lane==2{
            let mut pcm=vec_n(extent)?;for (dst,src) in pcm.iter_mut().zip(bytes.chunks_exact(2)){*dst=i16::from_le_bytes([src[0],src[1]])}
            encode_block(self,&pcm)?
        }else{
            let mut pcm=vec_n(extent)?;for (dst,b) in pcm.iter_mut().zip(bytes.chunks_exact(3)){*dst=i32::from_le_bytes([b[0],b[1],b[2],if b[2]&0x80!=0{255}else{0}]);}
            encode_block24(self,&pcm)?
        };
        Packet::new(f.stream(),f.epoch(),SharedBytes::copy_from_slice(budget,&coded)?,PacketHeader{
            pts,dts:pts,duration:Some(d),position:None,flags:PacketFlags{key:true,..Default::default()}},Default::default())
    }
}
struct Slot<O,F>{out:Option<O>,end:bool,f:F}
impl<I,O,F:Fn(&I)->Result<O>> CodecBackend<I,O> for Slot<O,F>{
    fn submit(&mut self,input:&I)->Result<SubmitStatus>{
        if self.end{return Err(MediaError::new(ErrorKind::InvalidState,"ALAC session closed"));}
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
            fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if Config::probe(c,Direction::$d).is_some(){Support::Supported}else{Support::Unsupported})}
            fn open(&self,c:&OpenConfig)->Result<Box<$backend>>{
                let p=Config::probe(c,Direction::$d).ok_or_else(||unsup("unsupported ALAC configuration"))?;
                let b=self.0.clone();Ok(Box::new(Slot{out:None,end:false,f:move|i:&$input|p.$map(i,&b)}))
            }
        }
    }
}
factory!(DecodeFactory,DecodeBackend,Packet,Decode,decode);
factory!(EncodeFactory,EncodeBackend,Frame,Encode,encode);
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
    let f=Native(budget.clone());
    for (name,op,factory) in [("native.alac.decode",Operation::Decode,Factory::Decode(Box::new(f.clone()))),
        ("native.alac.encode",Operation::Encode,Factory::Encode(Box::new(f)))]{
        b.register(Capability::new(name.into(),"alac".into(),vec![],MediaKind::Audio,op,Provider::NativeRust,
            env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,factory)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests{
    use super::*;
    fn cookie(ch:u8,n:u32,max_bytes:u32)->Vec<u8>{
        let mut a=n.to_be_bytes().to_vec();a.extend_from_slice(&[0,16,40,10,14,ch,0,0]);a.extend_from_slice(&max_bytes.to_be_bytes());
        a.extend_from_slice(&[0;4]);a.extend_from_slice(&44100u32.to_be_bytes());a
    }
    fn hex(s:&str)->Vec<u8>{(0..s.len()).step_by(2).map(|p|u8::from_str_radix(&s[p..p+2],16).unwrap()).collect()}
    #[test]fn pcm32_mono_escape_preserves_extrema_rejects_stereo_escape() {
        let mut h=cookie(1,4,0);h[5]=32;
        let c=Config::parse(&h).unwrap();
        let data=[i32::MIN,i32::MAX,-123456789,12345];
        let mut bits=Put::new(32);bits.preamble(c,4,true).unwrap();
        for v in data{bits.write(32,v as u32).unwrap()}
        let bytes=bits.end().unwrap();
        assert_eq!(decode_wide(c,&bytes,4).unwrap(),data);
        for n in 0..bytes.len(){assert!(decode_wide(c,&bytes[..n],4).is_err())}
        assert!(encode_block24(c,&data).is_err());
        assert!(decode_wide(c,&bytes,3).is_err());
        h[9]=2;let stereo=Config::parse(&h).unwrap();
        let mut b=Put::new(64);b.preamble(stereo,4,true).unwrap();for v in [0;8]{b.write(32,v).unwrap()}
        assert!(decode_wide(stereo,&b.end().unwrap(),4).is_err());
    }
    #[test]fn pcm24_exact_width_and_preserves_signed_extrema(){
        let mut h=cookie(2,512,0);h[5]=24;
        let c=Config::parse(&h).unwrap();
        let data=[-8388608,8388607,0,-1,1,1234567];
        let p=encode_block24(c,&data).unwrap();
        assert_eq!(decode_wide(c,&p,3).unwrap(),data);
        assert!(decode_block(c,&p,3).is_err());
        assert!(encode_block24(c,&[8388608,0]).is_err());
        let mut bad=p.clone();bad[2]|=8;
        assert!(decode_wide(c,&bad,3).is_err());
    }
    #[test]fn surround_strict_elements(){
        for ch in 3..=8 {
            let c=Config::parse(&cookie(ch,8,0)).unwrap();
            let pcm:Vec<i16>=(0..8*i16::from(ch)).map(|i|i*97-987).collect();
            let wire=encode_block(c,&pcm).unwrap();assert_eq!(decode_block(c,&wire,8).unwrap(),pcm);
            let mut wrong=wire.clone();wrong[0]^=2;assert!(decode_block(c,&wrong,8).is_err());
            assert!(decode_block(c,&wire[..wire.len()-1],8).is_err());
            assert!(decode_block(c,&wire,7).is_err());
        }
    }
    #[test]fn config_matches_36_byte_box_and_rejects_impossible_caps(){
        for ch in [1,2]{for frames in [1,4096]{
            let min=4+2*u32::from(ch)+4*u32::from(frames!=1);
            for max in 1..min{assert!(Config::parse(&cookie(ch,frames,max)).is_err())}
            for max in [0,min,16_384]{
                let bytes=cookie(ch,frames,max);let c=Config::parse(&bytes).unwrap();
                let mut boxed=hex("00000024616c616300000000");boxed.extend_from_slice(&bytes);
                assert_eq!(Config::parse(&boxed).unwrap(),c);
                let samples=vec![i16::MIN;usize::from(ch)];let p=encode_block(c,&samples).unwrap();
                assert_eq!(decode_block(c,&p,1).unwrap(),samples);
            }
        }}
        for (i,v) in [(4,1),(5,20),(8,0),(8,15),(9,9)]{
            let mut a=cookie(2,4096,0);a[i]=v;assert!(Config::parse(&a).is_err())
        }
        assert!(Config::parse(&cookie(1,(MAX_FRAMES+1) as u32,0)).is_err());
    }
    #[test]fn actual_reference_compressed_stereo_short_fir_rice_vector(){
        let c=Config::parse(&cookie(2,4096,0)).unwrap();
        let data=hex("2000100000004000000d08014dfed0006dfff60d0c014ffe94010bff520055ffedff0262c64646460b0a0000000000000000000000000000ff800abfe004aff8012bdfeff7fbcd0c42000000000000000007");
        let expected=(0..32).flat_map(|i|[i*37-611,i*37+21]).collect::<Vec<i16>>();
        assert_eq!(decode_block(c,&data,32).unwrap(),expected);
        assert!(decode_block(c,&data,31).is_err());
        for n in 0..data.len(){assert!(decode_block(c,&data[..n],32).is_err())}
        let mut extra=data;extra.push(0);assert!(decode_block(c,&extra,32).is_err());
    }
    #[test]fn compressed_and_escape_are_distinct_bit_exact_paths(){
        for ch in [1,2]{
            let c=Config::parse(&cookie(ch,4096,0)).unwrap();let mut rnd=171u32;
            for n in [1,4,5,128,4095,4096]{
                for kind in [0,1,2]{
                    let data=(0..n*usize::from(ch)).map(|i|{
                        rnd=rnd.wrapping_mul(1664525).wrapping_add(1013904223);
                        match kind{0=>0,1=>(i as i16).wrapping_mul(17),_=>((rnd>>16) as u16) as i16}
                    }).collect::<Vec<i16>>();
                    let out=encode_block(c,&data).unwrap();assert_eq!(decode_block(c,&out,n).unwrap(),data);
                    let escape=(out[2]>>1)&1!=0;
                    if n>=128&&kind==0{assert!(!escape);assert!(out.len()<data.len())}
                    if n>=128&&kind==2{assert!(escape)}
                }
            }
        }
    }
    #[test]fn rejects_extra_elements_shifted_lanes_truncated_bits_and_wrong_duration(){
        let c=Config::parse(&cookie(1,8,0)).unwrap();let good=encode_block(c,&[101],).unwrap();
        let mut b=good.clone();b[0]|=0x20;assert!(decode_block(c,&b,1).is_err());
        let mut b=good.clone();b[2]|=8;assert!(decode_block(c,&b,1).is_err());
        let mut b=good.clone();*b.last_mut().unwrap()|=1;assert!(decode_block(c,&b,1).is_err());
        assert!(decode_block(c,&good,2).is_err());assert!(decode_block(c,&good,9).is_err());
        assert!(encode_block(c,&[0;9]).is_err());
        // Long all-ones input may never read past its fixed bit extent.
        for n in 1..32{assert!(decode_block(c,&vec![255;n],8).is_err())}
    }
    #[test]fn rice_symbols_roundtrip_including_zero_run_escape_and_k1(){
        for k in 1..=14{for v in [0u32,1,2,7,8,9,10,13,16,127,255,1900,65535]{
            let mut w=Put::new(8);w.rice(v,k,16).unwrap();let used=w.pos;
            // Decoding short remainder=0 can inspect one following bit.
            w.write(1,0).unwrap();
            let mut b=Bits{buf:&w.buf,pos:0};assert_eq!(b.rice(k,16).unwrap(),v);
            assert_eq!(b.pos,used)
        }}
    }
    #[test]fn registry_precise_cookie_backpressure_unknown_time_budget_and_drain(){
        use fm_core::{StreamDesc,StreamId,codec::{Decoder,PushOutcome},params::{AudioParams,CodecParams},
            provider::{BackendPolicy,Instance},stream::StreamOptions};
        let rate=44100;let base=TimeBase::new(1,rate).unwrap();
        let hz=|x:usize|Some(Timestamp::new(x as i64,base));
        let shared=|b:&[u8]|SharedBytes::copy_from_slice(&MemoryBudget::new(b.len()),b).unwrap();
        let cf=|extra:Option<&[u8]>,ch:u16|OpenConfig::new(StreamDesc::new(StreamId(3),Epoch(1),MediaKind::Audio,"alac",StreamOptions{
            time_base:Some(base),params:Some(CodecParams{media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(rate),
                channels:Some(ch),sample_id:Some(SampleId::S16Le),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),
            extradata:extra.map(shared),..Default::default()}).unwrap(),Direction::Decode,BackendPolicy::Exact(Provider::NativeRust),1).unwrap();
        let budget=MemoryBudget::new(8);let mut build=CatalogBuilder::new();register(&mut build,&budget).unwrap();let cat=build.freeze();
        let h=cookie(1,8,0);
        assert!(cat.select(&cf(None,1)).is_err());assert!(cat.select(&cf(Some(&h),2)).is_err());
        let Instance::Decode(mut dec)=cat.select(&cf(Some(&h),1)).unwrap().open().unwrap().instance else{panic!()};
        let raw=[-1000i16,2000,-3,4];let coded=encode_block(Config::parse(&h).unwrap(),&raw).unwrap();
        let pkt=|e|Packet::new(StreamId(3),Epoch(e),shared(&coded),PacketHeader{duration:hz(4),..Default::default()},Default::default()).unwrap();
        assert!(matches!(dec.push(pkt(1)),Ok(PushOutcome::Accepted)));
        let Ok(PushOutcome::NeedOutput(wait))=dec.push(pkt(1)) else{panic!()};
        let PullOutcome::Item(frame)=dec.pull().unwrap()else{panic!()};
        assert_eq!((frame.pts(),frame.duration(),budget.used()),(None,hz(4),8));
        assert_eq!(dec.push(wait).unwrap_err().error.kind,ErrorKind::ResourceLimit);
        drop(frame);dec.reset(Epoch(2)).unwrap();assert!(matches!(dec.push(pkt(2)),Ok(PushOutcome::Accepted)));
        dec.finish().unwrap();let PullOutcome::Item(Frame::Audio(a))=dec.pull().unwrap()else{panic!()};
        assert_eq!(a.bytes(),raw.iter().flat_map(|x|x.to_le_bytes()).collect::<Vec<_>>().as_slice());
        assert!(matches!(dec.pull().unwrap(),PullOutcome::Eof));drop(a);assert_eq!(budget.used(),0);
    }

}
