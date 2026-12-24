//! Aligned Bluetooth SBC frames, stable sample rate, CRC-8; excludes mSBC.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::packet::{PacketHeader,PacketFlags};
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"SBC framing or CRC")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"SBC framing quota")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"SBC parser terminal state")}
pub struct Parser{budget:MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool,buf:[u8;1024],n:usize,index:u64,pos:u64,clock:Option<u32>}
impl Parser{
 pub fn new(stream:StreamId,epoch:Epoch,budget:MemoryBudget)->Self{Self{budget,stream,epoch,closed:false,buf:[0;1024],n:0,index:0,pos:0,clock:None}}
 fn inner(&mut self,mut b:&[u8])->Result<Vec<Packet>>{
  if b.len()>65536{return Err(cap())}let mut out=vec![];
  while !b.is_empty(){if self.n<4{let k=(4-self.n).min(b.len());self.buf[self.n..self.n+k].copy_from_slice(&b[..k]);self.n+=k;b=&b[k..];if self.buf[0]!=0x9c{return Err(bad())}if self.n<4{continue}}
 let h=self.buf[1];let mode=(h>>2)&3;let bands=if h&1==1{8}else{4};let blocks=4*(1+usize::from((h>>4)&3));let channels=if mode==0{1}else{2};let pool=usize::from(self.buf[2]);if pool<2||pool>250||pool>bands*if mode<2{16}else{32}{return Err(bad())}
 let joint=if mode==3{bands}else{0};let scales=4*bands*channels;let size=4+(scales+joint+blocks*pool*if mode==1{2}else{1}+7)/8;if size>self.buf.len(){return Err(cap())}let k=(size-self.n).min(b.len());self.buf[self.n..self.n+k].copy_from_slice(&b[..k]);self.n+=k;b=&b[k..];if self.n<size{continue}
 let mut crc=0x0fu8;for i in (8..24).chain(32..32+joint+scales){let bit=(self.buf[i/8]>>(7-i%8))&1;let top=(crc>>7)^bit;crc<<=1;if top!=0{crc^=0x1d}}if crc!=self.buf[3]{return Err(bad())}
 let rate=[16000,32000,44100,48000][usize::from(h>>6)];if self.clock.is_some_and(|r|r!=rate){return Err(bad())}self.clock=Some(rate);let base=TimeBase::new(1,rate)?;let samples=(blocks*bands)as i64;let t=Some(Timestamp::new(i64::try_from(self.index).map_err(|_|cap())?,base));
 out.push(Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&self.buf[..size])?,PacketHeader{position:Some(self.pos),pts:t,dts:t,duration:Some(Timestamp::new(samples,base)),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())?);self.pos=self.pos.checked_add(size as u64).ok_or_else(cap)?;self.index=self.index.checked_add(samples as u64).ok_or_else(cap)?;self.n=0;
  }Ok(out)
 }
 pub fn feed(&mut self,b:&[u8])->Result<Vec<Packet>>{if self.closed{return Err(state())}let r=self.inner(b);if r.is_err(){self.closed=true}r}
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;if self.n!=0||self.index==0{return Err(bad())}Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}*self=Self::new(self.stream,e,self.budget.clone());Ok(())}
}
pub fn fixture_parser(chunk:usize,input:&[u8])->Result<Vec<u8>>{
 if !(1..=65536).contains(&chunk)||input.len()>16<<20{return Err(cap())}
 let mut p=crate::parser::ParserCatalog::new()?.open_sbc("sbc",StreamId(0),Epoch(0),MemoryBudget::new(16<<20))?;let mut out=vec![];for b in input.chunks(chunk){for q in p.feed(b)?{let d=q.payload().as_slice();out.extend_from_slice(&(d.len() as u32).to_le_bytes());out.extend_from_slice(d)}}p.finish()?;Ok(out)
}
