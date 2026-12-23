//! Non-mutating projection of a single annotation snapshot. Indices always address original order.
use crate::{ErrorKind, MediaError, Result};
use crate::frame::FrameAnnotations;
use crate::packet::{MetadataEntry, PacketAnnotations, SideData, MAX_SIDE_ITEMS, MAX_TAGS};
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum Target { Side(usize), Tag(usize) }
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum DropReason { Requested, DestinationCannotRepresent }
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct DropRequest {pub target:Target,pub reason:DropReason}
#[derive(Clone,Debug)]
pub enum Removed {Side(SideData),Tag(MetadataEntry)}
#[derive(Clone,Debug)]
pub struct AuditRecord {pub request:DropRequest,pub removed:Removed}
#[must_use = "consume both transformed annotations and their explicit loss audit"]
#[derive(Debug)]
pub struct Outcome<T> {pub annotations:T, pub audit:Vec<AuditRecord>}
fn invalid()->MediaError {MediaError::new(ErrorKind::InvalidData,"unknown or duplicate annotation drop target")}
fn limit()->MediaError {MediaError::new(ErrorKind::ResourceLimit,"annotation edit/audit limit")}

fn project(sides:&[SideData],tags:&[MetadataEntry],requests:&[DropRequest])->Result<Outcome<PacketAnnotations>> {
    if requests.len()>MAX_SIDE_ITEMS+MAX_TAGS || sides.len()>MAX_SIDE_ITEMS || tags.len()>MAX_TAGS {return Err(limit());}
    let mut ds=[false;MAX_SIDE_ITEMS];let mut dt=[false;MAX_TAGS];
    for r in requests {
        let slot=match r.target {
            Target::Side(i) if i<sides.len()=>&mut ds[i], Target::Tag(i) if i<tags.len()=>&mut dt[i], _=>return Err(invalid()),
        }; if *slot {return Err(invalid());} *slot=true;
    }
    let mut annotations=PacketAnnotations::default();
    for (i,s) in sides.iter().enumerate() {if !ds[i] {annotations.push_side(s.clone())?;}}
    for (i,t) in tags.iter().enumerate() {if !dt[i] {annotations.push_tag(t.clone())?;}}
    let mut audit=Vec::new();audit.try_reserve_exact(requests.len()).map_err(|_|limit())?;
    for &request in requests {
        let removed=match request.target {Target::Side(i)=>Removed::Side(sides[i].clone()), Target::Tag(i)=>Removed::Tag(tags[i].clone())};
        audit.push(AuditRecord{request,removed});
    }
    Ok(Outcome{annotations,audit})
}
pub fn transform_packet(input:&PacketAnnotations,requests:&[DropRequest])->Result<Outcome<PacketAnnotations>> {
    project(input.side_data(),input.metadata(),requests)
}
/// Apply an explicit plan to the actual annotation owner. Validate and allocate the
/// complete replacement and loss audit before swapping; on error even the vector
/// backing/ordering remains unchanged. Empty plans leave all backing intact.
pub(crate) fn apply_drops(input: &mut PacketAnnotations, requests: &[DropRequest]) -> Result<Vec<AuditRecord>> {
    if requests.is_empty() { return Ok(Vec::new()); }
    let Outcome { annotations, audit } = transform_packet(input, requests)?;
    *input = annotations;
    Ok(audit)
}
pub fn transform_frame(input:&FrameAnnotations,requests:&[DropRequest])->Result<Outcome<FrameAnnotations>> {
    let out=project(input.side_data(),input.metadata(),requests)?;
    Ok(Outcome{annotations:FrameAnnotations::new(input.duration(),out.annotations)?,audit:out.audit})
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MemoryBudget,SharedBytes,TimeBase,Timestamp,packet::SideDataKind};
    fn b(v:&[u8])->SharedBytes {SharedBytes::copy_from_slice(&MemoryBudget::new(v.len()),v).unwrap()}
    fn original()->PacketAnnotations {
        let mut a=PacketAnnotations::default();
        for val in [9,0,255] {a.push_tag(MetadataEntry{namespace:*b"raw ",key:b(&[0xff]),value:b(&[val])}).unwrap();}
        a.push_side(SideData{kind:SideDataKind::Opaque{namespace:*b"demx",type_id:77},data:b(&[0,255])}).unwrap(); a
    }
    fn req(target:Target)->DropRequest {DropRequest{target,reason:DropReason::Requested}}
    #[test] fn preserve_default_including_shared_opaque_and_duplicate_tags() {
        let a=original();let o=transform_packet(&a,&[]).unwrap();assert!(o.audit.is_empty());
        let s=&o.annotations.side_data()[0];assert_eq!(s.kind,a.side_data()[0].kind);assert_eq!(s.data.as_slice().as_ptr(),a.side_data()[0].data.as_slice().as_ptr());
        assert_eq!(o.annotations.byte_len(),a.byte_len());assert_eq!(o.annotations.metadata().iter().map(|t|t.value.as_slice()[0]).collect::<Vec<_>>(),vec![9,0,255]);
    }
    #[test] fn targeted_drop_audits_each_original_value_and_reason() {
        let a=original();let rs=[req(Target::Tag(1)),DropRequest{target:Target::Side(0),reason:DropReason::DestinationCannotRepresent}];
        let o=transform_packet(&a,&rs).unwrap();assert_eq!(o.annotations.metadata().len(),2);assert!(o.annotations.side_data().is_empty());
        assert_eq!(o.annotations.metadata()[1].value.as_slice(),&[255]);assert_eq!(o.audit.len(),2);
        assert_eq!(o.audit[0].request,rs[0]);assert_eq!(o.audit[1].request,rs[1]);
        match &o.audit[0].removed {Removed::Tag(t)=>{assert_eq!(t.namespace,*b"raw ");assert_eq!(t.key.as_slice(),&[255]);assert_eq!(t.value.as_slice(),&[0]);},_=>panic!("wrong record")}
        match &o.audit[1].removed {Removed::Side(s)=>{assert_eq!(s.kind,a.side_data()[0].kind);assert_eq!(s.data.as_slice(),&[0,255]);},_=>panic!("wrong record")}
        assert_eq!(a.metadata().len(),3);assert_eq!(a.side_data().len(),1);
    }
    #[test] fn invalid_plans_fail_before_exposing_any_result() {
        let a=original();let first=req(Target::Tag(0));
        for second in [first,req(Target::Tag(3)),req(Target::Side(usize::MAX))] {assert_eq!(transform_packet(&a,&[first,second]).unwrap_err().kind,ErrorKind::InvalidData);}
        assert_eq!(transform_packet(&a,&vec![first;MAX_TAGS+MAX_SIDE_ITEMS+1]).unwrap_err().kind,ErrorKind::ResourceLimit);assert_eq!(a.metadata().len(),3);
    }
    #[test] fn frame_duration_is_never_an_edit_target() {
        for d in [None,Some(Timestamp::new(0,TimeBase::new(1,48_000).unwrap()))] {
            let f=FrameAnnotations::new(d,original()).unwrap();let o=transform_frame(&f,&[req(Target::Tag(1))]).unwrap();
            assert_eq!(o.annotations.duration(),d);assert_eq!(o.annotations.side_data().len(),1);assert_eq!(o.annotations.metadata().len(),2);assert_eq!(o.audit.len(),1);
        }
    }

    #[test]
    fn applying_drop_to_packet_preserves_payload_header_and_raw_audit() {
        use crate::{Epoch, Packet, StreamId};
        use crate::packet::{PacketHeader, PacketFlags};
        let pts = Timestamp::new(-2,TimeBase::new(1,48_000).unwrap());
        let h = PacketHeader {pts:Some(pts),position:Some(0),flags:PacketFlags{key:true,..Default::default()},..Default::default()};
        let mut p = Packet::new(StreamId(3),Epoch(4),b(&[9]),h,original()).unwrap();
        let data = p.payload().as_slice().as_ptr();
        let side = p.side_data()[0].data.as_slice().as_ptr();
        let table = p.metadata().as_ptr();
        assert!(p.apply_annotation_drops(&[]).unwrap().is_empty());
        assert_eq!(p.metadata().as_ptr(),table);
        let drop_tag = req(Target::Tag(1));
        assert!(p.apply_annotation_drops(&[drop_tag,drop_tag]).is_err());
        assert_eq!(p.metadata().as_ptr(),table);
        let audit = p.apply_annotation_drops(&[drop_tag,req(Target::Side(0))]).unwrap();
        assert_eq!(p.metadata().iter().map(|t|t.value.as_slice()[0]).collect::<Vec<_>>(),vec![9,255]);
        assert!(p.side_data().is_empty());
        let Removed::Side(entry)=&audit[1].removed else {panic!("expected side data");};
        assert_eq!(entry.data.as_slice().as_ptr(),side);
        assert_eq!(p.payload().as_slice().as_ptr(),data);
        assert_eq!((p.stream(),p.epoch(),p.pts(),p.dts(),p.position(),p.flags().key),(StreamId(3),Epoch(4),Some(pts),None,Some(0),true));
    }

    #[test]
    fn apply_to_actual_frame_unblocks_repacking_without_implicit_loss() {
        use crate::{Epoch, Frame, StreamId};
        use crate::frame::{AudioDesc, AudioFrame, ChannelLayout, PcmLayout, SampleId};
        let stamp=Timestamp::new(0,TimeBase::new(1,48_000).unwrap());
        let mut f=Frame::Audio(AudioFrame::with_typed_annotations(StreamId(2),Epoch(1),None,
            AudioDesc{rate:48_000,channels:ChannelLayout::Mono,samples_per_channel:1,packing:PcmLayout::Interleaved},
            SampleId::U8,b(&[199]),FrameAnnotations::new(Some(stamp),original()).unwrap()).unwrap());
        let Frame::Audio(a)=&mut f else {panic!("expected audio");};
        let data=a.bytes().as_ptr();
        assert!(a.repack(PcmLayout::Planar,None).is_err());
        let audit=f.apply_annotation_drops(&[DropRequest{target:Target::Side(0),reason:DropReason::DestinationCannotRepresent}]).unwrap();
        assert_eq!(audit.len(),1);
        assert_eq!(audit[0].request.reason,DropReason::DestinationCannotRepresent);
        assert_eq!((f.duration(),f.pts(),f.annotations().metadata().len()),(Some(stamp),None,3));
        let Frame::Audio(a)=&mut f else {panic!("expected audio");};
        a.repack(PcmLayout::Planar,None).unwrap();
        assert_eq!(a.bytes(),&[199]);
        assert_eq!(a.bytes().as_ptr(),data);
    }

    #[test]
    fn editing_subtitle_preserves_clear_semantics_and_unknown_duration() {
        use crate::{Epoch, Frame, StreamId};
        use crate::subtitle::{CueBody,SubtitleCue};
        let mut f=Frame::Subtitle(SubtitleCue::new(StreamId(0),Epoch(8),None,CueBody::Clear,
            FrameAnnotations::new(None,original()).unwrap()));
        assert!(f.apply_annotation_drops(&[req(Target::Tag(3))]).is_err());
        assert_eq!(f.annotations().metadata().len(),3);
        let audit=f.apply_annotation_drops(&[req(Target::Tag(0))]).unwrap();
        assert_eq!(audit.len(),1);
        assert_eq!(f.annotations().metadata().len(),2);
        let Frame::Subtitle(c)=f else {panic!("expected subtitle");};
        assert!(matches!(c.body(),CueBody::Clear));
        assert_eq!((c.duration(),c.pts(),c.epoch()),(None,None,Epoch(8)));
    }
}
