//! H.264 / HEVC metadata BSF AUD-only profile. Canonical Annex B, one
//! self-contained IDR access unit with a single I-slice, parameter sets and
//! optional SEI. Preserve all non-AUD bytes, no coded picture parsing beyond
//! first-slice framing. No length-prefix, multiview/layer, inter-picture,
//! multislice or arbitrary metadata transformation.
use fm_core::{BufferPool,Epoch,ErrorKind,MediaError,MemoryBudget,Packet,Result,StreamId};
use fm_core::packet::{PacketAnnotations,PacketHeader,SideDataKind};
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum Codec{H264,Hevc}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum Mode{Pass,Insert,Remove}
pub struct AudFilter{codec:Codec,mode:Mode,budget:MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool}
const H264_AUD:&[u8]=&[0,0,0,1,9,0x10];
const HEVC_AUD:&[u8]=&[0,0,0,1,0x46,1,0x10];
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid canonical single-IDR Annex B AUD profile")}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed AUD BSF or stale stream/epoch")}
fn limit()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"AUD packet extent")}
fn prefix(c:Codec)->&'static[u8]{match c{Codec::H264=>H264_AUD,Codec::Hevc=>HEVC_AUD}}
fn code(b:&[u8])->usize{if b.starts_with(&[0,0,0,1]){4}else if b.starts_with(&[0,0,1]){3}else{0}}
fn h264_intra(b:&[u8])->Result<()>{
    let mut at=0usize;
    let mut bit=||{let byte=*b.get(at/8).ok_or_else(bad)?;let v=(byte>>(7-at%8))&1;at+=1;Ok::<u8,MediaError>(v)};
    let mut ue=||{let mut n=0;while bit()?==0{n+=1;if n>8{return Err(bad());}}let mut x=1u32;for _ in 0..n{x=(x<<1)|u32::from(bit()?);}Ok::<u32,MediaError>(x-1)};
    if ue()?!=0||!matches!(ue()?,2|7){return Err(bad());}Ok(())
}
fn validate(c:Codec,input:&[u8])->Result<bool>{
    if input.len()>crate::MAX_CODED_VIDEO_BYTES{return Err(limit());}
    if code(input)!=4{return Err(bad());}
    let mut at=0;let mut aud=false;let mut vps=false;let mut sps=false;let mut pps=false;let mut slice=false;let mut count=0;
    while at<input.len(){
        count+=1;if count>32{return Err(bad());}
        let n=code(&input[at..]);if n==0{return Err(bad());}
        let start=at+n;
        // Search the next Annex B start code, including its optional zero-byte.
        let rel=input[start..].windows(3).position(|w|w==[0,0,1]);
        let end=match rel{None=>input.len(),Some(r)=>{let p=start+r;if p>start&&input[p-1]==0{p-1}else{p}}};
        if end<=start{return Err(bad());}
        let body=&input[start..end];
        match c{
            Codec::H264=>{
                if body[0]&0x80!=0||body.len()<2{return Err(bad());}
                match body[0]&31{
                    9 if at==0&&&input[at..end]==prefix(c)=>aud=true,
                    7 if !sps&&!slice=>sps=true,
                    8 if sps&&!pps&&!slice=>pps=true,
                    6 if !slice=>(),
                    5 if sps&&pps&&!slice&&body[0]&0x60!=0=>{h264_intra(&body[1..])?;slice=true;},
                    _=>return Err(bad())
                }
            },
            Codec::Hevc=>{
                if body.len()<3||body[0]&0x81!=0||body[1]!=1{return Err(bad());}
                match (body[0]>>1)&63{
                    35 if at==0&&&input[at..end]==prefix(c)=>aud=true,
                    32 if !vps&&!slice=>vps=true,
                    33 if vps&&!sps&&!slice=>sps=true,
                    34 if sps&&!pps&&!slice=>pps=true,
                    39 if !slice=>(),
                    40 if slice=>(),
                    19|20 if vps&&sps&&pps&&!slice&&body[2]&0x80!=0=>slice=true,
                    _=>return Err(bad())
                }
            }
        }
        at=end;
    }
    if !slice||!sps||!pps||c==Codec::Hevc&&!vps{return Err(bad());}Ok(aud)
}
impl AudFilter{
    pub fn new(codec:Codec,mode:Mode,budget:MemoryBudget,stream:StreamId,epoch:Epoch)->Self{Self{codec,mode,budget,stream,epoch,closed:false}}
    pub fn transform(&mut self,input:&Packet)->Result<Packet>{
        if self.closed||input.stream()!=self.stream||input.epoch()!=self.epoch{return Err(state());}
        if input.flags().corrupt||input.flags().discard{return Err(bad());}
        let raw=input.payload().as_slice();let present=validate(self.codec,raw)?;
        // Pinned H.264 oracle duplicates pre-existing AUD on insert; avoid claiming an idempotent mode.
        if self.codec==Codec::H264&&self.mode==Mode::Insert&&present{return Err(MediaError::new(ErrorKind::Unsupported,"H264 insert requires absent AUD"));}
        let insert=self.mode==Mode::Insert&&!present;let remove=self.mode==Mode::Remove&&present;
        let mut a=PacketAnnotations::default();
        for entry in input.side_data(){if (insert||remove)&&!matches!(entry.kind,SideDataKind::DisplayMatrix|SideDataKind::MasteringDisplay|SideDataKind::ContentLight){return Err(MediaError::new(ErrorKind::Unsupported,"AUD BSF cannot certify changed side-data offsets"));}a.push_side(entry.clone())?;}
        for tag in input.metadata(){a.push_tag(tag.clone())?;}
        let head=prefix(self.codec);
        let payload=if insert{
            let n=raw.len().checked_add(head.len()).filter(|&n|n<=crate::MAX_CODED_VIDEO_BYTES).ok_or_else(limit)?;
            let pool=BufferPool::new(&self.budget,n,1)?;let mut w=pool.acquire(n)?;let (a,b)=w.as_mut_slice().split_at_mut(head.len());a.copy_from_slice(head);b.copy_from_slice(raw);w.freeze()
        }else if remove {input.payload().slice(head.len()..raw.len())?}else{input.payload().clone()};
        Packet::new(self.stream,self.epoch,payload,PacketHeader{pts:input.pts(),dts:input.dts(),duration:input.duration(),position:input.position(),flags:input.flags()},a)
    }
    pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state());}self.closed=true;Ok(())}
    pub fn reset(&mut self,epoch:Epoch)->Result<()>{if epoch.0<=self.epoch.0{return Err(state());}self.epoch=epoch;self.closed=false;Ok(())}
}
#[cfg(test)]
mod tests{
use super::*;use fm_core::SharedBytes;
fn packet(b:&[u8])->Packet{Packet::new(StreamId(0),Epoch(1),SharedBytes::copy_from_slice(&MemoryBudget::new(b.len()),b).unwrap(),Default::default(),Default::default()).unwrap()}
const AU:&[u8]=&[0,0,0,1,0x67,0x80,0,0,0,1,0x68,0x80,0,0,1,0x65,0xb0];
#[test]fn idr_insert_remove_and_budget(){let p=packet(AU);let mut i=AudFilter::new(Codec::H264,Mode::Insert,MemoryBudget::new(AU.len()+6),StreamId(0),Epoch(1));let q=i.transform(&p).unwrap();assert_eq!(&q.payload().as_slice()[..6],H264_AUD);assert!(i.transform(&q).is_err());let mut d=AudFilter::new(Codec::H264,Mode::Remove,MemoryBudget::new(0),StreamId(0),Epoch(1));assert_eq!(d.transform(&q).unwrap().payload().as_slice(),AU);assert_eq!(d.transform(&q).unwrap().payload().as_slice().as_ptr(),q.payload().as_slice()[6..].as_ptr());assert!(AudFilter::new(Codec::H264,Mode::Insert,MemoryBudget::new(AU.len()+5),StreamId(0),Epoch(1)).transform(&p).is_err());d.finish().unwrap();assert!(d.transform(&p).is_err());assert!(d.reset(Epoch(1)).is_err());}
#[test]fn rejects_duplicate_aud_and_non_idr(){let mut b=H264_AUD.to_vec();b.extend(H264_AUD);b.extend(AU);assert!(validate(Codec::H264,&b).is_err());let mut b=AU.to_vec();let n=b.len();b[n-2]=0x41;assert!(validate(Codec::H264,&b).is_err());b[n-2]=0x65;b[n-1]=0xc0;assert!(validate(Codec::H264,&b).is_err());assert!(validate(Codec::H264,&AU[..10]).is_err());}
}

