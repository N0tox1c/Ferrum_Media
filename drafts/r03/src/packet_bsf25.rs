//! Packet framing filters: trailing zero-byte chomp and exact-prefix
//! remove_extra. No parser claims or codec mutation. Both preserve timing,
//! tags, and original backing through bounded immutable views; reject opaque
//! side data when byte positions change, or changing codec configuration for
//! prefix removal. Empty result is a packet, not an EOS signal.
use crate::mpeg2_extra::Frequency;
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId};
use fm_core::packet::{PacketAnnotations, PacketHeader, SideDataKind};

enum Mode { Chomp, Remove{extra:SharedBytes, frequency:Frequency} }
pub struct PacketFilter {mode:Mode,stream:StreamId,epoch:Epoch,closed:bool}
fn state()->MediaError{MediaError::new(ErrorKind::InvalidState,"closed packet BSF or stale stream/epoch")}
fn unsupported(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
fn limit()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"packet BSF extent")}
impl PacketFilter {
    pub fn chomp(stream:StreamId,epoch:Epoch)->Self {Self{mode:Mode::Chomp,stream,epoch,closed:false}}
    pub fn remove_extra(extra:&[u8],frequency:Frequency,budget:MemoryBudget,stream:StreamId,epoch:Epoch)->Result<Self>{
        if extra.len()>crate::MAX_CODED_VIDEO_BYTES{return Err(limit());}
        Ok(Self{mode:Mode::Remove{extra:SharedBytes::copy_from_slice(&budget,extra)?,frequency},stream,epoch,closed:false})
    }
    pub fn transform(&mut self,input:&Packet)->Result<Packet>{
        if self.closed||input.stream()!=self.stream||input.epoch()!=self.epoch{return Err(state());}
        if input.flags().corrupt||input.flags().discard{return Err(unsupported("packet framing filter refuses corrupt/discard input"));}
        let b=input.payload().as_slice();if b.len()>crate::MAX_CODED_VIDEO_BYTES{return Err(limit());}
        let mut start=0;let mut end=b.len();
        match &self.mode {
            Mode::Chomp=>{end=b.iter().rposition(|&x|x!=0).map_or(0,|i|i+1);}
            Mode::Remove{extra,frequency}=>{
                if input.side_data().iter().any(|e|e.kind==SideDataKind::CodecConfiguration){return Err(unsupported("remove_extra needs fixed configuration per session"));}
                if (*frequency==Frequency::All||input.flags().key)&&b.starts_with(extra.as_slice()){start=extra.len();}
            }
        }
        let changed=start!=0||end!=b.len();
        let mut annotations=PacketAnnotations::default();
        for entry in input.side_data(){
            if changed&&!matches!(entry.kind,SideDataKind::DisplayMatrix|SideDataKind::MasteringDisplay|SideDataKind::ContentLight|SideDataKind::SkipSamples){return Err(unsupported("packet framing filter cannot certify changed payload side data"));}
            annotations.push_side(entry.clone())?;
        }
        for tag in input.metadata(){annotations.push_tag(tag.clone())?;}
        let header=PacketHeader{pts:input.pts(),dts:input.dts(),duration:input.duration(),position:input.position(),flags:input.flags()};
        Packet::new(self.stream,self.epoch,input.payload().slice(start..end)?,header,annotations)
    }
    pub fn finish(&mut self)->Result<()>{if self.closed{return Err(state());}self.closed=true;Ok(())}
    pub fn reset(&mut self,epoch:Epoch)->Result<()>{if epoch.0<=self.epoch.0{return Err(state());}self.epoch=epoch;self.closed=false;Ok(())}
}
#[cfg(test)]
mod tests{
use super::*;
use fm_core::{TimeBase,Timestamp};
fn packet(b:&[u8],key:bool)->Packet{Packet::new(StreamId(3),Epoch(1),SharedBytes::copy_from_slice(&MemoryBudget::new(b.len()),b).unwrap(),PacketHeader{pts:Some(Timestamp::new(-7,TimeBase::new(1,1000).unwrap())),flags:fm_core::packet::PacketFlags{key,..Default::default()},..Default::default()},Default::default()).unwrap()}
#[test]fn chomp_uses_view_and_preserves_empty_packet(){let mut f=PacketFilter::chomp(StreamId(3),Epoch(1));let p=packet(&[0,1,0,2,0,0],true);let q=f.transform(&p).unwrap();assert_eq!(q.payload().as_slice(),&[0,1,0,2]);assert_eq!(q.payload().as_slice().as_ptr(),p.payload().as_slice().as_ptr());assert_eq!(q.pts(),p.pts());assert_eq!(f.transform(&packet(&[0;7],false)).unwrap().payload().len(),0);f.finish().unwrap();assert!(f.transform(&p).is_err());assert!(f.reset(Epoch(1)).is_err());f.reset(Epoch(2)).unwrap();assert!(f.transform(&p).is_err());}
#[test]fn remove_only_exact_prefix_with_frequency(){let mut f=PacketFilter::remove_extra(&[1,2],Frequency::Keyframes,MemoryBudget::new(2),StreamId(3),Epoch(1)).unwrap();let p=packet(&[1,2,3],true);let q=f.transform(&p).unwrap();assert_eq!(q.payload().as_slice(),&[3]);assert_eq!(q.payload().as_slice().as_ptr(),p.payload().as_slice()[2..].as_ptr());for x in [packet(&[1,2,3],false),packet(&[1,3,2],true),packet(&[1],true)]{assert_eq!(f.transform(&x).unwrap().payload().as_slice(),x.payload().as_slice());}assert!(f.transform(&packet(&[1,2],true)).unwrap().payload().is_empty());}
#[test]fn opaque_offsets_fail_closed_when_changed(){use fm_core::packet::SideData;let mut a=PacketAnnotations::default();let b=MemoryBudget::new(10);a.push_side(SideData{kind:SideDataKind::Opaque{namespace:*b"TEST",type_id:1},data:SharedBytes::copy_from_slice(&b,&[7]).unwrap()}).unwrap();let p=Packet::new(StreamId(3),Epoch(1),SharedBytes::copy_from_slice(&b,&[4,0]).unwrap(),Default::default(),a).unwrap();assert!(PacketFilter::chomp(StreamId(3),Epoch(1)).transform(&p).is_err());assert_eq!(p.payload().as_slice(),&[4,0]);}
}
