//! Xiph-laced Vorbis I configuration and packet-aligned coded overlap clock.
//! First packet primes overlap (zero output); container trim is not inferred.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId};
fn bad(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,m)}
fn cap(m:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,m)}
struct Bits<'a>{s:&'a[u8],i:usize}
impl Bits<'_>{
    fn take(&mut self,n:usize)->Result<u32>{
        if n>32||n>self.s.len()*8-self.i{return Err(bad("truncated Vorbis setup"))}
        let mut v=0;for j in 0..n{v|=u32::from((self.s[self.i/8]>>(self.i%8))&1)<<j;self.i+=1;}Ok(v)
    }
    fn skip(&mut self,n:usize)->Result<()>{
        if n>self.s.len()*8-self.i{return Err(bad("truncated Vorbis lookup"))}self.i+=n;Ok(())
    }
}
/// Cap expanded codebooks, not just compressed configuration bytes. Ordered
/// lengths and lookup type 1 can represent large tables in very little space.
fn books(s:&[u8])->Result<()>{
    let mut b=Bits{s,i:0};let count=b.take(8)?+1;let mut total=0usize;
    for _ in 0..count{
        if b.take(24)?!=0x564342{return Err(bad("invalid Vorbis codebook signature"))}
        let dim=b.take(16)? as usize;let entries=b.take(24)? as usize;
        if dim==0||entries==0{return Err(bad("zero Vorbis codebook extent"))}
        if dim>32||entries>16384{return Err(cap("Vorbis codebook extent exceeds profile"))}
        total+=entries*dim;
        if total>1_048_576{return Err(cap("Vorbis expanded codebook budget"))}
        if b.take(1)?!=0{
            let mut width=b.take(5)?+1;let mut rem=entries as u32;
            while rem>0{
                if width>32{return Err(bad("Vorbis ordered codeword exceeds 32 bits"))}
                let n=b.take((32-rem.leading_zeros())as usize)?;
                if n>rem{return Err(bad("Vorbis ordered run exceeds entries"))}
                rem-=n;width+=1;
            }
        }else if b.take(1)?==0{b.skip(entries*5)?}else{
            for _ in 0..entries{if b.take(1)?!=0{b.skip(5)?}}
        }
        let k=b.take(4)?;if k==0{continue}if k>2{return Err(bad("reserved Vorbis lookup type"))}
        b.skip(64)?;let width=b.take(4)? as usize+1;b.skip(1)?;
        let words=if k==2{entries*dim}else{
            let (mut lo,mut hi)=(1usize,entries);
            while lo<hi{let mid=lo+(hi-lo+1)/2;
                if mid.checked_pow(dim as u32).is_some_and(|x|x<=entries){lo=mid}else{hi=mid-1}
            }lo
        };b.skip(words*width)?;
    }Ok(())
}
fn comments(h:&[u8])->Result<()>{
    let mut r=h;
    fn pop(r:&mut &[u8])->Result<usize>{let (n,tail)=r.split_at_checked(4).ok_or_else(||bad("short Vorbis comment length"))?;
        *r=tail;Ok(u32::from_le_bytes(n.try_into().unwrap())as usize)}
    fn string(r:&mut &[u8])->Result<()>{let n=pop(r)?;*r=r.get(n..).ok_or_else(||bad("truncated Vorbis comment"))?;Ok(())}
    string(&mut r)?;let n=pop(&mut r)?;if n>1024{return Err(cap("Vorbis comment count"))}
    for _ in 0..n{string(&mut r)?}if r!=[1]{return Err(bad("invalid Vorbis comment framing"))}Ok(())
}
pub struct ParsedPacket{pub packet:Packet,pub coded_samples:u32,pub block_samples:u32}
pub struct Parser{stream:StreamId,epoch:Epoch,modes:Vec<bool>,short:u32,long:u32,previous:Option<u32>}
impl Parser{
 pub fn new(extra:&[u8],stream:StreamId,epoch:Epoch)->Result<Self>{
  if extra.len()>65536||extra.first()!=Some(&2){return Err(bad("Vorbis Xiph config"));}
  let mut pos=1;let mut lens=[0usize;2];for n in &mut lens{loop{let v=*extra.get(pos).ok_or_else(||bad("Vorbis Xiph lacing"))?;pos+=1;*n+=v as usize;if v!=255{break}}}
  let (id,tail)=extra[pos..].split_at_checked(lens[0]).ok_or_else(||bad("Vorbis ID extent"))?;
  let (comment,setup)=tail.split_at_checked(lens[1]).ok_or_else(||bad("Vorbis comment extent"))?;
  if id.len()!=30||!id.starts_with(b"\x01vorbis")||id[7..11]!=[0;4]||id[29]!=1||!matches!(id[11],1|2)||!comment.starts_with(b"\x03vorbis")||!setup.starts_with(b"\x05vorbis"){return Err(bad("Vorbis header profile"));}
  let rate=u32::from_le_bytes(id[12..16].try_into().unwrap());let s=id[28]&15;let l=id[28]>>4;
  if !(8000..=192000).contains(&rate)||s<6||s>l||l>13{return Err(bad("Vorbis block/rate profile"));}
  comments(&comment[7..])?;books(&setup[7..])?;
  let cfg=std::panic::catch_unwind(||oxideav_vorbis::setup::parse_setup_header(setup,id[11])).map_err(|_|bad("Vorbis setup parser panic"))?.map_err(|_|bad("Vorbis setup syntax"))?;
  if cfg.modes.is_empty()||cfg.modes.len()>64{return Err(bad("Vorbis modes"));}
  Ok(Self{stream,epoch,modes:cfg.modes.iter().map(|m|m.blockflag).collect(),short:1<<s,long:1<<l,previous:None})
 }
 pub fn parse(&mut self,p:&Packet)->Result<ParsedPacket>{
  if p.stream()!=self.stream||p.epoch()!=self.epoch{return Err(MediaError::new(ErrorKind::InvalidState,"stale Vorbis parser"));}
  if p.flags().corrupt||p.flags().discard||p.side_data().iter().any(|d|d.kind==fm_core::packet::SideDataKind::CodecConfiguration){return Err(bad("Vorbis packet disallowed annotations"));}
  let b=p.payload().as_slice();if b.is_empty()||b.len()>65536{return Err(bad("Vorbis packet extent"));}
  let mut bits=Bits{s:b,i:0};if bits.take(1)?!=0{return Err(bad("Vorbis audio packet type"));}
  let mode=bits.take(usize::BITS as usize-(self.modes.len()-1).leading_zeros() as usize)? as usize;
  let long=*self.modes.get(mode).ok_or_else(||bad("Vorbis packet mode"))?;
  if long{bits.take(2)?;} // previous/next window flags, not next packet prediction
  let block=if long{self.long}else{self.short};let coded_samples=self.previous.map_or(0,|x|(x+block)/4);
  self.previous=Some(block);Ok(ParsedPacket{packet:p.clone(),coded_samples,block_samples:block})
 }
 pub fn reset(&mut self,e:Epoch)->Result<()>{if e<=self.epoch{return Err(bad("Vorbis parser reset epoch"));}self.epoch=e;self.previous=None;Ok(())}
}
pub fn fixture(mut input:&[u8])->Result<Vec<u8>>{
 fn record<'a>(input:&mut &'a[u8])->Result<&'a[u8]>{let h=input.get(..4).ok_or_else(||bad("Vorbis fixture lacing"))?;let n=u32::from_le_bytes(h.try_into().unwrap())as usize;let b=input.get(4..4+n).ok_or_else(||bad("Vorbis fixture truncated"))?;*input=&input[4+n..];Ok(b)}
 if input.len()>4*1024*1024{return Err(cap("Vorbis fixture cap"));}
 let extra=record(&mut input)?;let mut p=crate::parser::ParserCatalog::new()?.open_vorbis("vorbis",extra,StreamId(0),Epoch(0))?;let mut out=vec![];
 while !input.is_empty(){let b=record(&mut input)?;let q=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&MemoryBudget::new(b.len()),b)?,Default::default(),Default::default())?;let r=p.parse(&q)?;if r.packet.payload().as_slice().as_ptr()!=q.payload().as_slice().as_ptr()||r.packet.pts()!=q.pts(){return Err(bad("Vorbis parser copy/timing"));}out.extend_from_slice(&r.coded_samples.to_le_bytes());}
 Ok(out)
}
#[cfg(test)]mod tests{use super::*;#[test]fn block_overlap_and_reset(){let mut p=Parser{stream:StreamId(0),epoch:Epoch(0),modes:vec![false,true],short:256,long:2048,previous:None};let q=|x|Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&MemoryBudget::new(1),&[x]).unwrap(),Default::default(),Default::default()).unwrap();assert_eq!(p.parse(&q(0)).unwrap().coded_samples,0);assert_eq!(p.parse(&q(2)).unwrap().coded_samples,576);assert!(p.parse(&q(1)).is_err());assert_eq!(p.parse(&q(2)).unwrap().coded_samples,1024);p.reset(Epoch(1)).unwrap();assert!(p.parse(&q(0)).is_err());}}
