//! Packet-aligned VP8/VP9 visible-frame prefix classification. Packet extent,
//! timestamps and position are caller-supplied; this is not raw stream framing,
//! entropy validation, superframe splitting, or reordered display handling.
use fm_core::{Epoch, ErrorKind, MediaError, Packet, Result, StreamId};
use fm_core::cancellation::CancellationToken;

const MAX_PACKET:usize=4*1024*1024;
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn unsupported(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
#[derive(Clone, Copy,Debug,Eq,PartialEq)]
pub enum Kind {Vp8,Vp9}
#[derive(Debug)]
pub struct ParsedPacket{pub packet:Packet,pub key:bool}
pub struct Parser{kind:Kind,stream:StreamId,epoch:Epoch}
impl Parser{
    pub fn new(kind:Kind,stream:StreamId,epoch:Epoch)->Self{Self{kind,stream,epoch}}
    /// Returns an immutable shared packet and separately derived key indicator.
    /// No implicit replacement of packet flags, annotations, clock or position.
    pub fn parse(&self,packet:&Packet,token:&CancellationToken)->Result<ParsedPacket>{
        token.check()?;
        if packet.stream()!=self.stream||packet.epoch()!=self.epoch{return Err(MediaError::new(ErrorKind::InvalidState,"VP parser stale stream or epoch"))}
        if packet.flags().corrupt||packet.flags().discard{return Err(unsupported("VP parser corrupt/discard packet"))}
        let b=packet.payload().as_slice();
        if b.len()>MAX_PACKET{return Err(MediaError::new(ErrorKind::ResourceLimit,"VP packet cap"))}
        let key=match self.kind{Kind::Vp8=>vp8(b)?,Kind::Vp9=>vp9(b)?};
        Ok(ParsedPacket{packet:packet.clone(),key})
    }
    pub fn reset(&mut self,epoch:Epoch)->Result<()>{
        if epoch<=self.epoch{return Err(MediaError::new(ErrorKind::InvalidState,"VP parser reset requires newer epoch"))}
        self.epoch=epoch;Ok(())
    }
}
fn vp8(data:&[u8])->Result<bool>{
    let hdr=data.get(..3).ok_or_else(||bad("VP8 short frame tag"))?;
    let tag=u32::from_le_bytes([hdr[0],hdr[1],hdr[2],0]);
    if tag&16==0||((tag>>1)&7)>3{return Err(unsupported("VP8 visible version 0..3 frame required"))}
    let key=tag&1==0;
    let offset=if key{
        let hdr=data.get(..10).ok_or_else(||bad("VP8 short keyframe header"))?;
        if hdr[3..6]!=[0x9d,1,0x2a]{return Err(bad("VP8 keyframe signature"))}
        let w=u16::from_le_bytes([hdr[6],hdr[7]])&0x3fff;
        let h=u16::from_le_bytes([hdr[8],hdr[9]])&0x3fff;
        if w==0||h==0{return Err(bad("VP8 zero keyframe dimensions"))}
        10
    }else{3};
    let size=(tag>>5)as usize;
    if size==0||size>=data.len()-offset{return Err(bad("VP8 first partition extent"))}
    Ok(key)
}
struct Bits<'a>{data:&'a[u8],pos:usize}
impl Bits<'_>{
    fn take(&mut self,n:usize)->Result<u32>{
        let mut v=0;for _ in 0..n{let b=self.data.get(self.pos/8).ok_or_else(||bad("VP9 truncated header"))?;v=(v<<1)|u32::from((b>>(7-self.pos%8))&1);self.pos+=1;}Ok(v)
    }
}
fn vp9(data:&[u8])->Result<bool>{
    if let Some(&m)=data.last(){if m&0xe0==0xc0{
        let n=2+usize::from((m&7)+1)*usize::from(((m>>3)&3)+1);
        if data.len()>=n&&data[data.len()-n]==m{return Err(unsupported("VP9 superframe outside packet parser profile"))}
    }}
    let mut b=Bits{data,pos:0};
    if b.take(2)?!=2{return Err(bad("VP9 frame marker"))}
    let profile=b.take(1)?|(b.take(1)?<<1);
    if profile==3&&b.take(1)?!=0{return Err(bad("VP9 reserved profile bit"))}
    if b.take(1)?!=0{return Err(unsupported("VP9 show-existing outside packet parser profile"))}
    let key=b.take(1)?==0;
    if b.take(1)?!=1{return Err(unsupported("VP9 visible frame required"))}
    b.take(1)?; // error resilient
    if key&&b.take(24)?!=0x498342{return Err(bad("VP9 keyframe sync code"))}
    if b.pos>=data.len()*8{return Err(bad("VP9 frame missing coded payload"))}
    Ok(key)
}
#[cfg(test)]
mod tests{
    use super::*;
    use fm_core::{MemoryBudget,SharedBytes,TimeBase,Timestamp,packet::{PacketHeader,PacketFlags}};
    use fm_core::cancellation::CancellationSource;
    #[test]fn prefix_classification_shares_storage_and_preserves_caller_clock(){
        let t=CancellationSource::new(None).token();
        for (kind,key,data) in [(Kind::Vp8,true,&[0x30,0,0,0x9d,1,0x2a,1,0,1,0,0,0][..]),(Kind::Vp8,false,&[0x31,0,0,1,2][..]),(Kind::Vp9,true,&[0x82,0x49,0x83,0x42,1][..]),(Kind::Vp9,false,&[0x86,1][..])]{
            let mut parser=Parser::new(kind,StreamId(1),Epoch(1));let budget=MemoryBudget::new(data.len());
            let tb=TimeBase::new(1,25).unwrap();
            let q=Packet::new(StreamId(1),Epoch(1),SharedBytes::copy_from_slice(&budget,data).unwrap(),
                PacketHeader{pts:Some(Timestamp::new(-8,tb)),dts:None,duration:Some(Timestamp::new(1,tb)),position:Some(71),flags:PacketFlags{key:!key,..Default::default()}},Default::default()).unwrap();
            let p=parser.parse(&q,&t).unwrap();assert_eq!(p.key,key);assert_eq!(p.packet.flags(),q.flags());assert_eq!(p.packet.payload().as_slice().as_ptr(),q.payload().as_slice().as_ptr());assert_eq!((p.packet.pts(),p.packet.dts(),p.packet.duration(),p.packet.position()),(q.pts(),q.dts(),q.duration(),q.position()));
            assert!(parser.reset(Epoch(1)).is_err());parser.reset(Epoch(2)).unwrap();assert!(parser.parse(&q,&t).is_err());
        }
    }
    #[test]fn invalid_hidden_and_superframe_rejected(){
        assert!(vp8(&[0x01,0,0,1]).is_err());assert!(vp8(&[0x30,0,0,1]).is_err());
        assert!(vp9(&[0x84,1]).is_err());assert!(vp9(&[0x88,1]).is_err());assert!(vp9(&[0x82,0,0,0,1]).is_err());
        assert!(vp9(&[0x86,1,0xc0,2,0xc0]).is_err());
    }
}
