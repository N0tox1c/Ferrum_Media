//! H.264 redundant PPS canonicalization, bounded constrained-baseline
//! CAVLC frame-coded I/P, 1 active reference, POC type0/2, in-band SPS/PPS.
//! Set pic_init_qp_minus26=0 and weighted_pred_flag=1; compensate slice
//! QP and insert identity P weighting. No CABAC, B/field/FMO/redundant
//! slices, extradata rewrite, pre-existing weighting or arbitrary PPS IDs.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::packet::{PacketHeader,PacketAnnotations};
const CAP:usize=512<<10;
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid or unsupported AVC PPS normalization profile")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed or stale AVC PPS filter")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"AVC PPS normalization extent")}
struct Bits{raw:Vec<u8>,p:usize,end:usize}
impl Bits{
 fn new(nal:&[u8])->Result<Self>{
 let b=nal.get(1..).ok_or_else(bad)?;if b.is_empty()||b.len()>CAP{return Err(bad())}
 let mut raw=Vec::new();raw.try_reserve_exact(b.len()).map_err(|_|cap())?;let mut zeros=0;
 for (i,&v) in b.iter().enumerate(){if zeros==2{if v==3{if b.get(i+1).is_none_or(|&x|x>3){return Err(bad())}zeros=0;continue}if v<3{return Err(bad())}}
 raw.push(v);zeros=if v==0{zeros+1}else{0};
 }
 // Byte-aligned Annex B may carry trailing_zero_8bits after RBSP.
 while raw.last()==Some(&0){raw.pop();}
 let last=*raw.last().ok_or_else(bad)?;let end=raw.len()*8-last.trailing_zeros()as usize;
 Ok(Self{raw,p:0,end})
 }
 fn read(&mut self,n:usize)->Result<u32>{if n>32||self.p+n>=self.end{return Err(bad())}let mut x=0;for _ in 0..n{x=(x<<1)|u32::from(self.bit(self.p));self.p+=1}Ok(x)}
 fn bit(&self,p:usize)->u8{(self.raw[p/8]>>(7-p%8))&1}
 fn ue(&mut self)->Result<u32>{let mut z=0;while self.read(1)?==0{z+=1;if z>16{return Err(bad())}}Ok((1u32<<z)-1+self.read(z)?)}
 fn se(&mut self)->Result<i32>{let v=self.ue()?as i32;Ok(if v&1!=0{(v+1)/2}else{-v/2})}
}
#[derive(Clone,Copy,PartialEq,Eq,Debug)]struct Sps{id:u32,fb:usize,poc:usize}
#[derive(Clone,Copy,PartialEq,Eq,Debug)]struct Pps{id:u32,qp:i32}
fn sps(n:&[u8])->Result<Sps>{
 let mut b=Bits::new(n)?;
 if b.read(8)?!=66||b.read(8)?&3!=0||b.read(8)?==0{return Err(bad())}
 let id=b.ue()?;let fb=b.ue()?;let order=b.ue()?;if id!=0||fb>12{return Err(bad())}
 let poc=match order{0=>{let v=b.ue()?;if v>12{return Err(bad())}(v+4)as usize},2=>0,_=>return Err(bad())};
 if b.ue()?>1||b.read(1)?!=0||b.ue()?>255||b.ue()?>255||b.read(1)?!=1{return Err(bad())}
 Ok(Sps{id,fb:(fb+4)as usize,poc})
}
fn se_bits(v:i32)->Vec<u8>{
 let code=(if v>0{2*v-1}else{-2*v})as u32+1;let width=32-code.leading_zeros();
 let mut out=vec![0;width as usize-1];for i in (0..width).rev(){out.push(((code>>i)&1)as u8)}out
}
fn rewrite(nal:&[u8],b:&Bits,changes:&[(usize,usize,Vec<u8>)])->Result<Vec<u8>>{
 let mut bits=Vec::new();bits.try_reserve_exact(b.end+128).map_err(|_|cap())?;let mut at=0;
 for (s,e,v) in changes{if *s<at||*e<*s||*e>=b.end{return Err(bad())}for i in at..*s{bits.push(b.bit(i))}bits.extend(v);at=*e}
 for i in at..b.end{bits.push(b.bit(i))}
 let mut out=Vec::new();out.try_reserve_exact(nal.len()+32).map_err(|_|cap())?;out.push(nal[0]);let mut zeros=0;
 for chunk in bits.chunks(8){let mut v=0u8;for &x in chunk{v=(v<<1)|x}v<<=8-chunk.len();if zeros==2&&v<=3{out.push(3);zeros=0}out.push(v);zeros=if v==0{zeros+1}else{0};}
 Ok(out)
}
fn pps(n:&[u8],s:Sps)->Result<(Pps,Vec<u8>)>{
 let mut b=Bits::new(n)?;let id=b.ue()?;
 if id!=0||b.ue()?!=s.id||b.read(1)?!=0||b.read(1)?!=0||b.ue()?!=0||b.ue()?!=0||b.ue()?!=0{return Err(bad())}
 let wp=b.p;if b.read(1)?!=0||b.read(2)?!=0{return Err(bad())}
 let start=b.p;let qp=b.se()?;let end=b.p;
 if !(-26..=25).contains(&qp)||b.se()?!=0||!(-12..=12).contains(&b.se()?){return Err(bad())}
 b.read(1)?;b.read(1)?;if b.read(1)?!=0||b.p+1!=b.end{return Err(bad())}
 Ok((Pps{id,qp},rewrite(n,&b,&[(wp,wp+1,vec![1]),(start,end,vec![1])])?))
}
fn slice(n:&[u8],s:Sps,p:Pps)->Result<Vec<u8>>{
 let mut b=Bits::new(n)?;let typ=n[0]&31;let reference=(n[0]>>5)&3!=0;
 if b.ue()?!=0{return Err(bad())}let slice=b.ue()?;if slice>9{return Err(bad())}let i=match slice%5{0 if typ==1=>false,2 if typ==5=>true,_=>return Err(bad())};
 if b.ue()?!=p.id{return Err(bad())}b.read(s.fb)?;
 if i{b.ue()?;}if s.poc!=0{b.read(s.poc)?;}
 if !i{if b.read(1)?!=0&&b.ue()?!=0{return Err(bad())}if b.read(1)?!=0{return Err(bad())}}
 let weight=b.p;
 if reference{if i{b.read(2)?;}else if b.read(1)?!=0{return Err(bad())}}
 let start=b.p;let q=b.se()?;let end=b.p;
 let delta=p.qp.checked_add(q).ok_or_else(bad)?;if !(-26..=25).contains(&delta){return Err(bad())}
 let mut edits=Vec::new();if !i{edits.push((weight,weight,vec![1,1,0,0]))}edits.push((start,end,se_bits(delta)));rewrite(n,&b,&edits)
}
fn next(b:&[u8],at:usize)->Option<usize>{let pos=b.get(at..)?.windows(3).position(|w|w==[0,0,1])?+at;Some(if pos>at&&b[pos-1]==0{pos-1}else{pos})}
fn prefix(b:&[u8],at:usize)->usize{if b.get(at..at+4)==Some(&[0,0,0,1]){4}else{3}}
fn transform(b:&[u8],mut s:Option<Sps>,mut p:Option<Pps>)->Result<(Vec<u8>,Option<Sps>,Option<Pps>)>{
 if b.len()>CAP||next(b,0)!=Some(0){return Err(bad())}
 let mut at=0;let mut out=Vec::new();out.try_reserve(b.len()+64).map_err(|_|cap())?;
 let mut vcl=false;let mut count=0;
 loop{let start=at+prefix(b,at);let end=next(b,start).unwrap_or(b.len());let n=b.get(start..end).ok_or_else(bad)?;let t=*n.first().ok_or_else(bad)?;if t&128!=0||n.len()<2||vcl{return Err(bad())}
 let mut owned=None;
 match t&31{
 7=>{let v=sps(n)?;if s.is_some_and(|x|x!=v){return Err(bad())}s=Some(v)},
 8=>{let (q,v)=pps(n,s.ok_or_else(bad)?)?;p=Some(q);owned=Some(v)},
 1|5=>{owned=Some(slice(n,s.ok_or_else(bad)?,p.ok_or_else(bad)?)?);vcl=true},
 6|9=>{},_=>return Err(bad())
 }
 count+=1;if count>32{return Err(cap())}let payload=owned.as_deref().unwrap_or(n);
 if out.len()+4+payload.len()>CAP{return Err(cap())}out.try_reserve(4+payload.len()).map_err(|_|cap())?;
 out.extend_from_slice(&b[at..start]);out.extend_from_slice(payload);
 if end==b.len(){break}at=end;
 }
 if !vcl{return Err(bad())}Ok((out,s,p))
}
pub struct Filter{budget:MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool,s:Option<Sps>,p:Option<Pps>}
impl Filter{
 pub fn new(budget:MemoryBudget,stream:StreamId,epoch:Epoch)->Self{Self{budget,stream,epoch,closed:false,s:None,p:None}}
 pub fn transform(&mut self,p:&Packet)->Result<Packet>{
 if self.closed||p.stream()!=self.stream||p.epoch()!=self.epoch{return Err(state())}
 if p.flags().corrupt||p.flags().discard||!p.side_data().is_empty(){return Err(bad())}
 let (b,s,pps)=transform(p.payload().as_slice(),self.s,self.p)?;
 let mut tags=PacketAnnotations::default();for tag in p.metadata(){tags.push_tag(tag.clone())?}
 let q=Packet::new(self.stream,self.epoch,SharedBytes::copy_from_slice(&self.budget,&b)?,PacketHeader{pts:p.pts(),dts:p.dts(),duration:p.duration(),position:p.position(),flags:p.flags()},tags)?;
 self.s=s;self.p=pps;Ok(q)
 }
 pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state())}self.closed=true;Ok(())}
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(state())}*self=Self::new(self.budget.clone(),self.stream,e);Ok(())}
}
pub fn fixture(mut input:&[u8])->Result<Vec<u8>>{
 if input.is_empty()||input.len()>16<<20{return Err(cap())}let budget=MemoryBudget::new(CAP*2);let s=StreamId(0);let e=Epoch(0);let clock=TimeBase::new(1,25)?;
 let mut f=crate::bsf::BsfCatalog::new()?.open_h264_pps76("h264_redundant_pps",budget.clone(),s,e)?;let mut i=0i64;let mut pos=0u64;let mut out=Vec::new();
 while !input.is_empty(){let h=input.get(..4).ok_or_else(bad)?;let n=u32::from_le_bytes(h.try_into().unwrap())as usize;input=&input[4..];let b=input.get(..n).ok_or_else(bad)?;input=&input[n..];let t=Some(Timestamp::new(i,clock));let p=Packet::new(s,e,SharedBytes::copy_from_slice(&budget,b)?,PacketHeader{pts:t,dts:t,duration:Some(Timestamp::new(1,clock)),position:Some(pos),..Default::default()},Default::default())?;
 let q=f.transform(&p)?;if q.pts()!=p.pts()||q.dts()!=p.dts()||q.duration()!=p.duration()||q.position()!=p.position()||q.flags()!=p.flags(){return Err(bad())}let d=q.payload().as_slice();out.try_reserve(4+d.len()).map_err(|_|cap())?;out.extend_from_slice(&(d.len()as u32).to_le_bytes());out.extend_from_slice(d);i+=1;pos+=n as u64;
 }f.finish()?;Ok(out)
}
#[test]fn exp_golomb_and_close(){assert_eq!(se_bits(0),[1]);assert_eq!(se_bits(-6),[0,0,0,1,1,0,1]);let mut f=Filter::new(MemoryBudget::new(128),StreamId(0),Epoch(0));f.finish().unwrap();assert!(f.finish().is_err());assert!(f.reset(Epoch(0)).is_err());f.reset(Epoch(1)).unwrap();assert!(f.finish().is_ok())}
