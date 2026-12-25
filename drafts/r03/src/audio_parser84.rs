//! Named raw mSBC and Ulead DV audio-only DIF elementary framing. The parser
//! does not decode sample entropy; it validates packet headers, fixed extent,
//! stream-clock duration, and raw mSBC CRC/terminal padding.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::packet::{PacketHeader,PacketFlags};
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum Kind{Msbc,DvNtsc,DvPal}
impl Kind{
 pub fn parse(name:&str)->Result<Self>{match name{"msbc-raw"=>Ok(Self::Msbc),"dv-ntsc-locked16"=>Ok(Self::DvNtsc),"dv-pal-locked16"=>Ok(Self::DvPal),_=>Err(bad())}}
 fn name(self)->&'static str{match self{Self::Msbc=>"msbc-raw",Self::DvNtsc=>"dv-ntsc-locked16",Self::DvPal=>"dv-pal-locked16"}}
 fn size(self)->usize{match self{Self::Msbc=>57,Self::DvNtsc=>7200,Self::DvPal=>8640}}
 fn rate(self)->u32{if self==Self::Msbc{16000}else{48000}}
 fn validate(self,b:&[u8])->Result<i64>{
  if b.len()!=self.size(){return Err(bad())}
  if self==Self::Msbc{
   if b[..3]!=[0xad,0,0]||b[56]&3!=0{return Err(bad())}
   let mut crc=0x0fu8;for i in (8..24).chain(32..64){
    let bit=(b[i/8]>>(7-i%8))&1;let top=(crc>>7)^bit;crc<<=1;if top!=0{crc^=0x1d}
   }
   if crc!=b[3]{return Err(bad())}Ok(120)
  }else{
   let s=crate::dvaudio83::Spec::new(self.name()).ok_or_else(bad)?;
   let (_,n)=s.extent(b)?;Ok(n as i64)
  }
 }
}
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid named audio framing, extent, or CRC")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"named audio framing quota")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"named audio parser terminal state")}
pub struct Parser{
 kind:Kind,budget:MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool,
 buf:[u8;8640],n:usize,index:i64,pos:u64,clock:TimeBase,
}
impl Parser{
 pub fn new(kind:Kind,stream:StreamId,epoch:Epoch,budget:MemoryBudget)->Result<Self>{
  if kind.size()>budget.limit(){return Err(cap())}
  Ok(Self{kind,budget,stream,epoch,closed:false,buf:[0;8640],n:0,index:0,pos:0,clock:TimeBase::new(1,kind.rate())?})
 }
 fn inner(&mut self,mut b:&[u8])->Result<Vec<Packet>>{
  if b.len()>65536{return Err(cap())}let size=self.kind.size();let mut out=Vec::new();
  while !b.is_empty(){
   let n=(size-self.n).min(b.len());self.buf[self.n..self.n+n].copy_from_slice(&b[..n]);self.n+=n;b=&b[n..];
   if self.n!=size{continue}
   let duration=self.kind.validate(&self.buf[..size])?;
   let next=self.index.checked_add(duration).ok_or_else(cap)?;
   let pos=self.pos.checked_add(size as u64).ok_or_else(cap)?;
   let t=Some(Timestamp::new(self.index,self.clock));
   out.try_reserve(1).map_err(|_|cap())?;
   out.push(Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&self.buf[..size])?,PacketHeader{
    pts:t,dts:t,duration:Some(Timestamp::new(duration,self.clock)),position:Some(self.pos),flags:PacketFlags{key:true,..Default::default()}
   },Default::default())?);
   self.n=0;self.index=next;self.pos=pos;
  }
  Ok(out)
 }
 pub fn feed(&mut self,b:&[u8])->Result<Vec<Packet>>{if self.closed{return Err(state())}let r=self.inner(b);if r.is_err(){self.closed=true}r}
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;if self.n!=0||self.index==0{return Err(bad())}Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}*self=Self::new(self.kind,self.stream,e,self.budget.clone())?;Ok(())}
}
/// LE records: packet size, sample PTS, duration, byte position and payload;
/// all exact in the declared mode's sample clock. Fixture cap 16 MiB.
pub fn fixture(name:&str,chunk:usize,input:&[u8])->Result<Vec<u8>>{
 if !(1..=65536).contains(&chunk)||input.len()>16<<20{return Err(cap())}
 let kind=Kind::parse(name)?;let c=crate::parser::ParserCatalog::new()?;
 let (s,e,b)=(StreamId(0),Epoch(0),MemoryBudget::new(16<<20));
 let mut p=if kind==Kind::Msbc{c.open_msbc84("sbc",s,e,b)?}else{c.open_dvaudio84("dvaudio",kind,s,e,b)?};
 let mut out=Vec::new();
 for bytes in input.chunks(chunk){for q in p.feed(bytes)?{
  let d=q.payload().as_slice();out.try_reserve(28+d.len()).map_err(|_|cap())?;
  let t=q.pts().ok_or_else(bad)?;let duration=q.duration().ok_or_else(bad)?;
  if t.base()!=p.clock||duration.base()!=p.clock||q.dts()!=Some(t)||!q.flags().key{return Err(bad())}
  out.extend_from_slice(&(d.len()as u32).to_le_bytes());out.extend_from_slice(&t.ticks().to_le_bytes());out.extend_from_slice(&duration.ticks().to_le_bytes());out.extend_from_slice(&q.position().ok_or_else(bad)?.to_le_bytes());out.extend_from_slice(d);
 }}
 p.finish()?;Ok(out)
}
#[test]
fn msbc_crc_and_split_epoch(){
 let mut f=[0u8;57];f[0]=0xad;
 // independent constant CRC of the 48 zero header/scalefactor bits.
 f[3]=0xc5;
 let mut p=Parser::new(Kind::Msbc,StreamId(2),Epoch(0),MemoryBudget::new(114)).unwrap();
 for b in &f[..56]{assert!(p.feed(&[*b]).unwrap().is_empty())}
 let q=p.feed(&f[56..]).unwrap().pop().unwrap();assert_eq!(q.payload().as_slice(),&f);
 assert_eq!(q.duration(),Some(Timestamp::new(120,TimeBase::new(1,16000).unwrap())));
 assert_eq!(q.position(),Some(0));assert!(p.finish().is_ok());assert!(p.feed(&f).is_err());assert!(p.reset(Epoch(0)).is_err());
 p.reset(Epoch(1)).unwrap();f[56]=1;assert!(p.feed(&f).is_err());assert!(p.finish().is_err());p.reset(Epoch(2)).unwrap();assert!(p.feed(&f[..56]).unwrap().is_empty());assert!(p.finish().is_err());
}
