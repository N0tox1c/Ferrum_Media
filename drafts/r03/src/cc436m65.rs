//! EIA-608 field-one cc_data triples <-> one SMPTE-436M VANC line
//! containing a minimal CEA-708 CDP. Eight standard frame-rate codes,
//! 8-bit luma, one line, 1..31 triples, valid odd parity. No field two,
//! CEA-708 services, timecode, multi-line ANC or other sample coding.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::packet::{PacketHeader,PacketAnnotations,PacketFlags};
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid or unsupported EIA-608/SMPTE-436M CDP")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale caption filter")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"caption fixture extent")}
fn le16(b:&[u8])->u16{u16::from_le_bytes(b.try_into().unwrap())}
fn be16(b:&[u8])->u16{u16::from_be_bytes(b.try_into().unwrap())}
fn be32(b:&[u8])->u32{u32::from_be_bytes(b.try_into().unwrap())}
fn cc(b:&[u8])->Result<()>{
 if b.is_empty()||b.len()%3!=0||b.len()>93||b.chunks_exact(3).any(|p|p[0]!=0xfc||p[1].count_ones()%2!=1||p[2].count_ones()%2!=1){return Err(bad())}Ok(())
}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct Config{pub line:u16,pub wrapping:u8,pub rate_code:u8,pub initial_sequence:u16}
impl Config{fn check(self)->Result<()>{if !(1..=4).contains(&self.wrapping)||!(1..=8).contains(&self.rate_code){return Err(bad())}Ok(())}}
fn encode(b:&[u8],c:Config,seq:u16)->Result<Vec<u8>>{
 c.check()?;cc(b)?;
 let cdp_len=13+b.len();let sample_count=3+cdp_len;let padded=sample_count.next_multiple_of(4);
 let mut v=Vec::new();v.try_reserve_exact(16+padded).map_err(|_|cap())?;
 v.extend_from_slice(&1u16.to_be_bytes());v.extend_from_slice(&c.line.to_be_bytes());v.extend_from_slice(&[c.wrapping,4]);v.extend_from_slice(&(sample_count as u16).to_be_bytes());v.extend_from_slice(&(padded as u32).to_be_bytes());v.extend_from_slice(&1u32.to_be_bytes());
 v.extend_from_slice(&[0x61,0x01,cdp_len as u8]);let start=v.len();
 v.extend_from_slice(&[0x96,0x69,cdp_len as u8,c.rate_code<<4|15,0x43]);v.extend_from_slice(&seq.to_be_bytes());v.extend_from_slice(&[0x72,0xe0|(b.len()/3)as u8]);v.extend_from_slice(b);v.push(0x74);v.extend_from_slice(&seq.to_be_bytes());
 let checksum=0u8.wrapping_sub(v[start..].iter().fold(0u8,|a,&x|a.wrapping_add(x)));v.push(checksum);v.resize(16+padded,0);Ok(v)
}
fn decode(b:&[u8])->Result<&[u8]>{
 let h=b.get(..19).ok_or_else(bad)?;
 if be16(&h[..2])!=1||!(1..=4).contains(&h[4])||h[5]!=4||be32(&h[12..16])!=1||h[16..18]!=[0x61,1]{return Err(bad())}
 let n=usize::from(h[18]);if !(16..=106).contains(&n){return Err(bad())}
 let sample_count=3+n;let padded=sample_count.next_multiple_of(4);
 if usize::from(be16(&h[6..8]))!=sample_count||be32(&h[8..12])as usize!=padded||b.len()!=16+padded||b[16+sample_count..].iter().any(|&v|v!=0){return Err(bad())}
 let d=&b[19..19+n];
 if d[..2]!=[0x96,0x69]||usize::from(d[2])!=n||d[3]&15!=15||!(1..=8).contains(&(d[3]>>4))||d[4]!=0x43||d[7]!=0x72||d[8]&0xe0!=0xe0||d[n-4]!=0x74||d[5..7]!=d[n-3..n-1]||d.iter().fold(0u8,|a,&x|a.wrapping_add(x))!=0{return Err(bad())}
 let raw=&d[9..n-4];
 if raw.len()!=usize::from(d[8]&31)*3{return Err(bad())}cc(raw)?;Ok(raw)
}
#[derive(Clone,Copy)]pub enum Mode{Encode(Config),Decode}
pub struct Filter{budget:MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool,mode:Mode,seq:u16}
impl Filter{
 pub fn new(mode:Mode,budget:MemoryBudget,stream:StreamId,epoch:Epoch)->Result<Self>{let seq=if let Mode::Encode(c)=mode{c.check()?;c.initial_sequence}else{0};Ok(Self{budget,stream,epoch,closed:false,mode,seq})}
 pub fn transform(&mut self,p:&Packet)->Result<Packet>{
  if self.closed||p.stream()!=self.stream||p.epoch()!=self.epoch{return Err(state())}
  if p.flags().corrupt||p.flags().discard||!p.side_data().is_empty(){return Err(bad())}
  let source=p.payload().as_slice();let owned;
  let data=match self.mode{Mode::Encode(c)=>{owned=encode(source,c,self.seq)?;&owned[..]},Mode::Decode=>decode(source)?};
  let mut tags=PacketAnnotations::default();for tag in p.metadata(){tags.push_tag(tag.clone())?}
  let result=Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,data)?,PacketHeader{pts:p.pts(),dts:p.dts(),duration:p.duration(),position:p.position(),flags:p.flags()},tags)?;
  if matches!(self.mode,Mode::Encode(_)){self.seq=self.seq.wrapping_add(1)}Ok(result)
 }
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}*self=Self::new(self.mode,self.budget.clone(),self.stream,e)?;Ok(())}
}
pub fn fixture(mode:Mode,mut b:&[u8])->Result<Vec<u8>>{
 if b.is_empty()||b.len()>16<<20{return Err(cap())}
 let budget=MemoryBudget::new(1<<20);let s=StreamId(0);let e=Epoch(0);let clock=TimeBase::new(1,1000)?;
 let cat=crate::bsf::BsfCatalog::new()?;
 let mut f=match mode{Mode::Encode(c)=>cat.open_cc436m_encode("eia608_to_smpte436m",c,budget.clone(),s,e)?,Mode::Decode=>cat.open_cc436m_decode("smpte436m_to_eia608",budget.clone(),s,e)?};
 let mut pos=0u64;let mut ticks=0i64;let mut out=Vec::new();
 while !b.is_empty(){let h=b.get(..2).ok_or_else(bad)?;let n=usize::from(le16(h));b=&b[2..];let raw=b.get(..n).ok_or_else(bad)?;b=&b[n..];
  let pts=Some(Timestamp::new(ticks,clock));let duration=Some(Timestamp::new(1000,clock));
  let p=Packet::new(s,e,SharedBytes::copy_from_slice(&budget,raw)?,PacketHeader{pts,dts:pts,duration,position:Some(pos),flags:PacketFlags{key:true,..Default::default()}},Default::default())?;
  let q=f.transform(&p)?;
  if q.pts()!=p.pts()||q.dts()!=p.dts()||q.duration()!=p.duration()||q.position()!=p.position()||q.flags()!=p.flags(){return Err(bad())}
  let d=q.payload().as_slice();out.try_reserve(2+d.len()).map_err(|_|cap())?;out.extend_from_slice(&(d.len()as u16).to_le_bytes());out.extend_from_slice(d);pos+=n as u64;ticks+=1000;
 }
 f.finish()?;Ok(out)
}
#[test]fn checksum_and_seq(){let c=Config{line:9,wrapping:1,rate_code:4,initial_sequence:65535};let mut v=encode(&[0xfc,0x94,0x20],c,65535).unwrap();assert_eq!(decode(&v).unwrap(),[0xfc,0x94,0x20]);v[25]^=1;assert!(decode(&v).is_err());assert!(encode(&[0xfc,0,0],c,0).is_err())}
