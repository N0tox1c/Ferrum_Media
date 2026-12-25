//! Native-only CamStudio CSCD LZO1X encoder (FFmpeg 9.1 has no CSCD encoder).
//! Deterministic greedy last-position hash matching (M3, 16KiB distance),
//! bounded LZO1X literal blocks/tails, and modular BGR24 frame residuals.
//! Fixed GOP8 refresh; DWORD rows bottom-up with deterministic zero padding.
use crate::video::{VideoShape,canonical_frame,copy_tight};
use crate::cscd_temporal61::{clock,config_direction,cfg,PROFILE};
use fm_core::{Epoch,Frame,MemoryBudget,Packet,SharedBytes,StreamId,Timestamp,MediaError,ErrorKind,Result};
use fm_core::codec::{Encoder,PullOutcome,PushOutcome,SubmitStatus};
use fm_core::provider::{CatalogBuilder,Direction,Factory,OpenConfig,Support,EncodeFactory,Instance};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,EncodeBackend};
use fm_core::packet::{PacketFlags,PacketHeader};
const ID:&str="native.cscd.lzo-bgr24-temporal.encode";
const GOP:usize=8;
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"CSCD encoder input")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"CSCD encoder lifecycle")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"CSCD encoder bounds")}
fn ext(out:&mut Vec<u8>,mut n:usize){while n>255{out.push(0);n-=255}out.push(n as u8)}
fn literal(out:&mut Vec<u8>,b:&[u8],initial:bool,tail:Option<usize>)->Result<()>{
 let n=b.len();if n==0{return Ok(())}
 if initial&&n<=238{out.push((17+n)as u8)}
 else if !initial&&n<4{let t=tail.ok_or_else(state)?;out[t]|=n as u8}
 else if n<=18{out.push((n-3)as u8)}
 else{out.push(0);ext(out,n-18)}
 out.extend_from_slice(b);Ok(())
}
fn hash(b:&[u8])->usize{let n=u32::from_le_bytes(b[..4].try_into().unwrap());(n.wrapping_mul(0x9e3779b1)>>16)as usize}
fn lzo(raw:&[u8])->Result<Vec<u8>>{
 if raw.len()<4{return Err(bad())}
 let bound=raw.len()+raw.len()/255+32;if bound>crate::MAX_CODED_VIDEO_BYTES{return Err(cap())}
 let mut out=Vec::new();out.try_reserve_exact(bound).map_err(|_|cap())?;
 let mut table=Vec::new();table.try_reserve_exact(65536).map_err(|_|cap())?;table.resize(65536,usize::MAX);
 let(mut i,mut anchor,mut tail)=(0,0,None);
 while i+4<=raw.len(){
  let h=hash(&raw[i..]);let before=table[h];table[h]=i;
  let mut n=0;if i>=4&&before<i&&i-before<=16384&&raw[before..before+4]==raw[i..i+4]{n=4;while i+n<raw.len()&&raw[before+n]==raw[i+n]{n+=1}}
  if n<6{i+=1;continue}
  literal(&mut out,&raw[anchor..i],tail.is_none(),tail)?;
  if n<=33{out.push((32+n-2)as u8)}else{out.push(32);ext(&mut out,n-33)}
  tail=Some(out.len());out.extend_from_slice(&(((i-before-1)<<2)as u16).to_le_bytes());
  let end=i+n;for j in i+1..end.min(raw.len()-3){table[hash(&raw[j..])]=j}
  i=end;anchor=end;
 }
 literal(&mut out,&raw[anchor..],tail.is_none(),tail)?;
 out.extend_from_slice(&[17,0,0]);if out.len()>bound{return Err(cap())}Ok(out)
}
pub fn encode(s:VideoShape,raw:&[u8],prior:Option<&[u8]>,key:bool)->Result<Vec<u8>>{
 if !crate::cscd60::supported(s)||raw.len()!=s.bytes()?||(!key&&prior.map_or(true,|x|x.len()!=raw.len())){return Err(bad())}
 let row=s.width as usize*3;let stride=row.div_ceil(4)*4;let n=stride*s.height as usize;
 let mut wire=Vec::new();wire.try_reserve_exact(n).map_err(|_|cap())?;
 for y in (0..s.height as usize).rev(){
  let r=&raw[y*row..(y+1)*row];if key{wire.extend_from_slice(r)}else{let p=&prior.ok_or_else(bad)?[y*row..(y+1)*row];wire.extend(r.iter().zip(p).map(|(a,b)|a.wrapping_sub(*b)))}
  wire.resize(wire.len()+stride-row,0);
 }
 let coded=lzo(&wire)?;let mut packet=Vec::new();packet.try_reserve_exact(coded.len()+2).map_err(|_|cap())?;
 packet.extend_from_slice(&[u8::from(key),0]);packet.extend_from_slice(&coded);if packet.len()>crate::MAX_CODED_VIDEO_BYTES{return Err(cap())}Ok(packet)
}
struct Native(MemoryBudget);
struct Backend{shape:VideoShape,budget:MemoryBudget,prior:Option<SharedBytes>,pending:Option<Packet>,end:bool,next:Option<i64>,count:usize}
impl CodecBackend<Frame,Packet> for Backend{
 fn submit(&mut self,f:&Frame)->Result<SubmitStatus>{
  if self.end{return Err(state())}if self.pending.is_some(){return Ok(SubmitStatus::NeedOutput)}
  let Frame::Video(v)=f else{return Err(bad())};
  let t=f.pts().ok_or_else(bad)?;if t.base()!=clock()||f.duration()!=Some(Timestamp::new(1,clock()))||self.next.is_some_and(|x|x!=t.ticks())||v.presentation().is_some()||v.desc().color!=crate::video::color_for("cscd")||!f.annotations().metadata().is_empty()||!f.annotations().side_data().is_empty(){return Err(bad())}
  if self.count>=512{return Err(cap())}let next=t.ticks().checked_add(1).ok_or_else(bad)?;
  let raw=copy_tight(v,self.shape)?;let key=self.count%GOP==0;
  let b=encode(self.shape,&raw,self.prior.as_ref().map(|x|x.as_slice()),key)?;
  let p=Packet::new(f.stream(),f.epoch(),SharedBytes::copy_from_slice(&self.budget,&b)?,PacketHeader{pts:f.pts(),dts:f.pts(),duration:f.duration(),flags:PacketFlags{key,..Default::default()},..Default::default()},Default::default())?;
  let prior=SharedBytes::copy_from_slice(&self.budget,&raw)?;
  self.prior=Some(prior);self.pending=Some(p);self.next=Some(next);self.count+=1;Ok(SubmitStatus::Accepted)
 }
 fn receive(&mut self)->Result<PullOutcome<Packet>>{Ok(match self.pending.take(){Some(p)=>PullOutcome::Item(p),None if self.end=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
 fn finish(&mut self)->Result<()>{self.end=true;self.prior=None;Ok(())}
 fn discard(&mut self,_:Epoch)->Result<()>{self.prior=None;self.pending=None;self.end=false;self.next=None;self.count=0;Ok(())}
}
impl EncodeFactory for Native{
 fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if config_direction(c,Direction::Encode).is_some(){Support::Supported}else{Support::Unsupported})}
 fn open(&self,c:&OpenConfig)->Result<Box<EncodeBackend>>{let s=config_direction(c,Direction::Encode).ok_or_else(bad)?;Ok(Box::new(Backend{shape:s,budget:self.0.clone(),prior:None,pending:None,end:false,next:None,count:0}))}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{b.register(Capability::new(ID.into(),"cscd".into(),vec![],MediaKind::Video,Operation::Encode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,Factory::Encode(Box::new(Native(budget.clone()))))?;Ok(())}
fn frame(b:&MemoryBudget,s:VideoShape,epoch:u64,t:i64,raw:&[u8])->Result<Frame>{canonical_frame(s,"cscd",StreamId(0),Epoch(epoch),Some(Timestamp::new(t,clock())),Some(Timestamp::new(1,clock())),SharedBytes::copy_from_slice(b,raw)?)}
fn pull(e:&mut impl Encoder,epoch:u64,t:i64,key:bool,out:&mut Vec<u8>)->Result<()>{
 let PullOutcome::Item(p)=e.pull()? else{return Err(state())};if p.stream()!=StreamId(0)||p.epoch()!=Epoch(epoch)||p.pts()!=Some(Timestamp::new(t,clock()))||p.dts()!=p.pts()||p.duration()!=Some(Timestamp::new(1,clock()))||p.flags().key!=key{return Err(state())}
 let b=p.payload().as_slice();if out.len()+b.len()+5>64*1024*1024{return Err(cap())}out.try_reserve(b.len()+5).map_err(|_|cap())?;out.push(u8::from(key));out.extend_from_slice(&(b.len()as u32).to_be_bytes());out.extend_from_slice(b);Ok(())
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
 if crate::cscd60::decode(s,&rec[5..])?!=raw[..n]{return Err(state())}
 if e.push(frame(&budget,s,1,79,&raw[..n])?).is_ok(){return Err(state())}
 Ok(out)
}
#[cfg(test)]mod tests{use super::*;use fm_core::layout::PixelId;#[test]fn screen_content_compresses(){let s=VideoShape{width:128,height:4,format:PixelId::Bgr24};let mut raw=vec![15;s.bytes().unwrap()];raw[4]=37;raw[28]=44;let p=encode(s,&raw,None,true).unwrap();assert!(p.len()<100);assert_eq!(crate::cscd60::decode(s,&p).unwrap(),raw);}}
