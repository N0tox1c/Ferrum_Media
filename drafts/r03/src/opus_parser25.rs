//! RFC 6716 packet-aligned Opus TOC and frame sizing, mapping-family-0 raw packets.
//! Supports CBR/VBR codes 0..3, including explicit padding. No container,
//! self-delimited multistream, DTX/zero-length frames, entropy validation,
//! packet-loss repair, audible trimming or decoding. Derived coded duration
//! is separate from unchanged caller timestamps/position/metadata.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};
use fm_core::cancellation::{CancellationSource,CancellationToken};
use fm_core::packet::PacketHeader;
const MAX_PACKET:usize=65_536;
const MAX_FRAMES:usize=48;
const MAX_FRAME:usize=1275;
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn unsupported(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}
#[derive(Clone,Debug,Eq,PartialEq)]
pub struct Header {
    pub toc:u8,pub stereo:bool,pub frame_samples:u16,pub coded_samples:u16,
    pub frames:u8,pub frame_sizes:[u16;MAX_FRAMES],pub padding:usize,
}
fn octet(b:&[u8],p:&mut usize)->Result<u8>{
    let x=*b.get(*p).ok_or_else(||bad("truncated Opus packet header"))?;*p+=1;Ok(x)
}
fn size(b:&[u8],p:&mut usize)->Result<usize>{
    let x=usize::from(octet(b,p)?);
    if x<252{Ok(x)}else{Ok(x+4*usize::from(octet(b,p)?))}
}
impl Header{
    pub fn parse(b:&[u8])->Result<Self>{
        if b.len()>MAX_PACKET{return Err(MediaError::new(ErrorKind::ResourceLimit,"Opus packet cap"))}
        let mut p=0;let toc=octet(b,&mut p)?;let c=toc>>3;
        let frame_samples:u16=match c{0..=11=>[480,960,1920,2880][usize::from(c&3)],12..=15=>480<<(c&1),_=>120<<(c&3)};
        let mut sizes=[0u16;MAX_FRAMES];let mut padding=0usize;
        let (frames,vbr)=match toc&3{
            0=>(1,false),1=>(2,false),2=>(2,true),_=>{
                let ctrl=octet(b,&mut p)?;
                let n=usize::from(ctrl&63);
                if n==0||n>MAX_FRAMES{return Err(bad("invalid Opus frame count"))}
                if ctrl&64!=0{
                    loop{let v=usize::from(octet(b,&mut p)?);padding=padding.checked_add(if v==255{254}else{v}).ok_or_else(||bad("Opus padding overflow"))?;
                         if padding>b.len()-p{return Err(bad("Opus padding exceeds packet"))}
                         if v!=255{break}}
                }
                (n,ctrl&128!=0)
            }
        };
        let duration=usize::from(frame_samples)*frames;
        if duration>5760{return Err(bad("Opus coded duration exceeds 120ms"))}
        let end=b.len().checked_sub(padding).ok_or_else(||bad("Opus padding beyond packet"))?;
        if end<p{return Err(bad("Opus packet metadata overlaps padding"))}
        if vbr{
            let mut used=0usize;
            for x in sizes.iter_mut().take(frames-1){
                let n=size(&b[..end],&mut p)?;if n==0||n>MAX_FRAME{return Err(unsupported("empty/oversized Opus frame"))}
                used=used.checked_add(n).ok_or_else(||bad("Opus VBR extent overflow"))?;*x=n as u16;
            }
            let last=(end-p).checked_sub(used).ok_or_else(||bad("Opus VBR sizes exceed packet"))?;
            if last==0||last>MAX_FRAME{return Err(unsupported("empty/oversized final Opus frame"))}
            sizes[frames-1]=last as u16;
        }else{
            let rest=end-p;
            if rest%frames!=0{return Err(bad("Opus CBR payload not divisible by frame count"))}
            let n=rest/frames;
            if n==0||n>MAX_FRAME{return Err(unsupported("empty/oversized Opus CBR frame"))}
            sizes[..frames].fill(n as u16);
        }
        Ok(Self{toc,stereo:toc&4!=0,frame_samples,coded_samples:duration as u16,frames:frames as u8,frame_sizes:sizes,padding})
    }
}
#[derive(Debug)]
pub struct ParsedPacket{pub packet:Packet,pub header:Header}
pub struct Parser{stream:StreamId,epoch:Epoch}
impl Parser{
    pub fn new(stream:StreamId,epoch:Epoch)->Self{Self{stream,epoch}}
    pub fn parse(&self,packet:&Packet,token:&CancellationToken)->Result<ParsedPacket>{
        token.check()?;
        if packet.stream()!=self.stream||packet.epoch()!=self.epoch{return Err(state("Opus parser stale stream/epoch"))}
        if packet.flags().corrupt||packet.flags().discard{return Err(unsupported("Opus parser marked damaged packet"))}
        Ok(ParsedPacket{packet:packet.clone(),header:Header::parse(packet.payload().as_slice())?})
    }
    pub fn reset(&mut self,epoch:Epoch)->Result<()>{
        if epoch<=self.epoch{return Err(state("Opus parser reset requires newer epoch"))}self.epoch=epoch;Ok(())
    }
}
/// Fixture: repeated big-endian PTS i64, duration i64 (MIN=unknown), length
/// u32, payload. Output includes original fields, TOC coded duration/count,
/// stereo indicator, TOC byte and payload. Diagnostic only.
pub fn fixture(input:&[u8])->Result<Vec<u8>>{
    if input.is_empty(){return Err(bad("empty Opus fixture"))}
    let parser=crate::parser::ParserCatalog::new()?.open_opus("opus",StreamId(0),Epoch(0))?;
    let token=CancellationSource::new(None).token();
    let budget=MemoryBudget::new(MAX_PACKET);
    let time=TimeBase::new(1,48000)?;
    let mut pos=0;let mut output=Vec::new();let mut records=0usize;
    while pos<input.len(){
        records+=1;if records>8192{return Err(bad("Opus fixture too many records"))}
        let head=input.get(pos..pos+20).ok_or_else(||bad("truncated Opus record header"))?;pos+=20;
        let pts=i64::from_be_bytes(head[..8].try_into().map_err(|_|bad("PTS extent"))?);
        let duration=i64::from_be_bytes(head[8..16].try_into().map_err(|_|bad("duration extent"))?);
        let n=u32::from_be_bytes(head[16..20].try_into().map_err(|_|bad("length extent"))?) as usize;
        if n>MAX_PACKET{return Err(MediaError::new(ErrorKind::ResourceLimit,"Opus fixture packet cap"))}
        let data=input.get(pos..pos+n).ok_or_else(||bad("truncated Opus record"))?;pos+=n;
        let p=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,data)?,PacketHeader{
            pts:(pts!=i64::MIN).then(||Timestamp::new(pts,time)),duration:(duration!=i64::MIN).then(||Timestamp::new(duration,time)),
            ..Default::default()},Default::default())?;
        let parsed=parser.parse(&p,&token)?;let h=parsed.header;
        let pkt=parsed.packet;
        output.extend_from_slice(&pkt.pts().map_or(i64::MIN,|t|t.ticks()).to_be_bytes());
        output.extend_from_slice(&pkt.duration().map_or(i64::MIN,|t|t.ticks()).to_be_bytes());
        output.extend_from_slice(&(pkt.payload().len() as u32).to_be_bytes());
        output.extend_from_slice(&h.coded_samples.to_be_bytes());
        output.extend([h.frames,u8::from(h.stereo),h.toc]);output.extend_from_slice(pkt.payload().as_slice());
    }
    Ok(output)
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn toc_all_configs_and_four_packet_codes(){
        for c in 0..32u8{
            let h=Header::parse(&[c<<3,1]).unwrap();
            let expected=if c<12{[480,960,1920,2880][usize::from(c&3)]}else if c<16{480<<(c&1)}else{120<<(c&3)};
            assert_eq!(h.coded_samples,expected);assert_eq!(h.frame_sizes[0],1)
        }
        let h=Header::parse(&[0x99,1,2,3,4]).unwrap();assert_eq!(&h.frame_sizes[..2],&[2,2]);assert_eq!(h.coded_samples,1920);
        let h=Header::parse(&[0x9a,2,1,2,3]).unwrap();assert_eq!(&h.frame_sizes[..2],&[2,1]);
        let h=Header::parse(&[0x9b,0xc3,2,1,2,3,4,5,6,7,8,9,0,0]).unwrap();assert_eq!(&h.frame_sizes[..3],&[1,2,4]);assert_eq!(h.padding,2);
        let mut b=vec![0x9b,0x41,255,1,42];b.extend([0;255]);let h=Header::parse(&b).unwrap();assert_eq!(h.padding,255);assert_eq!(h.frame_sizes[0],1);
        for b in [&[][..],&[0x98],&[0x99,1],&[0x9a,252],&[0x9a,3,1,2],&[0x9b,0],&[0x9b,7,1],&[0x9b,0x40,3],&[0x9b,0x43,10,1]]{assert!(Header::parse(b).is_err(),"{b:?}")}
    }
    #[test]fn caller_timing_is_not_coded_duration_and_storage_is_shared(){
        let token=CancellationSource::new(None).token();let mut p=Parser::new(StreamId(9),Epoch(4));
        let base=TimeBase::new(1,1000).unwrap();
        let packet=Packet::new(StreamId(9),Epoch(4),SharedBytes::copy_from_slice(&MemoryBudget::new(2),&[0xf8,1]).unwrap(),PacketHeader{
            pts:Some(Timestamp::new(-8,base)),duration:Some(Timestamp::new(15,base)),position:Some(71),..Default::default()},Default::default()).unwrap();
        let a=p.parse(&packet,&token).unwrap();
        assert_eq!(a.header.coded_samples,960);
        assert_eq!(a.packet.pts(),packet.pts());assert_eq!(a.packet.duration(),packet.duration());assert_eq!(a.packet.position(),packet.position());
        assert_eq!(a.packet.payload().as_slice().as_ptr(),packet.payload().as_slice().as_ptr());
        let c=CancellationSource::new(None);c.cancel();assert_eq!(p.parse(&packet,&c.token()).unwrap_err().kind,ErrorKind::Cancelled);
        p.reset(Epoch(5)).unwrap();assert!(p.parse(&packet,&token).is_err());assert!(p.reset(Epoch(5)).is_err());
    }
}
