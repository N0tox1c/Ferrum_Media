//! Bounded VP9 superframe index splitter, independent implementation of
//! the length-index wire structure. Not an entropy decoder or remuxer.
//! Splitting is atomic, payload views retain the single source backing.
//! Output timestamps inherit the packet clock, except invisible pictures
//! cannot receive a presentation timestamp. No invented timing or side data.
use fm_core::{Epoch, ErrorKind, MediaError, Packet, Result, StreamId};
use fm_core::packet::PacketHeader;
use std::ops::Range;

const MAX_BYTES:usize=crate::MAX_CODED_VIDEO_BYTES;
fn invalid(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn unsupported(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn state(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidState,s)}
fn limit(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}

// A matching marker on both sides identifies an index. Ordinary final
// arithmetic-coder bytes may look like the marker and must not be stripped.
fn ranges(data:&[u8])->Result<Option<Vec<Range<usize>>>>{
    if data.is_empty(){return Ok(None)}
    if data.len()>MAX_BYTES{return Err(limit("VP9 packet extent"))}
    let marker=data[data.len()-1];
    if marker&0xe0!=0xc0{return Ok(None)}
    let count=usize::from(marker&7)+1;
    let width=usize::from((marker>>3)&3)+1;
    let index=2+count*width;
    let Some(end)=data.len().checked_sub(index)else{return Ok(None)};
    if data[end]!=marker{return Ok(None)}
    let mut out=Vec::new();out.try_reserve_exact(count).map_err(|_|limit("VP9 index allocation"))?;
    let mut start=0usize;
    for field in data[end+1..data.len()-1].chunks_exact(width){
        let mut bytes=[0u8;4];bytes[..width].copy_from_slice(field);
        let n=usize::try_from(u32::from_le_bytes(bytes)).map_err(|_|limit("VP9 frame extent"))?;
        let next=start.checked_add(n).filter(|v|*v<=end).ok_or_else(||invalid("VP9 frame extends beyond indexed payload"))?;
        if n==0{return Err(invalid("VP9 empty frame in superframe"))}
        out.push(start..next);start=next;
    }
    if start!=end{return Err(invalid("VP9 index does not account for every payload byte"))}
    Ok(Some(out))
}

// Only the uncompressed prefix is inspected, not the coded frame content.
// Bits are MSB-first; profile 3 has one extra reserved zero bit.
fn is_shown(data:&[u8])->Result<bool>{
    let mut pos=0usize;
    let mut bit=||->Result<u8>{
        let b=*data.get(pos/8).ok_or_else(||invalid("VP9 visibility prefix truncated"))?;
        let v=(b>>(7-pos%8))&1;pos+=1;Ok(v)
    };
    if (bit()?<<1)|bit()?!=2{return Err(invalid("VP9 frame marker"))}
    let profile=bit()?|(bit()?<<1);
    if profile==3&&bit()?!=0{return Err(invalid("VP9 reserved profile bit"))}
    if bit()?!=0{return Ok(true)} // show_existing_frame: no new coded picture
    let _frame_type=bit()?;
    Ok(bit()?!=0)
}

pub struct Split {stream:StreamId,epoch:Epoch,closed:bool}
impl Split {
    pub fn new(stream:StreamId,epoch:Epoch)->Self{Self{stream,epoch,closed:false}}
    pub fn transform(&mut self,packet:&Packet)->Result<Vec<Packet>>{
        if self.closed||packet.stream()!=self.stream||packet.epoch()!=self.epoch{return Err(state("closed or stale VP9 splitter"))}
        if packet.flags().corrupt||packet.flags().discard{return Err(unsupported("VP9 corrupt/discard packet"))}
        let Some(parts)=ranges(packet.payload().as_slice())? else{return Ok(vec![packet.clone()])};
        if !packet.side_data().is_empty()||!packet.metadata().is_empty(){return Err(unsupported("VP9 split cannot duplicate opaque annotations"))}
        let mut out=Vec::new();out.try_reserve_exact(parts.len()).map_err(|_|limit("VP9 output allocation"))?;
        for part in parts{
            let payload=packet.payload().slice(part)?;
            let shown=is_shown(payload.as_slice())?;
            let hdr=PacketHeader{pts:if shown{packet.pts()}else{None},dts:packet.dts(),
                duration:packet.duration(),position:packet.position(),flags:packet.flags()};
            out.push(Packet::new(self.stream,self.epoch,payload,hdr,Default::default())?);
        }
        Ok(out)
    }
    pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state("VP9 splitter already closed"))}self.closed=true;Ok(())}
    pub fn reset(&mut self,epoch:Epoch)->Result<()>{
        if epoch<=self.epoch{return Err(state("VP9 reset requires new epoch"))}
        self.epoch=epoch;self.closed=false;Ok(())
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    use fm_core::{MemoryBudget,SharedBytes,TimeBase,Timestamp};
    use fm_core::packet::PacketFlags;
    fn indexed(parts:&[&[u8]],width:usize)->Vec<u8>{
        let m=0xc0|((width as u8-1)<<3)|(parts.len()as u8-1);
        let mut v=parts.concat();v.push(m);
        for p in parts{v.extend_from_slice(&(p.len() as u32).to_le_bytes()[..width])}
        v.push(m);v
    }
    #[test]fn all_index_sizes_and_counts_zero_copy_and_clock(){
        let a=[0x82,1,2];let b=[0x84,3,4,5]; // shown key, invisible inter prefix
        let clock=TimeBase::new(1,25).unwrap();
        for width in 1..=4{for count in 1..=8{
            let parts:Vec<&[u8]>=(0..count).map(|i|if i%2==0{&a[..]}else{&b[..]}).collect();
            let raw=indexed(&parts,width);let budget=MemoryBudget::new(raw.len());
            let packet=Packet::new(StreamId(3),Epoch(1),SharedBytes::copy_from_slice(&budget,&raw).unwrap(),
                PacketHeader{pts:Some(Timestamp::new(-7,clock)),dts:Some(Timestamp::new(-8,clock)),duration:Some(Timestamp::new(1,clock)),position:Some(44),flags:PacketFlags{key:true,..Default::default()}},Default::default()).unwrap();
            let mut f=Split::new(StreamId(3),Epoch(1));let out=f.transform(&packet).unwrap();
            assert_eq!(out.len(),count);
            let mut off=0;
            for (i,(p,bytes)) in out.iter().zip(parts).enumerate(){
                assert_eq!(p.payload().as_slice(),bytes);
                assert_eq!(p.payload().as_slice().as_ptr(),packet.payload().as_slice()[off..].as_ptr());off+=bytes.len();
                assert_eq!(p.pts(),if i%2==0{packet.pts()}else{None});
                assert_eq!((p.dts(),p.duration(),p.position(),p.flags()),(packet.dts(),packet.duration(),packet.position(),packet.flags()));
            }
            assert_eq!(budget.used(),raw.len());drop(packet);assert_eq!(budget.used(),raw.len());drop(out);assert_eq!(budget.used(),0);
            f.finish().unwrap();assert!(f.finish().is_err());assert!(f.reset(Epoch(1)).is_err());f.reset(Epoch(2)).unwrap();
        }}
    }
    #[test]fn index_collision_and_malformed_extent_fail_closed(){
        assert_eq!(ranges(&[0x82,0x55,0xc0]).unwrap(),None);
        assert!(ranges(&[0x82,0xc0,0,0xc0]).is_err());
        assert!(ranges(&[0x82,0xc0,2,0xc0]).is_err());
        assert!(ranges(&[0x82,0x33,0xc0,1,0xc0]).is_err());
        assert!(is_shown(&[]).is_err());assert!(is_shown(&[0x00]).is_err());
        assert!(is_shown(&[0x88]).unwrap()); // show-existing, profile0
        assert!(is_shown(&[0xb8,0]).is_err()); // profile3 reserved bit set
        assert_eq!(is_shown(&[0xb0,0]).unwrap(),false);
        let budget=MemoryBudget::new(64);let p=Packet::new(StreamId(1),Epoch(0),
            SharedBytes::copy_from_slice(&budget,&[0x82,0x55,0xc0]).unwrap(),Default::default(),Default::default()).unwrap();
        let mut s=Split::new(StreamId(1),Epoch(0));let out=s.transform(&p).unwrap();assert_eq!(out.len(),1);
        assert_eq!(out[0].payload().as_slice(),p.payload().as_slice());s.finish().unwrap();assert!(s.transform(&p).is_err());
        s.reset(Epoch(1)).unwrap();assert!(s.transform(&p).is_err());
    }
}
