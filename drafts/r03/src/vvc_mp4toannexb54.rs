//! VVC length-prefixed sample to Annex B on the frozen Wave29 64x64
//! single-layer I-only IDR configuration. Exact native vvcC PTL and
//! one VPS/SPS/PPS each; 32-bit NAL lengths. Both complete and incomplete
//! array flags; optional leading AUD and optional full matching in-band
//! parameter sets. No MP4 demux, arbitrary PTL, inter pictures or entropy validation.
use fm_core::{BufferPool,Epoch,ErrorKind,MediaError,MemoryBudget,Packet,Result,SharedBytes,StreamId,TimeBase,Timestamp};
use fm_core::packet::{PacketHeader,PacketFlags,PacketAnnotations};
const CAP:usize=16*1024;
const HEAD:&[u8]=&[0xff,0x00,0x15,0x5f,0x01,0x02,0x5a,0x80,0x00,0x00,0x40,0x00,0x40,0x00,0x00,0x03];
const AUD:&[u8]=&[0,0xa1,0x88];
const PH:&[u8]=&[0,0x99,0x88,0,0xb8];
const START:&[u8]=&[0,0,0,1];
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"VVC canonical vvcC and length-prefixed IDR framing")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"VVC Annex B extent")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale VVC Annex B filter")}
fn sets()->[&'static[u8];3]{let p=crate::vvc_parser30::PREFIX;[&p[4..15],&p[19..37],&p[41..51]]}
fn config(raw:&[u8])->Result<()>{
 let mut b=raw.strip_prefix(HEAD).ok_or_else(bad)?;
 let completeness=b.first().copied().ok_or_else(bad)?&0x80;
 for (i,s) in sets().iter().enumerate(){
  let h=b.get(..5).ok_or_else(bad)?;
  if h!=[completeness|(14+i as u8),0,1,0,s.len() as u8]{return Err(bad())}
  b=b[5..].strip_prefix(*s).ok_or_else(bad)?;
 }
 if !b.is_empty(){return Err(bad())}Ok(())
}
fn nal<'a>(input:&mut &'a[u8])->Result<&'a[u8]>{
 let h=input.get(..4).ok_or_else(bad)?;let n=u32::from_be_bytes(h.try_into().map_err(|_|bad())?)as usize;
 let b=input.get(4..4usize.checked_add(n).ok_or_else(cap)?).ok_or_else(bad)?;
 if b.len()<3||b[0]!=0||b[1]&7!=1{return Err(bad())}
 *input=&input[4+n..];Ok(b)
}
fn inspect(mut b:&[u8])->Result<(bool,bool,&[u8])>{
 if b.len()>CAP{return Err(cap())}
 let mut n=nal(&mut b)?;let aud=n==AUD;if aud{n=nal(&mut b)?}
 let ps=sets();let inband=n==ps[0];if inband{for s in &ps[1..]{if nal(&mut b)?!=*s{return Err(bad())}}n=nal(&mut b)?}
 if n!=PH{return Err(bad())}let sl=nal(&mut b)?;
 if !b.is_empty()||!sl.starts_with(&[0,0x41])||sl.len()<6||sl[2]&0x80!=0||sl.last()==Some(&0)||sl[2..].windows(3).any(|x|x[0]==0&&x[1]==0&&x[2]<3){return Err(bad())}
 Ok((aud,inband,sl))
}
pub struct Filter{budget:MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool}
impl Filter{
 pub fn new(vvcc:&[u8],budget:MemoryBudget,stream:StreamId,epoch:Epoch)->Result<Self>{config(vvcc)?;Ok(Self{budget,stream,epoch,closed:false})}
 pub fn transform(&mut self,p:&Packet)->Result<Packet>{
  if self.closed||p.stream()!=self.stream||p.epoch()!=self.epoch{return Err(state())}
  if !p.flags().key||p.flags().corrupt||p.flags().discard||!p.side_data().is_empty(){return Err(bad())}
  let (aud,inband,sl)=inspect(p.payload().as_slice())?;
  let ps=&crate::vvc_parser30::PREFIX[..51];
  // Pinned oracle always inserts configuration before PH even if the
  // matching parameter sets are present in-band.
  let n=if aud{7}else{0}+if inband{ps.len()}else{0}+ps.len()+4+PH.len()+4+sl.len();
  if n>CAP{return Err(cap())}
  let pool=BufferPool::new(&self.budget,n,1)?;let mut w=pool.acquire(n)?;let mut at=0;
  let mut copy=|b:&[u8]|{let end=at+b.len();w.as_mut_slice()[at..end].copy_from_slice(b);at=end;};
  if aud{copy(START);copy(AUD)}if inband{copy(ps)}copy(ps);copy(START);copy(PH);copy(START);copy(sl);
  let mut tags=PacketAnnotations::default();for tag in p.metadata(){tags.push_tag(tag.clone())?}
  Packet::new(self.stream,self.epoch,w.freeze(),PacketHeader{pts:p.pts(),dts:p.dts(),duration:p.duration(),position:p.position(),flags:p.flags()},tags)
 }
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}self.epoch=e;self.closed=false;Ok(())}
}
/// LE32 config length, then config bytes, then one MP4 sample.
pub fn fixture(input:&[u8])->Result<Vec<u8>>{
 let h=input.get(..4).ok_or_else(bad)?;let n=u32::from_le_bytes(h.try_into().map_err(|_|bad())?)as usize;
 let input=&input[4..];let config=input.get(..n).ok_or_else(bad)?;let payload=&input[n..];if payload.len()>CAP{return Err(cap())}
 let budget=MemoryBudget::new(CAP*2);let s=StreamId(0);let e=Epoch(0);let tb=TimeBase::new(1,25)?;let pts=Some(Timestamp::new(5,tb));
 let mut f=crate::bsf::BsfCatalog::new()?.open_vvc_mp4("vvc_mp4toannexb",config,budget.clone(),s,e)?;
 let p=Packet::new(s,e,SharedBytes::copy_from_slice(&budget,payload)?,PacketHeader{pts,dts:pts,duration:Some(Timestamp::new(1,tb)),position:Some(3),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())?;
 let q=f.transform(&p)?;if q.pts()!=p.pts()||q.dts()!=p.dts()||q.duration()!=p.duration()||q.flags()!=p.flags()||q.position()!=p.position(){return Err(bad())}
 f.finish()?;Ok(q.payload().as_slice().to_vec())
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn config_and_wire(){
 let mut c=HEAD.to_vec();for (i,s) in sets().iter().enumerate(){c.extend_from_slice(&[0x80|14+i as u8,0,1,0,s.len() as u8]);c.extend_from_slice(s)}assert!(config(&c).is_ok());
 let mut input=(c.len() as u32).to_le_bytes().to_vec();input.extend_from_slice(&c);let sl=[0,0x41,0x20,3,0xb0,0xe0,0x3c,0xfc];let mut payload=vec![];for b in [PH,sl.as_slice()]{payload.extend_from_slice(&(b.len() as u32).to_be_bytes());payload.extend_from_slice(b)}
 input.extend_from_slice(&payload);let out=fixture(&input).unwrap();assert_eq!(out,[crate::vvc_parser30::PREFIX,&sl[2..]].concat());
 assert!(fixture(&input[..input.len()-1]).is_err());let mut c=c;c[16]^=1;assert!(config(&c).is_err());
 let mut f=Filter::new(&input[4..74],MemoryBudget::new(0),StreamId(0),Epoch(0)).unwrap();assert!(f.finish().is_ok());assert!(f.finish().is_err());assert!(f.reset(Epoch(1)).is_ok());
 }
}
