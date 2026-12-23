//! Vorbis I, mono/stereo synthesis from a continuous sequence of complete raw
//! audio packets plus Xiph-laced identification, comment and setup headers.
//! The first block primes overlap. No Ogg demuxing, granule trimming, seek
//! preroll, packet-loss concealment, or coded-duration-as-padding inference.
use fm_core::codec::{PullOutcome,SubmitStatus};
use fm_core::frame::{AudioDesc,AudioFrame,ChannelLayout,FrameAnnotations,PcmLayout};
use fm_core::layout::{SampleId,SamplePacking};
use fm_core::params::MediaParams;
use fm_core::provider::{CatalogBuilder,DecodeFactory,Direction,Factory,OpenConfig,Support};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,DecodeBackend};
use fm_core::{Epoch,ErrorKind,Frame,MediaError,MemoryBudget,Packet,Result,SharedBytes,TimeBase,Timestamp};
use symphonia_codec_vorbis::VorbisDecoder;
use symphonia_core::{audio::{AudioBufferRef,Signal},codecs::{CodecParameters,Decoder,DecoderOptions,CODEC_TYPE_VORBIS},formats::Packet as Wire};
use std::panic::{catch_unwind,AssertUnwindSafe};

const MAX_HEADER:usize=64*1024;
const MAX_PACKET:usize=64*1024;
fn bad(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,m)}
fn no(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
fn cap(m:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,m)}
struct Bits<'a>{s:&'a[u8],i:usize}
impl Bits<'_>{
    fn take(&mut self,n:usize)->Result<u32>{
        if n>32||n>self.s.len()*8-self.i{return Err(bad("truncated Vorbis setup"))}
        let mut v=0;for j in 0..n{v|=u32::from((self.s[self.i/8]>>(self.i%8))&1)<<j;self.i+=1;}Ok(v)
    }
    fn skip(&mut self,n:usize)->Result<()>{
        if n>self.s.len()*8-self.i{return Err(bad("truncated Vorbis lookup"))}self.i+=n;Ok(())
    }
}
/// Cap expanded codebooks, not just compressed configuration bytes. Ordered
/// lengths and lookup type 1 can represent large tables in very little space.
fn books(s:&[u8])->Result<()>{
    let mut b=Bits{s,i:0};let count=b.take(8)?+1;let mut total=0usize;
    for _ in 0..count{
        if b.take(24)?!=0x564342{return Err(bad("invalid Vorbis codebook signature"))}
        let dim=b.take(16)? as usize;let entries=b.take(24)? as usize;
        if dim==0||entries==0{return Err(bad("zero Vorbis codebook extent"))}
        if dim>32||entries>16384{return Err(cap("Vorbis codebook extent exceeds profile"))}
        total+=entries*dim;
        if total>1_048_576{return Err(cap("Vorbis expanded codebook budget"))}
        if b.take(1)?!=0{
            let mut width=b.take(5)?+1;let mut rem=entries as u32;
            while rem>0{
                if width>32{return Err(bad("Vorbis ordered codeword exceeds 32 bits"))}
                let n=b.take((32-rem.leading_zeros())as usize)?;
                if n>rem{return Err(bad("Vorbis ordered run exceeds entries"))}
                rem-=n;width+=1;
            }
        }else if b.take(1)?==0{b.skip(entries*5)?}else{
            for _ in 0..entries{if b.take(1)?!=0{b.skip(5)?}}
        }
        let k=b.take(4)?;if k==0{continue}if k>2{return Err(bad("reserved Vorbis lookup type"))}
        b.skip(64)?;let width=b.take(4)? as usize+1;b.skip(1)?;
        let words=if k==2{entries*dim}else{
            let (mut lo,mut hi)=(1usize,entries);
            while lo<hi{let mid=lo+(hi-lo+1)/2;
                if mid.checked_pow(dim as u32).is_some_and(|x|x<=entries){lo=mid}else{hi=mid-1}
            }lo
        };b.skip(words*width)?;
    }Ok(())
}
fn comments(h:&[u8])->Result<()>{
    let mut r=h;
    fn pop(r:&mut &[u8])->Result<usize>{let (n,tail)=r.split_at_checked(4).ok_or_else(||bad("short Vorbis comment length"))?;
        *r=tail;Ok(u32::from_le_bytes(n.try_into().unwrap())as usize)}
    fn string(r:&mut &[u8])->Result<()>{let n=pop(r)?;*r=r.get(n..).ok_or_else(||bad("truncated Vorbis comment"))?;Ok(())}
    string(&mut r)?;let n=pop(&mut r)?;if n>1024{return Err(cap("Vorbis comment count"))}
    for _ in 0..n{string(&mut r)?}if r!=[1]{return Err(bad("invalid Vorbis comment framing"))}Ok(())
}
struct Config{extra:Vec<u8>,rate:u32,ch:usize,max:usize}
impl Config{
    fn parse(h:&[u8])->Result<Self>{
        if h.len()>MAX_HEADER{return Err(cap("Vorbis headers too large"))}
        if h.first()!=Some(&2){return Err(bad("expected three Xiph-laced Vorbis headers"))}
        let mut pos=1;let mut lens=[0;2];
        for n in &mut lens{loop{let v=*h.get(pos).ok_or_else(||bad("truncated Xiph lacing"))?;pos+=1;*n+=usize::from(v);if v!=255{break}}}
        let (id,tail)=h[pos..].split_at_checked(lens[0]).ok_or_else(||bad("truncated Vorbis identification"))?;
        let (comment,setup)=tail.split_at_checked(lens[1]).ok_or_else(||bad("truncated Vorbis comments"))?;
        if id.len()!=30||!id.starts_with(b"\x01vorbis")||!comment.starts_with(b"\x03vorbis")||!setup.starts_with(b"\x05vorbis"){
            return Err(bad("Vorbis header order/size mismatch"))}
        if id[7..11]!=[0;4]||id[29]!=1{return Err(no("requires Vorbis I framing"))}
        let (a,b)=(id[28]&15,id[28]>>4);if !(6..=13).contains(&a)||b<a||b>13{return Err(bad("invalid Vorbis block sizes"))}
        let rate=u32::from_le_bytes(id[12..16].try_into().unwrap());let ch=usize::from(id[11]);
        if !(8000..=192000).contains(&rate)||!(1..=2).contains(&ch){return Err(no("Vorbis rate/channels outside profile"))}
        comments(&comment[7..])?;books(&setup[7..])?;
        let mut extra=id.to_vec();extra.extend_from_slice(setup);
        Ok(Self{extra,rate,ch,max:1<<(b-1)})
    }
    fn probe(cfg:&OpenConfig)->Option<Self>{
        let s=cfg.stream();
        if cfg.direction()!=Direction::Decode||cfg.threads()!=1||cfg.options().is_some()||s.kind()!=MediaKind::Audio
            ||s.codec_name()!="vorbis"||s.codec_tag().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){return None}
        let p=s.params()?;let MediaParams::Audio(a)=&p.media else{return None};let c=Self::parse(s.extradata()?.as_slice()).ok()?;
        if p.coding!=Default::default()||a.sample_id!=Some(SampleId::F32Le)||a.packing!=Some(SamplePacking::Interleaved)
            ||a.sample_rate_hz!=Some(c.rate)||a.channels!=Some(c.ch as u16)||s.time_base()!=Some(TimeBase::new(1,c.rate).ok()?){return None}Some(c)
    }
    fn decoder(&self)->Result<VorbisDecoder>{
        let mut cp=CodecParameters::new();cp.for_codec(CODEC_TYPE_VORBIS).with_sample_rate(self.rate).with_extra_data(self.extra.clone().into_boxed_slice());
        catch_unwind(AssertUnwindSafe(||VorbisDecoder::try_new(&cp,&DecoderOptions::default()))).map_err(|_|bad("invalid Vorbis setup"))?
            .map_err(|_|bad("unsupported or malformed Vorbis setup"))
    }
}
struct Session{d:VorbisDecoder,c:Config,budget:MemoryBudget,out:Option<Frame>,end:bool,first:bool,next:Option<i64>}
impl CodecBackend<Packet,Frame> for Session{
    fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
        if self.end{return Err(MediaError::new(ErrorKind::InvalidState,"Vorbis ingress closed"))}
        if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
        let s=p.payload().as_slice();if s.len()>MAX_PACKET{return Err(cap("Vorbis packet too large"))}
        if s.first().is_none_or(|v|v&1!=0){return Err(bad("expected complete Vorbis audio packet"))}
        let base=TimeBase::new(1,self.c.rate)?;
        if p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty(){return Err(no("Vorbis rejects trim/annotations and marked packets"))}
        if p.pts().is_some_and(|v|v.base()!=base)||p.dts().is_some()&&p.dts()!=p.pts()
            ||p.duration().is_some_and(|v|v.base()!=base||v.ticks()<0||v.ticks()>self.c.max as i64){return Err(no("Vorbis timing outside sample-clock profile"))}
        if self.next.zip(p.pts()).is_some_and(|(t,v)|t!=v.ticks()){return Err(no("Vorbis discontinuity requires reset"))}
        let pkt=Wire::new_from_slice(0,0,0,s);let c=&self.c;
        let (n,frame)=catch_unwind(AssertUnwindSafe(||->Result<_>{
            let pcm=self.d.decode(&pkt).map_err(|_|bad("Vorbis packet decode failed"))?;
            let AudioBufferRef::F32(a)=pcm else{return Err(bad("unexpected Vorbis sample format"))};
            let n=a.frames();if a.spec().rate!=c.rate||a.spec().channels.count()!=c.ch||n>c.max||(n==0)!=self.first{return Err(bad("Vorbis overlap geometry mismatch"))}
            let dur=Timestamp::new(n as i64,base);
            if p.duration().is_some_and(|x|x!=dur){return Err(no("Vorbis trim/declared duration differs from complete overlap length"))}
            if n==0{return Ok((n,None))}
            let size=n*c.ch*4;if size>self.budget.limit().saturating_sub(self.budget.used()){return Err(cap("Vorbis decoded output quota"))}
            let mut v=Vec::with_capacity(size);for t in 0..n{for ch in 0..c.ch{let x=a.chan(ch)[t];
                if !x.is_finite(){return Err(bad("non-finite Vorbis PCM"))}v.extend_from_slice(&x.to_le_bytes())}}
            let desc=AudioDesc{rate:c.rate,channels:if c.ch==1{ChannelLayout::Mono}else{ChannelLayout::Stereo},samples_per_channel:n,packing:PcmLayout::Interleaved};
            Ok((n,Some(Frame::Audio(AudioFrame::with_typed_annotations(p.stream(),p.epoch(),p.pts(),desc,SampleId::F32Le,
                SharedBytes::copy_from_slice(&self.budget,&v)?,FrameAnnotations::new(Some(dur),Default::default())?)?))))
        })).map_err(|_|bad("invalid Vorbis synthesis data"))??;
        self.next=p.pts().map(|t|t.ticks()).or(self.next).map(|t|t.checked_add(n as i64).ok_or_else(||bad("Vorbis clock overflow"))).transpose()?;
        self.first=false;self.out=frame;Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self)->Result<PullOutcome<Frame>>{Ok(match self.out.take(){Some(f)=>PullOutcome::Item(f),None if self.end=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
    fn finish(&mut self)->Result<()>{self.end=true;Ok(())}
    fn discard(&mut self,_:Epoch)->Result<()>{self.d=self.c.decoder()?;self.out=None;self.first=true;self.end=false;self.next=None;Ok(())}
}
struct Native(MemoryBudget);
impl DecodeFactory for Native{
    fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if Config::probe(c).is_some(){Support::Supported}else{Support::Unsupported})}
    fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{let c=Config::probe(c).ok_or_else(||no("unsupported Vorbis descriptor"))?;
        Ok(Box::new(Session{d:c.decoder()?,c,budget:self.0.clone(),out:None,end:false,first:true,next:None}))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
    b.register(Capability::new("symphonia.vorbis.decode".into(),"vorbis".into(),vec![],MediaKind::Audio,Operation::Decode,Provider::NativeRust,
        "0.5.5".into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone()))))?;Ok(())
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn headers_enforce_lacing_signature_and_comment_boundaries(){
        assert!(Config::parse(&[2,255]).is_err());assert!(Config::parse(&[2,30,99,1]).is_err());
        assert!(comments(&[0,0,0,0,0,0,0,0,1]).is_ok());
        assert!(comments(&[0,0,0,0,0,0,0,0,0]).is_err());
        assert!(comments(&[0,0,0,0,0,0,0,0,1,1]).is_err());
        assert!(comments(&[255,255,255,255]).is_err());
    }
    #[test]fn compact_hostile_codebook_bound_precedes_backend(){
        // 1 book, sync, 1 dimension, 0xffffff entries.
        assert_eq!(books(&[0,0x42,0x43,0x56,1,0,255,255,255]).unwrap_err().kind,ErrorKind::ResourceLimit);
    }
    // Minimal legal Vorbis I configuration: a complete scalar codebook,
    // floor 1, empty residue range and one short-block mode. An audio
    // packet without a floor decodes to silence, but still exercises lapping.
    fn silence_config()->Vec<u8>{
        let mut id=b"\x01vorbis".to_vec();id.extend_from_slice(&0u32.to_le_bytes());id.push(1);
        id.extend_from_slice(&48000u32.to_le_bytes());id.extend_from_slice(&[0;12]);id.extend_from_slice(&[0x66,1]);
        let mut comment=b"\x03vorbis".to_vec();comment.extend_from_slice(&[0,0,0,0,0,0,0,0,1]);
        let mut setup=b"\x05vorbis".to_vec();let mut pos=setup.len()*8;
        let mut put=|val:u32,n:usize|{for i in 0..n{if pos%8==0{setup.push(0)}
            setup[pos/8]|=(((val>>i)&1)as u8)<<(pos%8);pos+=1;}};
        for (v,n) in [
            (0,8),(0x564342,24),(1,16),(2,24),(0,1),(0,1),(0,5),(0,5),(0,4),
            (0,6),(0,16), // one no-op transform
            (0,6),(1,16),(0,5),(0,2),(6,4), // floor 1
            (0,6),(1,16),(0,24),(0,24),(0,24),(0,6),(0,8),(0,3),(0,1),
            (0,6),(0,16),(0,1),(0,1),(0,2),(0,8),(0,8),(0,8), // mapping
            (0,6),(0,1),(0,16),(0,16),(0,8),(1,1)
        ]{put(v,n)}
        let mut h=vec![2,id.len()as u8,comment.len()as u8];h.extend(id);h.extend(comment);h.extend(setup);h
    }
    fn silence_session()->Session{
        let c=Config::parse(&silence_config()).unwrap();
        Session{d:c.decoder().unwrap(),c,budget:MemoryBudget::new(1024),out:None,end:false,first:true,next:None}
    }
    fn packet(epoch:u64,pt:Option<i64>,dur:Option<i64>)->Packet{
        let b=TimeBase::new(1,48000).unwrap();let ts=|n|Timestamp::new(n,b);
        Packet::new(fm_core::StreamId(1),Epoch(epoch),SharedBytes::copy_from_slice(&MemoryBudget::new(1),&[0]).unwrap(),
            fm_core::packet::PacketHeader{pts:pt.map(ts),duration:dur.map(ts),..Default::default()},Default::default()).unwrap()
    }
    #[test]fn real_silent_synthesis_prime_unknown_clock_finish_and_reset(){
        let mut d=silence_session();assert!(matches!(d.submit(&packet(0,Some(-32),Some(0))).unwrap(),SubmitStatus::Accepted));
        assert!(matches!(d.receive().unwrap(),PullOutcome::NeedInput));
        let p=packet(0,None,None);d.submit(&p).unwrap();assert!(matches!(d.submit(&p).unwrap(),SubmitStatus::NeedOutput));
        let PullOutcome::Item(Frame::Audio(a))=d.receive().unwrap()else{panic!("missing lapped frame")};
        assert_eq!(a.desc().samples_per_channel,32);assert_eq!(a.bytes(),&[0;128]);assert_eq!(Frame::Audio(a).pts(),None);
        d.finish().unwrap();assert!(matches!(d.receive().unwrap(),PullOutcome::Eof));d.discard(Epoch(1)).unwrap();
        d.submit(&packet(1,None,None)).unwrap();assert!(matches!(d.receive().unwrap(),PullOutcome::NeedInput));
        d.submit(&packet(1,Some(-5),Some(32))).unwrap();let PullOutcome::Item(f)=d.receive().unwrap()else{panic!()};
        assert_eq!(f.pts().unwrap().ticks(),-5);assert!(d.submit(&packet(1,Some(28),Some(32))).is_err());
    }
    #[test]fn priming_anchor_survives_zero_frames_and_is_cleared_on_reset(){
        let mut d=silence_session();d.submit(&packet(0,Some(-7),Some(0))).unwrap();
        assert_eq!(d.submit(&packet(0,Some(-6),Some(32))).unwrap_err().kind,ErrorKind::Unsupported);
        d.discard(Epoch(1)).unwrap();d.submit(&packet(1,Some(12),Some(0))).unwrap();
        d.submit(&packet(1,Some(12),Some(32))).unwrap();let PullOutcome::Item(f)=d.receive().unwrap()else{panic!()};
        assert_eq!(f.pts().unwrap().ticks(),12);
        d.discard(Epoch(2)).unwrap();d.submit(&packet(2,None,None)).unwrap();d.submit(&packet(2,Some(-9),None)).unwrap();
    }
    #[test]fn trimmed_duration_does_not_silently_discard_overlap_samples(){
        let mut d=silence_session();d.submit(&packet(0,None,Some(0))).unwrap();
        assert_eq!(d.submit(&packet(0,None,Some(31))).unwrap_err().kind,ErrorKind::Unsupported);
    }
}
