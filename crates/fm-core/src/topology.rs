//! Container descriptions only: no demuxing, packet scheduling or format-specific ordering rules.
use crate::{Epoch, ErrorKind, MediaError, Result, SharedBytes, StreamId, Timestamp};
use crate::{packet::PacketAnnotations, stream::StreamDesc};

pub const MAX_STREAMS: usize = 128;
pub const MAX_SETS: usize = 128;
pub const MAX_CHAPTERS: usize = 1024;
pub const MAX_TRACKS:usize=128;
pub const MAX_TRACK_LINKS:usize=64;
pub const MAX_ATTACHMENTS: usize = 64;
pub const MAX_ATTACHMENT_BYTES: usize = 8 << 20;
pub const MAX_ATTACHMENT_NAME_BYTES: usize = 4096;
pub const MAX_ATTACHMENT_MIME_BYTES: usize = 255;
pub const MAX_DESCRIPTION_BYTES: usize = 32 << 20;
fn bad(msg: &'static str) -> MediaError { MediaError::new(ErrorKind::InvalidData,msg) }
fn limit() -> MediaError { MediaError::new(ErrorKind::ResourceLimit,"container description limit") }
fn sum(a: usize, b: usize) -> Result<usize> { a.checked_add(b).filter(|n|*n<=MAX_DESCRIPTION_BYTES).ok_or_else(limit) }
fn reserve<T>(v: &mut Vec<T>, n: usize) -> Result<()> { v.try_reserve_exact(n).map_err(|_|limit()) }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct StreamRef {pub epoch: Epoch, pub id: StreamId}
impl From<&StreamDesc> for StreamRef { fn from(s:&StreamDesc)->Self { Self{epoch:s.epoch(),id:s.id()} } }
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SetKind { Program, Group { raw_type: Option<u32> } }
impl SetKind { fn is_program(self)->bool { matches!(self, Self::Program) } }
#[derive(Debug)]
pub struct StreamSet { pub id:u32, pub kind:SetKind, members:Vec<StreamRef>, pub annotations:PacketAnnotations }
impl StreamSet { pub fn members(&self)->&[StreamRef] { &self.members } }

#[derive(Debug)]
pub struct Chapter { pub id:i64, pub start:Timestamp, pub end:Option<Timestamp>, pub annotations:PacketAnnotations }
/// Attachment ids have their own namespace, independent of stream/program ids.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct AttachmentId(pub u64);

/// In-memory opaque attachment. Raw name and MIME are optional metadata, not trusted
/// paths or authoritative content types. Empty present values remain distinct from None.
#[derive(Clone, Debug)]
pub struct Attachment {
    id:AttachmentId, epoch:Epoch, name:Option<SharedBytes>, mime:Option<SharedBytes>,
    payload:SharedBytes, annotations:PacketAnnotations, logical_bytes:usize,
}
impl Attachment {
    pub fn new(id:AttachmentId,epoch:Epoch,name:Option<SharedBytes>,mime:Option<SharedBytes>,
               payload:SharedBytes,annotations:PacketAnnotations)->Result<Self> {
        let n=name.as_ref().map_or(0,SharedBytes::len); let m=mime.as_ref().map_or(0,SharedBytes::len);
        if payload.len()>MAX_ATTACHMENT_BYTES || n>MAX_ATTACHMENT_NAME_BYTES || m>MAX_ATTACHMENT_MIME_BYTES {return Err(limit());}
        let logical_bytes=sum(sum(n,m)?,sum(payload.len(),annotations.byte_len())?)?;
        Ok(Self{id,epoch,name,mime,payload,annotations,logical_bytes})
    }
    pub fn id(&self)->AttachmentId {self.id}
    pub fn epoch(&self)->Epoch {self.epoch}
    pub fn name(&self)->Option<&SharedBytes> {self.name.as_ref()}
    pub fn mime(&self)->Option<&SharedBytes> {self.mime.as_ref()}
    pub fn payload(&self)->&SharedBytes {&self.payload}
    pub fn annotations(&self)->&PacketAnnotations {&self.annotations}
    pub fn logical_bytes(&self)->usize {self.logical_bytes}
}
/// Explicit association to a primary stream. No language or default selection is inferred.
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum StreamRole { Alternate, CommentaryAudio, Subtitle, AttachedPicture }
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum TrackLink {
    Stream { role:StreamRole, target:StreamRef },
    CoverAttachment { epoch:Epoch, id:AttachmentId },
}
#[derive(Debug)]
pub struct TrackRelations {
    id:crate::TrackId, primary:StreamRef, links:Vec<TrackLink>, annotations:PacketAnnotations,
}
impl TrackRelations {
    pub fn id(&self)->crate::TrackId {self.id}
    pub fn primary(&self)->StreamRef {self.primary}
    pub fn links(&self)->&[TrackLink] {&self.links}
    pub fn annotations(&self)->&PacketAnnotations {&self.annotations}
}
#[derive(Debug)]
pub struct ContainerDesc {
    epoch:Epoch, duration:Option<Timestamp>, annotations:PacketAnnotations,
    streams:Vec<StreamDesc>, sets:Vec<StreamSet>, chapters:Vec<Chapter>, attachments:Vec<Attachment>, tracks:Vec<TrackRelations>, logical_bytes:usize,
}
impl ContainerDesc {
    pub fn new(epoch:Epoch,duration:Option<Timestamp>,annotations:PacketAnnotations)->Result<Self> {
        if duration.is_some_and(|d|d.ticks()<0) {return Err(bad("negative container duration"));}
        let logical_bytes=sum(0,annotations.byte_len())?;
        Ok(Self{epoch,duration,annotations,streams:Vec::new(),sets:Vec::new(),chapters:Vec::new(),attachments:Vec::new(),tracks:Vec::new(),logical_bytes})
    }
    pub fn epoch(&self)->Epoch {self.epoch}
    pub fn duration(&self)->Option<Timestamp> {self.duration}
    pub fn annotations(&self)->&PacketAnnotations {&self.annotations}
    pub fn streams(&self)->&[StreamDesc] {&self.streams}
    pub fn sets(&self)->&[StreamSet] {&self.sets}
    pub fn chapters(&self)->&[Chapter] {&self.chapters}
    pub fn logical_bytes(&self)->usize {self.logical_bytes}
    pub fn attachments(&self)->&[Attachment] {&self.attachments}
    pub fn attachment(&self,id:AttachmentId)->Option<&Attachment> {self.attachments.iter().find(|a|a.id==id)}
    pub fn add_attachment(&mut self,a:Attachment)->Result<()> {
        if self.attachments.len()>=MAX_ATTACHMENTS {return Err(limit());}
        if a.epoch!=self.epoch || self.attachment(a.id).is_some() {return Err(bad("stale or duplicate attachment"));}
        let next=sum(self.logical_bytes,a.logical_bytes)?;
        reserve(&mut self.attachments,1)?; self.attachments.push(a); self.logical_bytes=next; Ok(())
    }
    pub fn stream(&self,id:StreamId)->Option<&StreamDesc> {self.streams.iter().find(|s|s.id()==id)}
    pub fn add_stream(&mut self,s:StreamDesc)->Result<()> {
        if self.streams.len()>=MAX_STREAMS {return Err(limit());}
        if s.epoch()!=self.epoch || self.stream(s.id()).is_some() {return Err(bad("stale or duplicate stream"));}
        let mut next=sum(self.logical_bytes,s.codec_name().len())?;
        if let Some(lang)=s.language() {next=sum(next,lang.as_str().len())?;}
        if let Some(crate::params::ProfileId::Named(name))=s.params().and_then(|p|p.coding.profile.as_ref()) {
            next=sum(next,name.len())?;
        }
        if let Some(b)=s.extradata() {next=sum(next,b.len())?;}
        for m in s.metadata() { next=sum(sum(next,m.key.len())?,m.value.len())?; }
        for b in s.side_data() { next=sum(next,b.data.len())?; }
        reserve(&mut self.streams,1)?; self.streams.push(s); self.logical_bytes=next; Ok(())
    }
    pub fn tracks(&self)->&[TrackRelations] {&self.tracks}
    pub fn track(&self,id:crate::TrackId)->Option<&TrackRelations> {self.tracks.iter().find(|t|t.id==id)}
    pub fn add_track(&mut self,id:crate::TrackId,primary:StreamRef,links:&[TrackLink],annotations:PacketAnnotations)->Result<()> {
        use crate::registry::MediaKind;
        if self.tracks.len()>=MAX_TRACKS || links.len()>MAX_TRACK_LINKS {return Err(limit());}
        let owner=self.stream(primary.id).ok_or_else(||bad("dangling primary track stream"))?;
        if primary.epoch!=self.epoch || owner.track_id()!=Some(id) || self.track(id).is_some() {return Err(bad("stale, duplicate or unbound track"));}
        for (i,&link) in links.iter().enumerate() {
            match link {
                TrackLink::Stream{role,target}=>{
                    let stream=self.stream(target.id).ok_or_else(||bad("dangling linked stream"))?;
                    if target.epoch!=self.epoch || target==primary || links[..i].iter().any(|other| matches!(other,TrackLink::Stream{target:p,..} if *p==target)) {return Err(bad("stale, self or duplicate linked stream"));}
                    let valid=match role {StreamRole::Alternate=>stream.kind()==owner.kind(),StreamRole::CommentaryAudio=>stream.kind()==MediaKind::Audio,
                        StreamRole::Subtitle=>stream.kind()==MediaKind::Subtitle,StreamRole::AttachedPicture=>stream.kind()==MediaKind::Video && stream.dispositions().attached_pic};
                    if !valid {return Err(bad("track link role and stream descriptor disagree"));}
                }
                TrackLink::CoverAttachment{epoch,id}=>{
                    if epoch!=self.epoch || self.attachment(id).is_none() || links[..i].contains(&link) {return Err(bad("stale, duplicate or dangling linked attachment"));}
                }
            }
        }
        let next=sum(self.logical_bytes,annotations.byte_len())?;
        let mut stored=Vec::new();reserve(&mut stored,links.len())?;stored.extend_from_slice(links);
        reserve(&mut self.tracks,1)?;self.tracks.push(TrackRelations{id,primary,links:stored,annotations});self.logical_bytes=next;Ok(())
    }
    pub fn add_set(&mut self,id:u32,kind:SetKind,members:&[StreamRef],annotations:PacketAnnotations)->Result<()> {
        if self.sets.len()>=MAX_SETS || members.len()>MAX_STREAMS {return Err(limit());}
        if self.sets.iter().any(|s|s.kind.is_program()==kind.is_program() && s.id==id) {return Err(bad("duplicate stream set"));}
        for (i,m) in members.iter().enumerate() {
            if m.epoch!=self.epoch || self.stream(m.id).is_none() || members[..i].contains(m) {return Err(bad("stale, dangling or duplicate stream member"));}
        }
        let next=sum(self.logical_bytes,annotations.byte_len())?;
        let mut ids=Vec::new(); reserve(&mut ids,members.len())?; ids.extend_from_slice(members);
        reserve(&mut self.sets,1)?; self.sets.push(StreamSet{id,kind,members:ids,annotations}); self.logical_bytes=next; Ok(())
    }
    /// May overlap; zero-length markers and open ends are valid.
    pub fn add_chapter(&mut self,c:Chapter)->Result<()> {
        if self.chapters.len()>=MAX_CHAPTERS {return Err(limit());}
        if self.chapters.iter().any(|x|x.id==c.id) || c.end.is_some_and(|e|e.cmp_time(c.start).is_lt()) {return Err(bad("duplicate chapter or reversed interval"));}
        let next=sum(self.logical_bytes,c.annotations.byte_len())?;
        reserve(&mut self.chapters,1)?; self.chapters.push(c); self.logical_bytes=next; Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{TimeBase,registry::MediaKind};
    fn t(n:i64,d:u32)->Timestamp {Timestamp::new(n,TimeBase::new(1,d).unwrap())}
    fn desc()->ContainerDesc {ContainerDesc::new(Epoch(1),None,Default::default()).unwrap()}
    fn stream(id:u32,e:u64)->StreamDesc {StreamDesc::new(StreamId(id),Epoch(e),MediaKind::Audio,"pcm",Default::default()).unwrap()}
    fn chapter(id:i64,s:Timestamp,e:Option<Timestamp>)->Chapter {Chapter{id,start:s,end:e,annotations:Default::default()}}
    fn raw(data:&[u8])->SharedBytes {SharedBytes::copy_from_slice(&crate::MemoryBudget::new(data.len()),data).unwrap()}
    fn attach(id:u64,e:u64,payload:SharedBytes)->Attachment {Attachment::new(AttachmentId(id),Epoch(e),None,None,payload,Default::default()).unwrap()}
    #[test] fn attachment_metadata_opaque_and_scoped() {
        let mut d=desc();d.add_stream(stream(2,1)).unwrap(); let initial=d.logical_bytes();
        let mut ann=PacketAnnotations::default();ann.push_tag(crate::packet::MetadataEntry{namespace:*b"raw ",key:raw(b"k"),value:raw(&[255])}).unwrap();
        let a=Attachment::new(AttachmentId(2),Epoch(1),Some(raw(&[0,255])),Some(raw(b"")),raw(b"abc"),ann).unwrap();
        d.add_attachment(a).unwrap();let a=d.attachment(AttachmentId(2)).unwrap();
        assert_eq!(a.epoch(),Epoch(1));assert_eq!(a.id(),AttachmentId(2));assert_eq!(a.name().unwrap().as_slice(),&[0,255]);
        assert!(a.mime().unwrap().is_empty());assert_eq!(a.payload().as_slice(),b"abc");assert_eq!(a.annotations().metadata().len(),1);
        assert_eq!(a.logical_bytes(),7);let n=d.logical_bytes();assert_eq!(n,initial+7);
        assert_eq!(d.add_attachment(attach(2,1,raw(b"x"))).unwrap_err().kind,ErrorKind::InvalidData);
        assert_eq!(d.add_attachment(attach(3,0,raw(b"x"))).unwrap_err().kind,ErrorKind::InvalidData);
        assert_eq!((d.attachments().len(),d.logical_bytes()),(1,n));
    }
    #[test] fn attachment_field_count_and_total_limits_are_distinct() {
        for (n,m,p) in [(MAX_ATTACHMENT_NAME_BYTES+1,0,0),(0,MAX_ATTACHMENT_MIME_BYTES+1,0),(0,0,MAX_ATTACHMENT_BYTES+1)] {
            assert_eq!(Attachment::new(AttachmentId(0),Epoch(1),Some(raw(&vec![0;n])),Some(raw(&vec![0;m])),raw(&vec![0;p]),Default::default()).unwrap_err().kind,ErrorKind::ResourceLimit);
        }
        let mut d=desc();let block=raw(&vec![0;MAX_ATTACHMENT_BYTES]);let count=MAX_DESCRIPTION_BYTES/MAX_ATTACHMENT_BYTES;
        for i in 0..count {d.add_attachment(attach(i as u64,1,block.clone())).unwrap();}
        let n=d.logical_bytes();assert_eq!(n,MAX_DESCRIPTION_BYTES);
        assert_eq!(d.add_attachment(attach(count as u64,1,raw(b"x"))).unwrap_err().kind,ErrorKind::ResourceLimit);
        assert_eq!((d.attachments().len(),d.logical_bytes()),(count,n));
        let mut empty=desc();for i in 0..MAX_ATTACHMENTS {empty.add_attachment(attach(i as u64,1,raw(b""))).unwrap();}
        assert!(empty.attachments()[0].mime().is_none());assert_eq!(empty.add_attachment(attach(MAX_ATTACHMENTS as u64,1,raw(b""))).unwrap_err().kind,ErrorKind::ResourceLimit);
        assert_eq!((empty.attachments().len(),empty.logical_bytes()),(MAX_ATTACHMENTS,0));
    }
    fn tr(id:u32)->StreamRef {StreamRef{id:StreamId(id),epoch:Epoch(1)}}
    fn with_track()->ContainerDesc {
        use crate::stream::{Dispositions,StreamOptions};let mut d=desc();
        d.add_stream(StreamDesc::new(StreamId(1),Epoch(1),MediaKind::Audio,"pcm",StreamOptions{track_id:Some(crate::TrackId(0)),..Default::default()}).unwrap()).unwrap();
        d.add_stream(stream(2,1)).unwrap();
        d.add_stream(StreamDesc::new(StreamId(3),Epoch(1),MediaKind::Video,"image",StreamOptions{dispositions:Dispositions{attached_pic:true,..Default::default()},..Default::default()}).unwrap()).unwrap();
        d.add_attachment(attach(3,1,raw(b"art"))).unwrap();d
    }
    #[test] fn track_links_keep_order_namespaces_and_raw_metadata() {
        let mut d=with_track();let n=d.logical_bytes();let links=[TrackLink::CoverAttachment{epoch:Epoch(1),id:AttachmentId(3)},TrackLink::Stream{role:StreamRole::AttachedPicture,target:tr(3)},TrackLink::Stream{role:StreamRole::Alternate,target:tr(2)}];
        let mut a=PacketAnnotations::default();for v in [255u8,0] {a.push_tag(crate::packet::MetadataEntry{namespace:*b"raw ",key:raw(b"k"),value:raw(&[v])}).unwrap();}
        d.add_track(crate::TrackId(0),tr(1),&links,a).unwrap();let t=d.track(crate::TrackId(0)).unwrap();
        assert_eq!((t.primary(),t.id()),(tr(1),crate::TrackId(0)));assert_eq!(t.links(),&links);assert_eq!(t.annotations().metadata()[1].value.as_slice(),&[0]);
        assert_eq!(d.logical_bytes(),n+4);assert_eq!(d.stream(StreamId(2)).unwrap().track_id(),None);
        assert!(d.add_track(crate::TrackId(0),tr(1),&[],Default::default()).is_err());assert_eq!(d.tracks().len(),1);
    }
    #[test] fn track_rejects_bad_relations_atomically() {
        let mut d=with_track();let n=d.logical_bytes();let id=crate::TrackId(0);let mk=|role,target|TrackLink::Stream{role,target};
        let stale=StreamRef{epoch:Epoch(0),..tr(2)};let good=mk(StreamRole::Alternate,tr(2));
        for x in [good,mk(StreamRole::CommentaryAudio,tr(2)),mk(StreamRole::Subtitle,tr(3)),mk(StreamRole::Alternate,tr(1)),mk(StreamRole::Alternate,tr(9)),mk(StreamRole::Alternate,stale),TrackLink::CoverAttachment{epoch:Epoch(0),id:AttachmentId(3)},TrackLink::CoverAttachment{epoch:Epoch(1),id:AttachmentId(99)}] {
            assert_eq!(d.add_track(id,tr(1),&[good,x],Default::default()).unwrap_err().kind,ErrorKind::InvalidData);
        }
        for (tid,owner) in [(crate::TrackId(5),tr(1)),(id,tr(2)),(id,tr(99)),(id,StreamRef{epoch:Epoch(0),..tr(1)})] {assert!(d.add_track(tid,owner,&[],Default::default()).is_err());}
        assert_eq!(d.add_track(id,tr(1),&vec![good;MAX_TRACK_LINKS+1],Default::default()).unwrap_err().kind,ErrorKind::ResourceLimit);
        assert_eq!((d.tracks().len(),d.logical_bytes()),(0,n));
    }
    #[test] fn strict_refs_preserve_order_and_distinct_set_namespaces() {
        let mut d=desc(); let a=StreamRef{epoch:Epoch(1),id:StreamId(2)};let b=StreamRef{id:StreamId(1),..a};
        assert!(d.add_stream(stream(2,2)).is_err()); d.add_stream(stream(2,1)).unwrap(); d.add_stream(stream(1,1)).unwrap();
        assert!(d.add_stream(stream(1,1)).is_err()); let n=d.logical_bytes();
        for refs in [vec![a,a],vec![StreamRef{id:StreamId(9),..a}],vec![StreamRef{epoch:Epoch(0),..a}]] {assert!(d.add_set(7,SetKind::Program,&refs,Default::default()).is_err());}
        assert!(d.sets().is_empty()); assert_eq!(d.logical_bytes(),n);
        d.add_set(7,SetKind::Program,&[b,a],Default::default()).unwrap();
        d.add_set(7,SetKind::Group{raw_type:Some(8)},&[a],Default::default()).unwrap();
        assert!(d.add_set(7,SetKind::Group{raw_type:None},&[],Default::default()).is_err());assert_eq!(d.sets()[0].members(),&[b,a]);
    }
    #[test] fn exact_chapter_boundaries_and_unknown_duration() {
        let mut d=desc(); assert_eq!(d.duration(),None);
        assert!(ContainerDesc::new(Epoch(1),Some(t(-1,4)),Default::default()).is_err());
        assert_eq!(ContainerDesc::new(Epoch(1),Some(t(0,4)),Default::default()).unwrap().duration(),Some(t(0,4)));
        assert!(d.add_chapter(chapter(1,t(1,3),Some(t(333,1000)))).is_err());
        d.add_chapter(chapter(1,t(-1,3),Some(t(-2,6)))).unwrap();
        d.add_chapter(chapter(2,t(1,3),None)).unwrap(); assert_eq!(d.chapters()[1].end,None);
        assert!(d.add_chapter(chapter(1,t(0,1),None)).is_err());
    }
    #[test] fn capacity_rejects_without_partial_append() {
        let mut d=desc();for id in 0..MAX_STREAMS {d.add_stream(stream(id as u32,1)).unwrap();}
        assert_eq!(d.add_stream(stream(MAX_STREAMS as u32,1)).unwrap_err().kind,ErrorKind::ResourceLimit);
        assert_eq!(d.streams().len(),MAX_STREAMS); assert_eq!(sum(MAX_DESCRIPTION_BYTES,1).unwrap_err().kind,ErrorKind::ResourceLimit);
    }
    #[test]
    fn container_charges_language_bytes_and_preserves_data_descriptor() {
        let mut c = desc();
        let role = crate::stream::DataRole::TimedMetadata{namespace:*b"test",schema:1};
        let s = StreamDesc::new(StreamId(3),Epoch(1),MediaKind::Data,"raw",Default::default()).unwrap()
            .with_language(crate::stream::StreamLanguage::new("en-GB").unwrap()).with_data_role(role).unwrap();
        c.add_stream(s.clone()).unwrap();
        assert_eq!(c.logical_bytes(), 3+5);
        assert_eq!(c.stream(StreamId(3)).unwrap().data_role(), Some(role));
        assert!(c.add_stream(s).is_err());
        assert_eq!(c.logical_bytes(), 8);
    }

}
