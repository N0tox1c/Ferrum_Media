//! DTS→PTS reconstruction for bounded H.264 frame-tick CFR, single closed
//! initial IDR GOP. POC type0 non-reference B (up to two between anchors,
//! one tick decode delay) or low-delay type2 I/P. Explicit frame-period
//! clock, duration=1, contiguous DTS; bounded modular POC progression; no fields, B pyramid,
//! repeated IDR, HEVC or variable duration/clock inference.
use fm_core::{Epoch, ErrorKind, MediaError, Packet, Result, StreamId, TimeBase, Timestamp, MemoryBudget, SharedBytes};
use fm_core::packet::{PacketAnnotations,PacketFlags,PacketHeader};
const CAP:usize=512<<10;
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid or unsupported AVC DTS-to-PTS profile")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"AVC DTS-to-PTS extent")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale AVC DTS-to-PTS filter")}
struct Bits<'a>{b:&'a[u8],i:usize,remaining:u8,value:u8,zeros:u8}
impl<'a> Bits<'a>{
 fn new(b:&'a[u8])->Self{Self{b,i:0,remaining:0,value:0,zeros:0}}
 fn bit(&mut self)->Result<u32>{
 if self.remaining==0{let mut v=*self.b.get(self.i).ok_or_else(bad)?;self.i+=1;
 if self.zeros==2&&v==3{v=*self.b.get(self.i).ok_or_else(bad)?;if v>3{return Err(bad())}self.i+=1;self.zeros=0;}
 else if self.zeros==2&&v<3{return Err(bad())}
 self.zeros=if v==0{self.zeros+1}else{0};self.value=v;self.remaining=8;
 }self.remaining-=1;Ok(u32::from((self.value>>self.remaining)&1))}
 fn read(&mut self,n:usize)->Result<u32>{let mut r=0;for _ in 0..n{r=(r<<1)|self.bit()?}Ok(r)}
 fn ue(&mut self)->Result<u32>{let mut z=0;while self.bit()?==0{z+=1;if z>16{return Err(bad())}}Ok((1u32<<z)-1+self.read(z)?)}
 fn se(&mut self)->Result<i32>{let v=self.ue()?as i32;Ok(if v&1!=0{(v+1)/2}else{-v/2})}
}
#[derive(Clone,Copy,Debug)]struct Sps{frame_bits:usize,poc_bits:usize}
fn sps(b:&[u8],delay:u8)->Result<Sps>{
 let mut b=Bits::new(b);let profile=b.read(8)?;if !matches!(profile,66|77|100)||b.read(8)?&3!=0||b.read(8)?==0||b.ue()?!=0{return Err(bad())}
 if profile==100&&(b.ue()?!=1||b.ue()?!=0||b.ue()?!=0||b.read(1)?!=0||b.read(1)?!=0){return Err(bad())}
 let fb=b.ue()?;if fb>12{return Err(bad())}
 let order=b.ue()?;let pb=match (order,delay){(0,1)|(0,0)=>{let n=b.ue()?;if n>12{return Err(bad())}(n+4)as usize},(2,0)=>0,_=>return Err(bad())};
 if b.ue()?>16||b.bit()?!=0||b.ue()?>255||b.ue()?>255||b.bit()?!=1{return Err(bad())}
 Ok(Sps{frame_bits:(fb+4)as usize,poc_bits:pb})
}
fn pps(b:&[u8])->Result<()>{
 let mut b=Bits::new(b);if b.ue()?!=0||b.ue()?!=0{return Err(bad())}b.bit()?;if b.bit()?!=0||b.ue()?!=0{return Err(bad())}
 if b.ue()?>15||b.ue()?>15{return Err(bad())}b.bit()?;b.read(2)?;b.se()?;b.se()?;b.se()?;b.bit()?;b.bit()?;if b.bit()?!=0{return Err(bad())}Ok(())
}
#[derive(Clone,Copy,Debug)]struct Pic{kind:u8,poc:Option<u32>,frame:u32}
fn slice(h:u8,b:&[u8],s:Sps,delay:u8)->Result<Pic>{
 let mut b=Bits::new(b);if b.ue()?!=0{return Err(bad())}let typ=b.ue()?;if typ>9||b.ue()?!=0{return Err(bad())}
 let kind=match (h&31,typ%5){(5,2) if h&0x60!=0=>0,(1,0)if h&0x60!=0=>1,(1,1)if h&0x60==0&&delay==1=>2,_=>return Err(bad())};
 let frame=b.read(s.frame_bits)?;if kind==0{b.ue()?;}
 let poc=if s.poc_bits!=0{let x=b.read(s.poc_bits)?;if x%2!=0{return Err(bad())}Some(x/2)}else{None};
 Ok(Pic{kind,poc,frame})
}
fn next(b:&[u8],at:usize)->Option<usize>{let pos=b.get(at..)?.windows(3).position(|w|w==[0,0,1])?+at;Some(if pos>at&&b[pos-1]==0{pos-1}else{pos})}
fn packet(b:&[u8],mut s:Option<Sps>,mut pps_seen:bool,delay:u8,first:bool)->Result<(Pic,Sps,bool)>{
 if b.len()>CAP||next(b,0)!=Some(0){return Err(bad())}
 let mut at=0;let mut pic=None;let mut count=0;
 loop{
 let prefix=if b.get(at..at+4)==Some(&[0,0,0,1]){4}else{3};let start=at+prefix;let end=next(b,start+1).unwrap_or(b.len());let n=b.get(start..end).ok_or_else(bad)?;let h=*n.first().ok_or_else(bad)?;
 if n.len()<2||h&128!=0||pic.is_some(){return Err(bad())}
 match h&31{
 7 if first&&s.is_none()=>{s=Some(sps(&n[1..],delay)?)},
 8 if first&&s.is_some()&&!pps_seen=>{pps(&n[1..])?;pps_seen=true},
 1|5 if pps_seen=>{pic=Some(slice(h,&n[1..],s.ok_or_else(bad)?,delay)?)},
 6|9=>{},_=>return Err(bad())
 }
 count+=1;if count>32{return Err(cap())}if end==b.len(){break}at=end;
 }
 Ok((pic.ok_or_else(bad)?,s.ok_or_else(bad)?,pps_seen))
}
pub struct Filter{stream:StreamId,epoch:Epoch,clock:TimeBase,delay:u8,closed:bool,sps:Option<Sps>,pps:bool,
 start:Option<i64>,index:u32,anchor:u32,previous_anchor:u32,expected_b:u32,frame:u32,
}
impl Filter{
 pub fn new(stream:StreamId,epoch:Epoch,clock:TimeBase,delay:u8)->Result<Self>{if delay>1{return Err(bad())}Ok(Self{stream,epoch,clock,delay,closed:false,sps:None,pps:false,start:None,index:0,anchor:0,previous_anchor:0,expected_b:0,frame:0})}
 pub fn transform(&mut self,p:&Packet)->Result<Packet>{
 if self.closed||p.stream()!=self.stream||p.epoch()!=self.epoch{return Err(state())}
 if p.pts().is_some()||p.flags().corrupt||p.flags().discard||!p.side_data().is_empty()||p.duration()!=Some(Timestamp::new(1,self.clock)){return Err(bad())}
 let d=p.dts().ok_or_else(bad)?;if d.base()!=self.clock{return Err(bad())}
 let origin=self.start.unwrap_or(d.ticks());if origin.checked_add(i64::from(self.index))!=Some(d.ticks())||self.index>=128{return Err(bad())}
 let first=self.index==0;let (pic,s,pps)=packet(p.payload().as_slice(),self.sps,self.pps,self.delay,first)?;
 if p.flags().key!=(pic.kind==0)||first!=(pic.kind==0){return Err(bad())}
 let (mut anchor,mut previous_anchor,mut expected_b,mut frame)=(self.anchor,self.previous_anchor,self.expected_b,self.frame);
 let order=if first{if pic.frame!=0||pic.poc.is_some_and(|p|p!=0){return Err(bad())}0}
 else if self.delay==0{
 if pic.kind!=1||pic.frame!=(frame+1)%(1u32<<s.frame_bits)||pic.poc.is_some_and(|p|p!=self.index%(1u32<<(s.poc_bits-1))){return Err(bad())}frame=pic.frame;self.index
 }else{
 let raw=pic.poc.ok_or_else(bad)?;let modulus=1u32<<(s.poc_bits-1);
 let order=if pic.kind==1{
 let advance=(raw+modulus-anchor%modulus)%modulus;
 if expected_b!=0||!(1..=3).contains(&advance){return Err(bad())}
 previous_anchor=anchor;expected_b=advance-1;anchor=anchor.checked_add(advance).ok_or_else(cap)?;anchor
 }else if pic.kind==2{
 if expected_b==0{return Err(bad())}let order=anchor-expected_b;
 if raw!=order%modulus||order<=previous_anchor{return Err(bad())}expected_b-=1;order
 }else{return Err(bad())};
 order
 };
 let pts=origin.checked_add(i64::from(self.delay)).and_then(|v|v.checked_add(i64::from(order))).ok_or_else(cap)?;
 // FFmpeg and conforming frame clocks require DTS <= presentation time.
 if pts<d.ticks(){return Err(bad())}
 let mut tags=PacketAnnotations::default();for tag in p.metadata(){tags.push_tag(tag.clone())?}
 let q=Packet::new(self.stream,self.epoch,p.payload().clone(),PacketHeader{pts:Some(Timestamp::new(pts,self.clock)),dts:p.dts(),duration:p.duration(),position:p.position(),flags:p.flags()},tags)?;
 self.start=Some(origin);self.index+=1;self.anchor=anchor;self.previous_anchor=previous_anchor;self.expected_b=expected_b;self.frame=frame;self.sps=Some(s);self.pps=pps;Ok(q)
 }
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;if self.index==0||self.expected_b!=0||self.delay==1&&self.anchor+1!=self.index{return Err(bad())}Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}*self=Self::new(self.stream,e,self.clock,self.delay)?;Ok(())}
}
/// Repeated LE i64 DTS, u32 extent, u8 key and AVC Annex-B data.
/// Output same record with reconstructed PTS preceding DTS.
pub fn fixture(delay:u8,num:u32,den:u32,mut b:&[u8])->Result<Vec<u8>>{
 if b.is_empty()||b.len()>16<<20{return Err(cap())}let s=StreamId(0);let e=Epoch(0);let budget=MemoryBudget::new(CAP);let clock=TimeBase::new(num,den)?;
 let mut f=crate::bsf::BsfCatalog::new()?.open_dts2pts81("dts2pts",s,e,clock,delay)?;let mut out=Vec::new();let mut pos=0u64;
 while !b.is_empty(){let h=b.get(..13).ok_or_else(bad)?;b=&b[13..];let dts=i64::from_le_bytes(h[..8].try_into().unwrap());let n=u32::from_le_bytes(h[8..12].try_into().unwrap())as usize;if h[12]>1{return Err(bad())}
 let v=b.get(..n).ok_or_else(bad)?;b=&b[n..];let p=Packet::new(s,e,SharedBytes::copy_from_slice(&budget,v)?,PacketHeader{dts:Some(Timestamp::new(dts,clock)),duration:Some(Timestamp::new(1,clock)),position:Some(pos),flags:PacketFlags{key:h[12]!=0,..Default::default()},..Default::default()},Default::default())?;
 let q=f.transform(&p)?;if q.payload().as_slice().as_ptr()!=p.payload().as_slice().as_ptr()||q.position()!=p.position()||q.dts()!=p.dts()||q.duration()!=p.duration()||q.flags()!=p.flags(){return Err(bad())}
 out.try_reserve(21+n).map_err(|_|cap())?;out.extend_from_slice(&q.pts().ok_or_else(bad)?.ticks().to_le_bytes());out.extend_from_slice(h);out.extend_from_slice(v);pos+=n as u64;
 }f.finish()?;Ok(out)
}
#[test]fn state_and_missing_configuration(){let c=TimeBase::new(1,25).unwrap();let s=StreamId(0);let e=Epoch(0);let budget=MemoryBudget::new(64);let p=Packet::new(s,e,SharedBytes::copy_from_slice(&budget,&[0,0,1,0x65,0x80]).unwrap(),PacketHeader{dts:Some(Timestamp::new(-1,c)),duration:Some(Timestamp::new(1,c)),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default()).unwrap();let mut f=Filter::new(s,e,c,1).unwrap();assert!(f.transform(&p).is_err());assert!(f.finish().is_err());assert!(f.reset(e).is_err());f.reset(Epoch(1)).unwrap();assert!(f.transform(&p).is_err())}
