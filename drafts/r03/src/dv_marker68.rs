//! DV25 625/50 (4:2:0) and 525/60 (4:1:1) error marker. In matching
//! video DIF blocks replace all six AC streams with end-of-block codes,
//! encoding constant yellow DC values. Full-frame aligned input with
//! standard one-channel DIF IDs only. No DV50/DV100, resync or DV decoder.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId};
use fm_core::packet::{PacketAnnotations,PacketHeader};
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid or unsupported DV25 DIF layout")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale DV marker")}
fn check(b:&[u8])->Result<()>{
 let seq=match b.len(){120000=>10,144000=>12,_=>return Err(bad())};
 for (s,data) in b.chunks_exact(12000).enumerate(){
 let mut v=0u8;let mut a=0u8;
 for (i,p) in data.chunks_exact(80).enumerate(){
 let (kind,id)=match i{0=>(0x1f,0),1..=2=>(0x3f,(i-1)as u8),3..=5=>(0x56,(i-3)as u8),_ if (i-6)%16==0=>{let n=a;a+=1;(0x76,n)},_=>{let n=v;v+=1;(0x96,n)}};
 if p[..3]!=[kind,((s as u8)<<4)|7,id]{return Err(bad())}
 if i==0&&((p[3]>>7)!=u8::from(seq==12)){return Err(bad())}
 }if a!=9||v!=135{return Err(bad())}
 }Ok(())
}
fn marker(block:&mut[u8]){
 // DV coefficient slots: 4 luma (14 bytes each), Cr and Cb
 // (10 bytes each). Signed full-range BT.601 DC: Y=226,
 // Cr=149, Cb=0, centred on 128. DV EOB is binary 0110;
 // chroma class bit is retained in the canonical constant block.
 let mut pos=4;
 for (dc,tail,n) in [(98,6,14),(98,6,14),(98,6,14),(98,6,14),(21,22,10),(128,22,10)]{
 block[pos..pos+n].fill(0xff);block[pos]=dc;block[pos+1]=tail;pos+=n;
 }
 // Additional coefficient-start markers used by the FFmpeg default
 // marker profile for alternate DIF transform layouts. For DV25 they
 // occur after the preceding EOB and do not alter decoded DC samples.
 for (p,dc,tail) in [(14,98,6),(24,98,6),(34,98,6),(44,21,22),(54,21,22),(64,128,22),(72,128,22)]{
 block[p]=dc;block[p+1]=tail;
 }
}
pub struct Filter{mask:u16,budget:MemoryBudget,s:StreamId,e:Epoch,closed:bool}
impl Filter{
 pub fn new(mask:u16,budget:MemoryBudget,s:StreamId,e:Epoch)->Result<Self>{Ok(Self{mask,budget,s,e,closed:false})}
 pub fn transform(&mut self,p:&Packet)->Result<Packet>{
 if self.closed||p.stream()!=self.s||p.epoch()!=self.e{return Err(state())}
 if !p.side_data().is_empty(){return Err(bad())}
 let b=p.payload().as_slice();check(b)?;
 let mut out=Vec::new();out.try_reserve_exact(b.len()).map_err(|_|MediaError::new(ErrorKind::ResourceLimit,"DV marker extent"))?;out.extend_from_slice(b);
 for block in out.chunks_exact_mut(80){if block[0]==0x96 && self.mask&(1u16<<(block[3]>>4))!=0{marker(block)}}
 let mut tags=PacketAnnotations::default();for tag in p.metadata(){tags.push_tag(tag.clone())?}
 Packet::new(self.s,self.e,SharedBytes::copy_from_slice(&self.budget,&out)?,PacketHeader{pts:p.pts(),dts:p.dts(),duration:p.duration(),position:p.position(),flags:p.flags()},tags)
 }
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.e{return Err(state())}self.e=e;self.closed=false;Ok(())}
}
#[test]fn dc_block_extent(){let mut b=[0u8;80];b[..4].copy_from_slice(&[0x96,7,0,0x7e]);marker(&mut b);assert_eq!(&b[..6],&[0x96,7,0,0x7e,98,6]);assert_eq!(&b[60..62],&[21,22]);assert_eq!(&b[70..72],&[128,22]);assert_eq!(b[79],255);assert!(check(&b).is_err())}
#[test]fn timing_flags_quota_reset(){
 use fm_core::{TimeBase,Timestamp};
 use fm_core::packet::{MetadataEntry,PacketFlags};
 let mut wire=vec![0u8;120000];
 for (s,data) in wire.chunks_exact_mut(12000).enumerate(){
 let mut v=0;let mut a=0;
 for (i,p) in data.chunks_exact_mut(80).enumerate(){
 let (kind,id)=match i{0=>(0x1f,0),1..=2=>(0x3f,(i-1)as u8),3..=5=>(0x56,(i-3)as u8),_ if (i-6)%16==0=>{let n=a;a+=1;(0x76,n)},_=>{let n=v;v+=1;(0x96,n)}};
 p[..3].copy_from_slice(&[kind,((s as u8)<<4)|7,id]);
 }}
 wire[7*80+3]=0x70;
 let budget=MemoryBudget::new(1<<20);let bytes=|x:&[u8]|SharedBytes::copy_from_slice(&budget,x).unwrap();
 let mut tags=PacketAnnotations::default();tags.push_tag(MetadataEntry{namespace:*b"TEST",key:bytes(b"x"),value:bytes(b"y")}).unwrap();
 let ts=Some(Timestamp::new(7,TimeBase::new(1,25).unwrap()));
 let p=Packet::new(StreamId(3),Epoch(5),bytes(&wire),PacketHeader{pts:ts,dts:ts,duration:ts,position:Some(29),flags:PacketFlags{key:true,corrupt:true,..Default::default()}},tags).unwrap();
 let mut f=Filter::new(128,MemoryBudget::new(wire.len()),p.stream(),p.epoch()).unwrap();let q=f.transform(&p).unwrap();
 assert_eq!(q.payload().as_slice()[7*80+4],98);assert_eq!(q.metadata()[0].value.as_slice(),b"y");
 assert_eq!((q.pts(),q.dts(),q.duration(),q.position(),q.flags()),(p.pts(),p.dts(),p.duration(),p.position(),p.flags()));
 assert!(f.transform(&p).is_err());drop(q);assert!(f.transform(&p).is_ok());
 f.finish().unwrap();assert!(f.transform(&p).is_err());assert!(f.finish().is_err());assert!(f.reset(Epoch(5)).is_err());f.reset(Epoch(6)).unwrap();assert!(f.transform(&p).is_err());
}
