//! Closed-GOP low-delay 8-bit VP9 encoder; scoped to the same fixed clock.
use super::*;
use fm_core::provider::EncodeFactory;
use fm_core::session::EncodeBackend;
use rusty_vp9::{Vp9Encoder,Vp9EncoderConfig};
const ENC_ID:&str="rusty_vp9.vp9.sequence.encode";
const GOP:usize=8;
fn internal(m:&'static str)->MediaError{MediaError::new(ErrorKind::Internal,m)}
fn shape_for(c:&OpenConfig)->Option<VideoShape>{
    let s=c.stream();
    if c.direction()!=Direction::Encode||c.threads()!=1||c.options().is_some()||s.kind()!=MediaKind::Video||
       s.codec_name()!="vp9"||s.time_base()!=Some(clock())||s.extradata().is_some()||s.codec_tag().is_some()||
       !s.metadata().is_empty()||!s.side_data().is_empty(){return None}
    let p=s.params()?;if p.coding!=Default::default(){return None}
    let MediaParams::Video(v)=&p.media else{return None};
    if v.nominal_fps!=FrameRate::new(25,1).ok(){return None}
    let z=v.coded?;let shape=VideoShape{width:z.width,height:z.height,format:v.pixel_id?};
    (shape.format==PixelId::Yuv420p8&&profile(shape)).then_some(shape)
}

fn context(_:VideoShape,_:&MemoryBudget)->Result<Vp9Encoder>{
 let mut e=Vp9Encoder::default();e.configure(&Vp9EncoderConfig{qindex:Some(1),lag:Some(0),dispatch_budget_ms:Some(0.),two_pass:false,speed:Some(0),keyframe_interval:Some(GOP as u32),chain:Some(true),..Default::default()}).map_err(|_|internal("VP9 encoder initialization"))?;Ok(e)
}
fn preflight(s:VideoShape,b:&MemoryBudget)->Result<()>{if s.bytes()?+MAX_PACKET>b.limit().saturating_sub(b.used()){return Err(limit("VP9 encoder input/output quota"))}Ok(())}
struct Native(MemoryBudget);
struct Session{
    shape:VideoShape,budget:MemoryBudget,enc:Vp9Encoder,pending:Option<Packet>,
    origin:Option<(StreamId,Epoch,i64)>,sent:usize,ended:bool,failed:bool,
}
impl Session{
    fn new(shape:VideoShape,budget:MemoryBudget)->Result<Self>{
        Ok(Self{shape,enc:context(shape,&budget)?,budget,pending:None,origin:None,sent:0,ended:false,failed:false})
    }
}
impl EncodeFactory for Native{
    fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if shape_for(c).is_some(){Support::Supported}else{Support::Unsupported})}
    fn open(&self,c:&OpenConfig)->Result<Box<EncodeBackend>>{
        Ok(Box::new(Session::new(shape_for(c).ok_or_else(||unsupported("unsupported VP9 sequence configuration"))?,self.0.clone())?))
    }
}
impl CodecBackend<Frame,Packet> for Session{
    fn submit(&mut self,f:&Frame)->Result<SubmitStatus>{
        if self.failed||self.ended{return Err(state("VP9 sequence sealed or failed"))}
        if self.pending.is_some(){return Ok(SubmitStatus::NeedOutput)}
        if self.sent>=MAX_FRAMES{return Err(limit("VP9 sequence frame cap"))}
        let Frame::Video(v)=f else{return Err(unsupported("VP9 sequence requires CPU video"))};
        if v.presentation().is_some()||v.desc().color!=crate::video::color_for("vp9")||
           !f.annotations().side_data().is_empty()||!f.annotations().metadata().is_empty(){
            return Err(unsupported("VP9 sequence cannot signal frame attributes"))
        }
        let pts=f.pts().ok_or_else(||unsupported("VP9 sequence requires known PTS"))?;
        if pts.base()!=clock()||f.duration()!=Some(Timestamp::new(1,clock())){
            return Err(unsupported("VP9 sequence requires exact 25fps packet clock"))
        }
        let identity=self.origin.unwrap_or((f.stream(),f.epoch(),pts.ticks()));
        let wanted=identity.2.checked_add(self.sent as i64).ok_or_else(||limit("VP9 sequence PTS overflow"))?;
        if identity.0!=f.stream()||identity.1!=f.epoch()||pts.ticks()!=wanted{
            return Err(unsupported("VP9 sequence timestamp/identity discontinuity requires reset"))
        }
        wanted.checked_add(1).ok_or_else(||limit("VP9 sequence duration endpoint overflow"))?;
        preflight(self.shape,&self.budget)?;
        let raw=copy_tight(v,self.shape)?;
        let (w,h)=(self.shape.width as usize,self.shape.height as usize);
        let (y,uv)=raw.split_at(w*h);let(u,v)=uv.split_at(w*h/4);

        self.failed=true;
        let got=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||->Result<_>{
        self.enc.push_frame([y,u,v],[w,w/2,w/2],w as u32,h as u32).map_err(|_|internal("VP9 encode failed"))?;
        let p=self.enc.next_packet().map_err(|_|internal("VP9 missing packet"))?;
        if !matches!(self.enc.next_packet(),Err(Error::Again)){return Err(internal("VP9 extra packet"))} Ok(p)
        })).map_err(|_|internal("VP9 encode panic"))??;
        let bytes=got.data;let(key,_)=header(&bytes,self.shape,if self.sent==0{0}else{255})?;
        if key!=(self.sent%GOP==0)||key!=got.keyframe||got.pts.is_some(){return Err(internal("VP9 encoder GOP/PTS mismatch"))}
        let packet=Packet::new(f.stream(),f.epoch(),SharedBytes::copy_from_slice(&self.budget,&bytes)?,
            PacketHeader{pts:Some(pts),dts:Some(pts),duration:Some(Timestamp::new(1,clock())),
              flags:PacketFlags{key,..Default::default()},..Default::default()},Default::default())?;
        self.pending=Some(packet);self.origin=Some(identity);self.sent+=1;self.failed=false;Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self)->Result<PullOutcome<Packet>>{
        if self.failed{return Err(state("VP9 sequence failed; reset required"))}
        Ok(match self.pending.take(){Some(p)=>PullOutcome::Item(p),None if self.ended=>PullOutcome::Eof,None=>PullOutcome::NeedInput})
    }
    fn finish(&mut self)->Result<()>{
        if self.ended||self.failed{return Err(state("VP9 sequence sealed or failed"))}
        self.failed=true;

        self.enc.flush(); if !matches!(self.enc.next_packet(),Err(Error::Eof)){return Err(internal("VP9 unexpected tail"))}
        self.ended=true;self.failed=false;Ok(())
    }
    fn discard(&mut self,_:Epoch)->Result<()>{
        self.pending=None;
        self.enc=context(self.shape,&self.budget)?;
        self.origin=None;self.sent=0;self.ended=false;self.failed=false;Ok(())
    }
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
    b.register(Capability::new(ENC_ID.into(),"vp9".into(),vec![],MediaKind::Video,Operation::Encode,
        Provider::NativeRust,"0.4.0".into(),0,Availability::DeclaredAvailable)?,Factory::Encode(Box::new(Native(budget.clone()))))?;
    Ok(())
}
fn fixture_config(s:VideoShape,rate:Option<FrameRate>)->Result<OpenConfig>{
    use fm_core::params::{CodecParams,CodedSize,VideoParams};
    use fm_core::provider::BackendPolicy;
    use fm_core::stream::StreamOptions;
    OpenConfig::new(fm_core::StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Video,"vp9",StreamOptions{
        time_base:Some(clock()),params:Some(CodecParams{media:MediaParams::Video(VideoParams{
            coded:Some(CodedSize{width:s.width,height:s.height}),pixel_id:Some(s.format),nominal_fps:rate}),coding:Default::default()}),..Default::default()})?,
            Direction::Encode,BackendPolicy::Exact(Provider::NativeRust),1)
}
pub fn fixture_encode(w:u32,h:u32,count:usize,input:&[u8])->Result<Vec<u8>>{
    use fm_core::codec::{Encoder,PushOutcome};
    use fm_core::provider::Instance;
    let s=VideoShape{width:w,height:h,format:PixelId::Yuv420p8};
    if !profile(s)||!(1..=MAX_FRAMES).contains(&count){return Err(unsupported("VP9 sequence fixture shape/count"))}
    let extent=s.bytes()?;
    if extent.checked_mul(count)!=Some(input.len()){return Err(unsupported("VP9 sequence fixture raw extent"))}
    let budget=MemoryBudget::new(16*1024*1024);
    let cat=crate::catalog(&budget)?;let c=fixture_config(s,FrameRate::new(25,1).ok())?;
    let selected=cat.select(&c)?;if selected.capability().id()!=ENC_ID{return Err(internal("wrong VP9 encoder"))} let Instance::Encode(mut enc)=selected.open()?.instance else{return Err(internal("VP9 sequence encoder missing"))};
    let mut out=Vec::new();
    for (i,pixels) in input.chunks_exact(extent).enumerate(){
        let pts=Timestamp::new(i as i64,clock());
        let f=crate::video::canonical_frame(s,"vp9",StreamId(0),Epoch(0),Some(pts),Some(Timestamp::new(1,clock())),
            SharedBytes::copy_from_slice(&budget,pixels)?)?;
        if !matches!(enc.push(f).map_err(|e|e.error)?,PushOutcome::Accepted){return Err(internal("VP9 sequence input unexpectedly blocked"))}
        let PullOutcome::Item(p)=enc.pull()? else{return Err(internal("VP9 sequence missing immediate AU"))};
        if p.pts()!=Some(pts)||p.dts()!=Some(pts)||p.duration()!=Some(Timestamp::new(1,clock()))||p.flags().key!=(i%GOP==0){
            return Err(internal("VP9 sequence packet timing/flags mismatch"))
        }
        if out.len().checked_add(p.payload().len()).map_or(true,|n|n>MAX_FRAMES*MAX_PACKET){return Err(limit("VP9 sequence output extent cap"))}
        out.try_reserve(4+p.payload().len()).map_err(|_|limit("VP9 sequence fixture output allocation"))?;
        out.extend_from_slice(&(p.payload().len() as u32).to_be_bytes());out.extend_from_slice(p.payload().as_slice());
        if !matches!(enc.pull()?,PullOutcome::NeedInput){return Err(internal("VP9 sequence unexpected output count"))}
    }
    enc.finish()?;
    if !matches!(enc.pull()?,PullOutcome::Eof){return Err(internal("VP9 sequence unexpected flush data"))}
    Ok(out)
}
#[cfg(test)]
mod tests{
 use super::*;
 fn s()->VideoShape{VideoShape{width:16,height:16,format:PixelId::Yuv420p8}}
 #[test]fn encoder_backpressure_and_reset(){
 let b=MemoryBudget::new(4*1024*1024);let mut e=Session::new(s(),b.clone()).unwrap();
 let make=|i:i64,ep:u64|canonical_frame(s(),"vp9",StreamId(2),Epoch(ep),Some(Timestamp::new(i,clock())),Some(Timestamp::new(1,clock())),SharedBytes::copy_from_slice(&b,&[128u8;384]).unwrap()).unwrap();
 e.submit(&make(-2,3)).unwrap();assert!(matches!(e.submit(&make(-1,3)).unwrap(),SubmitStatus::NeedOutput));
 let PullOutcome::Item(p)=e.receive().unwrap()else{panic!()};assert!(p.flags().key);
 assert!(e.submit(&make(0,3)).is_err());e.submit(&make(-1,3)).unwrap();e.finish().unwrap();
 let PullOutcome::Item(p)=e.receive().unwrap()else{panic!()};assert!(!p.flags().key);assert_eq!(p.pts().unwrap().ticks(),-1);
 assert!(matches!(e.receive().unwrap(),PullOutcome::Eof));e.discard(Epoch(4)).unwrap();
 e.submit(&make(0,4)).unwrap();let PullOutcome::Item(p)=e.receive().unwrap()else{panic!()};assert!(p.flags().key);
 }
 #[test]fn actual_catalog_roundtrip_closed_gop(){
 let shape=s();let n=9;let pixels:Vec<_>=(0..384*n).map(|i|(16+(i%16+i/384)%60)as u8).collect();
 let stream=fixture_encode(16,16,n,&pixels).unwrap();let mut tail=&stream[..];
 for i in 0..n{let len=u32::from_be_bytes(tail[..4].try_into().unwrap())as usize;let data=&tail[4..4+len];
 assert_eq!(header(data,shape,if i==0{0}else{255}).unwrap().0,i%GOP==0);tail=&tail[4+len..];}
 assert!(tail.is_empty());let seen=super::super::fixture_decode(16,16,n,&stream).unwrap();
 assert_eq!(seen.len(),pixels.len());assert!(seen.iter().zip(pixels).all(|(a,b)|a.abs_diff(b)<=20));
 }
}
