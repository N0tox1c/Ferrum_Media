//! QuickTime Animation temporal encoding: fixed eight-frame GOP, literal
//! changed spans, skipped unchanged spans, leading/trailing omitted scanlines,
//! repeat samples. Pixel bytes are exact, including RGB under zero alpha.
use crate::video::{VideoShape,copy_tight,canonical_frame};
use crate::qtrle_temporal57::{clock,config_direction,cfg,PROFILE};
use fm_core::{Epoch,Frame,MemoryBudget,Packet,SharedBytes,StreamId,Timestamp,MediaError,ErrorKind,Result};
use fm_core::codec::{Encoder,PullOutcome,PushOutcome,SubmitStatus};
use fm_core::provider::{CatalogBuilder,Direction,Factory,OpenConfig,Support,EncodeFactory,Instance};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,EncodeBackend};
use fm_core::packet::{PacketFlags,PacketHeader};
use fm_core::layout::PixelId;
pub const ID:&str="native.qtrle.rgb-argb-temporal.encode";
const GOP:usize=8;
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"qtrle temporal encoder input")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"qtrle temporal encoder lifecycle")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"qtrle temporal encoder bounds")}
pub fn delta(s:VideoShape,raw:&[u8],prev:&[u8])->Result<Vec<u8>>{
 let n=s.bytes()?;if raw.len()!=n||prev.len()!=n{return Err(bad())}let c=match s.format{PixelId::Rgb24=>3,PixelId::Rgba8=>4,_=>return Err(bad())};
 if raw==prev{return Ok(vec![0,0,0,7,0,0,0])}
 let w=s.width as usize;let h=s.height as usize;let row=w*c;
 let changed=|y:usize|raw[y*row..(y+1)*row]!=prev[y*row..(y+1)*row];
 let first=(0..h).find(|&y|changed(y)).ok_or_else(bad)?;
 let last=(first..h).rfind(|&y|changed(y)).ok_or_else(bad)?;
 let bound=15+n+2*w*h+2*h;if bound>crate::MAX_CODED_VIDEO_BYTES{return Err(cap())}
 let mut out=Vec::new();out.try_reserve_exact(bound).map_err(|_|cap())?;
 out.extend_from_slice(&[0,0,0,0,0,8]);for x in [first,0,last-first+1,0]{out.extend_from_slice(&(x as u16).to_be_bytes())}
 for y in first..=last{
  let same=|x:usize|{let a=y*row+x*c;raw[a..a+c]==prev[a..a+c]};
  let leading=(0..w).take_while(|&x|same(x)).count().min(254);
  let mut x=leading;out.push((leading+1) as u8);
  while x<w{
   if same(x){
    let k=(x..w).take_while(|&i|same(i)).count();
    if x+k==w{break}
    let mut left=k;while left>0{let a=left.min(254);out.extend_from_slice(&[0,(a+1)as u8]);left-=a}x+=k;
   }else{
    let k=(x..w).take(127).take_while(|&i|!same(i)).count();
    out.push(k as u8);
    for p in raw[y*row+x*c..y*row+(x+k)*c].chunks_exact(c){if c==4{out.push(p[3]);out.extend_from_slice(&p[..3])}else{out.extend_from_slice(p)}}
    x+=k;
   }
  }
  out.push(255);
 }
 out.push(0);let len=(out.len()as u32).to_be_bytes();out[..4].copy_from_slice(&len);Ok(out)
}
fn shape(c:&OpenConfig)->Option<VideoShape>{let s=config_direction(c,Direction::Encode)?;(15+s.bytes().ok()?+2*s.width as usize*s.height as usize+2*s.height as usize<=crate::MAX_CODED_VIDEO_BYTES).then_some(s)}
struct Native(MemoryBudget);
struct Backend{shape:VideoShape,budget:MemoryBudget,prior:Option<SharedBytes>,pending:Option<Packet>,end:bool,next:Option<i64>,count:usize}
impl CodecBackend<Frame,Packet> for Backend{
 fn submit(&mut self,f:&Frame)->Result<SubmitStatus>{
  if self.end{return Err(state())}if self.pending.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let Frame::Video(v)=f else{return Err(bad())};
  let t=f.pts().ok_or_else(bad)?;if t.base()!=clock()||f.duration()!=Some(Timestamp::new(1,clock()))||self.next.is_some_and(|x|x!=t.ticks())||v.presentation().is_some()||v.desc().color!=crate::video::color_for("qtrle")||!f.annotations().metadata().is_empty()||!f.annotations().side_data().is_empty(){return Err(bad())}
  if self.count>=512{return Err(cap())}let next=t.ticks().checked_add(1).ok_or_else(bad)?;
  let raw=copy_tight(v,self.shape)?;let key=self.count%GOP==0;
  let b=if key{crate::lossless_video08::encode(self.shape,&raw)?}else{delta(self.shape,&raw,self.prior.as_ref().ok_or_else(state)?.as_slice())?};
  let p=Packet::new(f.stream(),f.epoch(),SharedBytes::copy_from_slice(&self.budget,&b)?,PacketHeader{pts:f.pts(),dts:f.pts(),duration:f.duration(),flags:PacketFlags{key,..Default::default()},..Default::default()},Default::default())?;
  let prior=SharedBytes::copy_from_slice(&self.budget,&raw)?;
  self.prior=Some(prior);self.pending=Some(p);self.next=Some(next);self.count+=1;Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Packet>>{Ok(match self.pending.take(){Some(p)=>PullOutcome::Item(p),None if self.end=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.end=true;self.prior=None;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{self.prior=None;self.pending=None;self.end=false;self.next=None;self.count=0;Ok(())}
}
impl EncodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if shape(c).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<EncodeBackend>>{let s=shape(c).ok_or_else(bad)?;Ok(Box::new(Backend{shape:s,budget:self.0.clone(),prior:None,pending:None,end:false,next:None,count:0}))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{b.register(Capability::new(ID.into(),"qtrle".into(),vec![],MediaKind::Video,Operation::Encode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Encode(Box::new(Native(budget.clone()))))?;Ok(())}
fn frame(b:&MemoryBudget,s:VideoShape,epoch:u64,t:i64,raw:&[u8])->Result<Frame>{canonical_frame(s,"qtrle",StreamId(0),Epoch(epoch),Some(Timestamp::new(t,clock())),Some(Timestamp::new(1,clock())),SharedBytes::copy_from_slice(b,raw)?)}
fn pull(e:&mut impl Encoder,epoch:u64,t:i64,key:bool,out:&mut Vec<u8>)->Result<()>{
 let PullOutcome::Item(p)=e.pull()? else{return Err(state())};if p.stream()!=StreamId(0)||p.epoch()!=Epoch(epoch)||p.pts()!=Some(Timestamp::new(t,clock()))||p.dts()!=p.pts()||p.duration()!=Some(Timestamp::new(1,clock()))||p.flags().key!=key{return Err(state())}
 let b=p.payload().as_slice();if out.len()+b.len()>64*1024*1024{return Err(cap())}out.try_reserve(b.len()).map_err(|_|cap())?;out.extend_from_slice(b);Ok(())
}
pub fn fixture(s:VideoShape,raw:&[u8])->Result<Vec<u8>>{
 let n=s.bytes()?;if raw.is_empty()||raw.len()%n!=0||raw.len()/n>512{return Err(bad())}
 let budget=MemoryBudget::new(96*1024*1024);let cat=crate::catalog(&budget)?;let config=cfg(s,PROFILE,Direction::Encode)?;let sel=cat.select(&config)?;if sel.capability().id()!=ID||cat.select(&cfg(s,"bad",Direction::Encode)?).is_ok(){return Err(state())}
 let Instance::Encode(mut e)=sel.open()?.instance else{return Err(state())};
 let mut out=Vec::new();
 for(i,r)in raw.chunks_exact(n).enumerate(){
  let t=i as i64-5;let f=frame(&budget,s,0,t,r)?;
  if i>0{
   let PushOutcome::NeedOutput(f)=e.push(f).map_err(|x|x.error)? else{return Err(state())};
   pull(&mut e,0,t-1,(i-1)%GOP==0,&mut out)?;
   if !matches!(e.push(f).map_err(|x|x.error)?,PushOutcome::Accepted){return Err(state())}
  }else if !matches!(e.push(f).map_err(|x|x.error)?,PushOutcome::Accepted){return Err(state())}
 }
 let i=raw.len()/n-1;e.finish()?;pull(&mut e,0,i as i64-5,i%GOP==0,&mut out)?;
 if !matches!(e.pull()?,PullOutcome::Eof){return Err(state())}
 e.reset(Epoch(1))?;
 if !matches!(e.push(frame(&budget,s,1,77,&raw[..n])?).map_err(|x|x.error)?,PushOutcome::Accepted){return Err(state())}
 let mut rec=Vec::new();pull(&mut e,1,77,true,&mut rec)?;
 if crate::lossless_video08::decode(&rec,s)?!=raw[..n]{return Err(state())}
 if e.push(frame(&budget,s,1,79,&raw[..n])?).is_ok(){return Err(state())}
 Ok(out)
}
#[cfg(test)]mod tests{use super::*;#[test]fn far_skip_and_repeat(){let s=VideoShape{width:600,height:3,format:PixelId::Rgba8};let a=vec![0;s.bytes().unwrap()];let mut b=a.clone();b[4*599]=99;let d=delta(s,&b,&a).unwrap();assert_eq!(crate::qtrle_temporal57::decode(s,&d,Some(&a)).unwrap(),b);assert_eq!(delta(s,&a,&a).unwrap().len(),7);}}