/// Explicit SEI removal subset of filter_units. H.264 type 6, HEVC 39/40.
/// May discard captions/HDR/other in-band metadata by caller request. Never
/// implicit; side data is refused when payload changes rather than silently
/// claiming its consistency. Other NAL units stay byte-for-byte identical.
pub struct SeiFilter{codec:Codec,budget:MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool}
impl SeiFilter{
    pub fn new(codec:Codec,budget:MemoryBudget,stream:StreamId,epoch:Epoch)->Self{Self{codec,budget,stream,epoch,closed:false}}
    pub fn transform(&mut self,input:&Packet)->Result<Packet>{
        if self.closed||input.stream()!=self.stream||input.epoch()!=self.epoch{return Err(state());}
        if input.flags().corrupt||input.flags().discard{return Err(bad());}
        let b=input.payload().as_slice();validate(self.codec,b)?;
        let mut ranges=[(0usize,0usize);32];let(mut at,mut count,mut length)=(0usize,0usize,0usize);
        while at<b.len(){
            let start=at+code(&b[at..]);
            let end=match b[start..].windows(3).position(|w|w==[0,0,1]){None=>b.len(),Some(r)=>{let p=start+r;if p>start&&b[p-1]==0{p-1}else{p}}};
            let sei=match self.codec{Codec::H264=>b[start]&31==6,Codec::Hevc=>matches!((b[start]>>1)&63,39|40)};
            if !sei{ranges[count]=(at,end);count+=1;length+=end-at;}
            at=end;
        }
        let changed=length!=b.len();
        if changed&&!input.side_data().is_empty(){return Err(MediaError::new(ErrorKind::Unsupported,"SEI removal needs explicit side-data reconciliation"));}
        let mut a=PacketAnnotations::default();for e in input.side_data(){a.push_side(e.clone())?;}for e in input.metadata(){a.push_tag(e.clone())?;}
        let payload=if changed{
            let pool=BufferPool::new(&self.budget,length,1)?;let mut w=pool.acquire(length)?;
            let mut off=0;for &(a,z) in &ranges[..count]{let len=z-a;w.as_mut_slice()[off..off+len].copy_from_slice(&b[a..z]);off+=len;}w.freeze()
        }else{input.payload().clone()};
        Packet::new(self.stream,self.epoch,payload,PacketHeader{pts:input.pts(),dts:input.dts(),duration:input.duration(),position:input.position(),flags:input.flags()},a)
    }
    pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state());}self.closed=true;Ok(())}
    pub fn reset(&mut self,epoch:Epoch)->Result<()>{if epoch.0<=self.epoch.0{return Err(state());}self.epoch=epoch;self.closed=false;Ok(())}
}
#[cfg(test)]
mod sei_tests{
    use super::*;use fm_core::SharedBytes;
    #[test]fn removal_preserves_all_other_bytes_and_noop_is_zero_copy(){
        let base=[0,0,0,1,0x67,0x80,0,0,0,1,0x68,0x80,0,0,1,0x65,0xb0];
        let mut b=base[..12].to_vec();b.extend([0,0,1,6,0x80]);b.extend(&base[12..]);
        let p=Packet::new(StreamId(0),Epoch(1),SharedBytes::copy_from_slice(&MemoryBudget::new(b.len()),&b).unwrap(),Default::default(),Default::default()).unwrap();
        let mut s=SeiFilter::new(Codec::H264,MemoryBudget::new(base.len()),StreamId(0),Epoch(1));
        let q=s.transform(&p).unwrap();assert_eq!(q.payload().as_slice(),base);
        assert_eq!(s.transform(&q).unwrap().payload().as_slice().as_ptr(),q.payload().as_slice().as_ptr());
    }
}
