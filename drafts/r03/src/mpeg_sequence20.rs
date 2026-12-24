//! Persistent bounded progressive MPEG-1/2 picture decoder. Initial packet
//! contains full sequence configuration and I picture; subsequent packets each
//! carry a single consecutive P picture or a complete closed-GOP I renewal. Retains only previous reconstructed
//! frame, no buffering/redecode of the elementary stream. Fixed 25 fps,
//! YUV420p8; forward motion, coded residuals and intra refresh. No B or geometry changes within epoch.
use crate::mpeg_intra_decode13::{initial_packet, renewal_packet, inter_packet, supported,padded_shape,crop_padded,SequenceMatrices};
use crate::video::{canonical_frame, copy_tight, VideoShape};
use fm_core::codec::{PullOutcome, SubmitStatus};
use fm_core::layout::PixelId;
use fm_core::packet::{PacketFlags, PacketHeader};
use fm_core::params::{FrameRate, MediaParams};
use fm_core::provider::{CatalogBuilder, DecodeFactory, Direction, Factory, OpenConfig, Support};
use fm_core::registry::{Availability, Capability, MediaKind, Operation, Provider};
use fm_core::session::{CodecBackend, DecodeBackend};
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId, TimeBase, Timestamp};

const MAX_PACKET: usize = 512 * 1024;
const MAX_FRAMES: usize = 32;

fn clock()->TimeBase{TimeBase::new(1,25).expect("fixed time base")}
fn err(kind:ErrorKind,msg:&'static str)->MediaError{MediaError::new(kind,msg)}
fn uns(msg:&'static str)->MediaError{err(ErrorKind::Unsupported,msg)}
fn bad(msg:&'static str)->MediaError{err(ErrorKind::InvalidData,msg)}
fn state(msg:&'static str)->MediaError{err(ErrorKind::InvalidState,msg)}
fn limit(msg:&'static str)->MediaError{err(ErrorKind::ResourceLimit,msg)}

struct FactoryImpl{codec:&'static str,budget:MemoryBudget}

fn shape_for(c:&OpenConfig,codec:&str)->Option<VideoShape>{
    let s=c.stream();
    if c.direction()!=Direction::Decode||c.threads()!=1||c.options().is_some()||
       s.kind()!=MediaKind::Video||s.codec_name()!=codec||s.time_base()!=Some(clock())||
       s.extradata().is_some()||s.codec_tag().is_some()||!s.metadata().is_empty()||!s.side_data().is_empty(){
        return None;
    }
    let params=s.params()?;
    if params.coding!=Default::default(){return None;}
    let MediaParams::Video(v)=&params.media else {return None;};
    if v.nominal_fps!=FrameRate::new(25,1).ok(){return None;}
    let z=v.coded?;
    let shape=VideoShape{width:z.width,height:z.height,format:v.pixel_id?};
    supported(shape).then_some(shape)
}
impl DecodeFactory for FactoryImpl{
    fn probe(&self,c:&OpenConfig)->Result<Support>{
        Ok(if shape_for(c,self.codec).is_some(){Support::Supported}else{Support::Unsupported})
    }
    fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{
        Ok(Box::new(Session::new(
            self.codec,shape_for(c,self.codec).ok_or_else(||uns("MPEG sequence profile"))?,
            c.stream().id(),c.stream().epoch(),self.budget.clone(),
        )))
    }
}

struct Session{
    codec:&'static str, shape:VideoShape, budget:MemoryBudget, stream:StreamId, epoch:Epoch,
    previous:Option<SharedBytes>,matrices:Option<SequenceMatrices>,ready:Option<Frame>,origin:Option<i64>,sent:usize,gop_index:usize,
    sequence_ended:bool,finished:bool,
}
impl Session{
    fn new(codec:&'static str,shape:VideoShape,stream:StreamId,epoch:Epoch,budget:MemoryBudget)->Self{
        Self{codec,shape,budget,stream,epoch,previous:None,matrices:None,ready:None,origin:None,sent:0,gop_index:0,sequence_ended:false,finished:false}
    }
}
impl CodecBackend<Packet,Frame> for Session{
    fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
        if self.finished{return Err(state("MPEG sequence decoder finished"));}
        if self.ready.is_some(){return Ok(SubmitStatus::NeedOutput);}
        if self.sequence_ended{return Err(state("MPEG sequence end requires a new epoch"));}
        if self.sent>=MAX_FRAMES{return Err(limit("MPEG sequence picture cap"));}
        let pts=p.pts().ok_or_else(||uns("MPEG missing PTS"))?;
        let flags=p.flags();
        if p.stream()!=self.stream||p.epoch()!=self.epoch||flags.corrupt||flags.discard||
           (self.sent==0 && !flags.key)||!p.metadata().is_empty()||!p.side_data().is_empty()||
           p.dts()!=Some(pts)||pts.base()!=clock()||p.duration()!=Some(Timestamp::new(1,clock())){
            return Err(uns("MPEG sequence packet flags or timing"));
        }
        let origin=self.origin.unwrap_or(pts.ticks());
        if origin.checked_add(self.sent as i64)!=Some(pts.ticks())||pts.ticks()==i64::MAX{
            return Err(uns("MPEG discontinuity requires reset"));
        }
        let input=p.payload().as_slice();
        if input.is_empty()||input.len()>MAX_PACKET{return Err(limit("MPEG packet extent"));}
        // Output/reference allocations use the real shared budget. Uncharged
        // bounded temporary reconstruction/syntax allocations are preflighted,
        // not claimed as byte-exact process accounting.
        let need=padded_shape(self.shape).bytes()?*2+if padded_shape(self.shape)==self.shape{0}else{self.shape.bytes()?*2}+128*1024;
        if need>self.budget.limit().saturating_sub(self.budget.used()){
            return Err(limit("MPEG sequence scratch and output budget"));
        }
        let (raw,terminal,matrices)=match (&self.previous,&self.matrices){
            (None,None)=>initial_packet(self.codec,input,self.shape)?,
            (Some(_),Some(_)) if flags.key=>renewal_packet(self.codec,input,self.shape)?,
            (Some(previous),Some(matrices))=>{
                let (raw,terminal)=inter_packet(self.codec,input,self.shape,self.gop_index,previous.as_slice(),matrices)?;
                (raw,terminal,*matrices)
            },
            _=>return Err(state("MPEG reference/configuration invariant")),
        };
        let payload=SharedBytes::copy_from_slice(&self.budget,&raw)?;
        let visible=if padded_shape(self.shape)==self.shape{payload.clone()}else{SharedBytes::copy_from_slice(&self.budget,&crop_padded(&raw,self.shape)?)?};
        let frame=canonical_frame(self.shape,self.codec,self.stream,self.epoch,Some(pts),
            Some(Timestamp::new(1,clock())),visible)?;
        // Commit only after all fallible operations. The core guarded session
        // handles error/epoch lifecycle. A pending frame and its reference share
        // storage for aligned extents; partial-MB reference and visible output are charged separately.
        self.previous=Some(payload);
        self.matrices=Some(matrices);
        self.ready=Some(frame);
        self.origin=Some(origin);
        self.sent+=1;
        self.gop_index=if flags.key{1}else{self.gop_index+1};
        self.sequence_ended=terminal;
        Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self)->Result<PullOutcome<Frame>>{
        Ok(match self.ready.take(){Some(f)=>PullOutcome::Item(f),None if self.finished=>PullOutcome::Eof,None=>PullOutcome::NeedInput})
    }
    fn finish(&mut self)->Result<()>{
        if self.finished{return Err(state("MPEG sequence decoder already finished"));}
        self.previous=None;
        self.matrices=None;
        self.finished=true;
        Ok(())
    }
    fn discard(&mut self,next:Epoch)->Result<()>{
        *self=Self::new(self.codec,self.shape,self.stream,next,self.budget.clone());
        Ok(())
    }
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
    for codec in ["mpeg1video","mpeg2video"]{
        b.register(Capability::new(format!("native.{codec}.sequence.decode"),codec.into(),vec![],
            MediaKind::Video,Operation::Decode,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),
            1,Availability::DeclaredAvailable)?,
            Factory::Decode(Box::new(FactoryImpl{codec,budget:budget.clone()})))?;
    }
    Ok(())
}
fn fixture_config(codec:&str,s:VideoShape,rate:Option<FrameRate>)->Result<OpenConfig>{
    use fm_core::params::{CodecParams,CodedSize,VideoParams};
    use fm_core::provider::BackendPolicy;
    use fm_core::stream::StreamOptions;
    OpenConfig::new(fm_core::StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Video,codec,
        StreamOptions{time_base:Some(clock()),params:Some(CodecParams{
            media:MediaParams::Video(VideoParams{coded:Some(CodedSize{width:s.width,height:s.height}),
                pixel_id:Some(s.format),nominal_fps:rate}),coding:Default::default(),
        }),..Default::default()})?,Direction::Decode,BackendPolicy::Exact(Provider::NativeRust),1)
}
fn packet(budget:&MemoryBudget,bytes:&[u8],i:usize,base:i64,epoch:Epoch,key:bool)->Result<Packet>{
    let pts=Timestamp::new(base+i as i64,clock());
    Packet::new(StreamId(0),epoch,SharedBytes::copy_from_slice(budget,bytes)?,
        PacketHeader{pts:Some(pts),dts:Some(pts),duration:Some(Timestamp::new(1,clock())),
            flags:PacketFlags{key,..Default::default()},..Default::default()},Default::default())
}
/// Fixture consumes BE u32 lengths and one complete coded picture per packet.
pub fn fixture_decode(codec:&str,w:u32,h:u32,count:usize,mut input:&[u8])->Result<Vec<u8>>{
    use fm_core::codec::{Decoder as _,PushOutcome};
    use fm_core::provider::Instance;
    let shape=VideoShape{width:w,height:h,format:PixelId::Yuv420p8};
    if !(1..=MAX_FRAMES).contains(&count)||!supported(shape){return Err(uns("MPEG fixture geometry/count"));}
    let budget=MemoryBudget::new(16*1024*1024);
    let cat=crate::catalog(&budget)?;
    let c=fixture_config(codec,shape,FrameRate::new(25,1).ok())?;
    let selected=cat.select(&c)?;
    if selected.capability().id()!=format!("native.{codec}.sequence.decode"){
        return Err(bad("MPEG sequence fixture selected wrong factory"));
    }
    let Instance::Decode(mut dec)=selected.open()?.instance else{return Err(bad("MPEG decoder missing"));};
    let mut out=Vec::new();
    for i in 0..count{
        let n=u32::from_be_bytes(input.get(..4).ok_or_else(||bad("MPEG packet length"))?.try_into().unwrap()) as usize;
        if n>MAX_PACKET{return Err(limit("MPEG packet cap"));}
        let bytes=input.get(4..4+n).ok_or_else(||bad("MPEG packet extent"))?;
        input=&input[4+n..];
        let p=packet(&budget,bytes,i,-7,Epoch(0),bytes.starts_with(&[0,0,1,0xb3]))?;
        if !matches!(dec.push(p).map_err(|e|e.error)?,PushOutcome::Accepted){return Err(bad("unexpected backpressure"));}
        let PullOutcome::Item(f)=dec.pull()? else{return Err(bad("missing MPEG frame"));};
        if f.pts()!=Some(Timestamp::new(-7+i as i64,clock()))||f.duration()!=Some(Timestamp::new(1,clock())){
            return Err(bad("MPEG fixture output timing mismatch"));
        }
        let Frame::Video(v)=f else{return Err(bad("MPEG nonvideo output"));};
        out.extend_from_slice(&copy_tight(&v,shape)?);
        if !matches!(dec.pull()?,PullOutcome::NeedInput){return Err(bad("duplicate MPEG picture"));}
    }
    if !input.is_empty(){return Err(bad("trailing MPEG packet records"));}
    dec.finish()?;
    if !matches!(dec.pull()?,PullOutcome::Eof){return Err(bad("MPEG drain mismatch"));}
    Ok(out)
}

#[cfg(test)]
mod tests{
    use super::*;
    use fm_core::codec::{Decoder as _,PushOutcome};
    use fm_core::provider::Instance;
    fn shape()->VideoShape{VideoShape{width:32,height:32,format:PixelId::Yuv420p8}}
    fn anchor(codec:&str)->&'static [u8]{
        if codec=="mpeg1video"{include_bytes!("../tools/fixtures/wave13-intra-ac.m1v")}
        else{include_bytes!("../tools/fixtures/wave13-intra-ac.m2v")}
    }
    fn inter(codec:&str)->Vec<u8>{
        let hex=if codec=="mpeg1video"{"000001000057fff880000001011279c0000001021279c0"}
            else{"000001000057fffb80000001b5811ff34180000001011279c0000001021279c0"};
        hex.as_bytes().chunks_exact(2).map(|p|u8::from_str_radix(std::str::from_utf8(p).unwrap(),16).unwrap()).collect()
    }
    #[test]
    fn catalog_profile_and_guarded_backpressure_reset(){
        for codec in ["mpeg1video","mpeg2video"]{
            let budget=MemoryBudget::new(1<<20);
            let cat=crate::catalog(&budget).unwrap();
            let config=fixture_config(codec,shape(),FrameRate::new(25,1).ok()).unwrap();
            let selected=cat.select(&config).unwrap();
            assert_eq!(selected.capability().id(),format!("native.{codec}.sequence.decode"));
            let old=fixture_config(codec,shape(),None).unwrap();
            assert_eq!(cat.select(&old).unwrap().capability().id(),format!("native.{codec}.decode"));
            let Instance::Decode(mut dec)=selected.open().unwrap().instance else{panic!()};
            assert!(matches!(dec.pull().unwrap(),PullOutcome::NeedInput));
            assert!(matches!(dec.push(packet(&budget,anchor(codec),0,-5,Epoch(0),true).unwrap()).unwrap(),PushOutcome::Accepted));
            let p=packet(&budget,&inter(codec),1,-5,Epoch(0),false).unwrap();
            let addr=p.payload().as_slice().as_ptr();
            let PushOutcome::NeedOutput(p)=dec.push(p).unwrap() else{panic!()};
            assert_eq!(addr,p.payload().as_slice().as_ptr());
            let PullOutcome::Item(first)=dec.pull().unwrap()else{panic!()};
            assert_eq!(first.pts(),Some(Timestamp::new(-5,clock())));
            assert!(matches!(dec.push(p).unwrap(),PushOutcome::Accepted));
            dec.finish().unwrap();
            let PullOutcome::Item(second)=dec.pull().unwrap()else{panic!()};
            assert_eq!(second.pts(),Some(Timestamp::new(-4,clock())));
            assert_eq!(first.duration(),second.duration());
            let (Frame::Video(first),Frame::Video(second))=(first,second)else{panic!()};
            assert_eq!(copy_tight(&first,shape()).unwrap(),copy_tight(&second,shape()).unwrap());
            assert!(matches!(dec.pull().unwrap(),PullOutcome::Eof));
            dec.reset(Epoch(1)).unwrap();
            assert!(matches!(dec.pull().unwrap(),PullOutcome::NeedInput));
            let wrong=packet(&budget,anchor(codec),0,99,Epoch(0),true).unwrap();
            assert!(dec.push(wrong).is_err());
            assert!(matches!(dec.push(packet(&budget,anchor(codec),0,99,Epoch(1),true).unwrap()).unwrap(),PushOutcome::Accepted));
            dec.reset(Epoch(2)).unwrap(); // unpulled frame and previous reference discarded
            assert!(matches!(dec.pull().unwrap(),PullOutcome::NeedInput));
        }
    }
    #[test]
    fn malformed_packet_atomic_and_terminal_sequence(){
        let budget=MemoryBudget::new(1<<20);
        for codec in ["mpeg1video","mpeg2video"]{
            let mut session=Session::new(codec,shape(),StreamId(0),Epoch(0),budget.clone());
            assert_eq!(session.submit(&packet(&budget,anchor(codec),0,0,Epoch(0),true).unwrap()).unwrap(),SubmitStatus::Accepted);
            assert!(matches!(session.receive().unwrap(),PullOutcome::Item(_)));
            let charged=budget.used();
            assert_eq!(charged,shape().bytes().unwrap());
            let p=inter(codec);
            let mut two=p.clone();two.extend(&p);
            for (badbytes,i,key) in [(&two[..],1,false),(&p[..],2,false),(&p[..],1,true),(&p[..p.len()-1],1,false)]{
                assert!(session.submit(&packet(&budget,badbytes,i,0,Epoch(0),key).unwrap()).is_err());
                assert_eq!(session.sent,1);
                assert!(matches!(session.receive().unwrap(),PullOutcome::NeedInput));
                assert_eq!(budget.used(),charged);
            }
            let mut terminal=p;terminal.extend([0,0,1,0xb7]);
            session.submit(&packet(&budget,&terminal,1,0,Epoch(0),false).unwrap()).unwrap();
            assert!(matches!(session.receive().unwrap(),PullOutcome::Item(_)));
            assert!(session.submit(&packet(&budget,&terminal,2,0,Epoch(0),false).unwrap()).is_err());
            session.finish().unwrap();assert_eq!(budget.used(),0);
            assert!(matches!(session.receive().unwrap(),PullOutcome::Eof));
        }
    }
    #[test]
    fn renewal_preserves_global_clock_and_atomically_resets_gop_index(){
        for codec in ["mpeg1video","mpeg2video"]{
            let budget=MemoryBudget::new(1<<20);
            let mut s=Session::new(codec,shape(),StreamId(0),Epoch(0),budget.clone());
            let first=anchor(codec);
            let gop=first.windows(4).position(|x|x==[0,0,1,0xb8]).unwrap()+7;
            for (i,key,bytes) in [(0,true,first),(1,false,&inter(codec))]{
                s.submit(&packet(&budget,bytes,i,-7,Epoch(0),key).unwrap()).unwrap();
                assert!(matches!(s.receive().unwrap(),PullOutcome::Item(_)));
            }
            let mut open=first.to_vec();open[gop]&=!0x40;
            let charge=budget.used();
            assert!(s.submit(&packet(&budget,&open,2,-7,Epoch(0),true).unwrap()).is_err());
            assert_eq!(s.sent,2);assert_eq!(s.gop_index,2);assert_eq!(budget.used(),charge);
            s.submit(&packet(&budget,first,2,-7,Epoch(0),true).unwrap()).unwrap();
            let PullOutcome::Item(f)=s.receive().unwrap()else{panic!()};
            assert_eq!(f.pts(),Some(Timestamp::new(-5,clock())));
            s.submit(&packet(&budget,&inter(codec),3,-7,Epoch(0),false).unwrap()).unwrap();
            let PullOutcome::Item(f)=s.receive().unwrap()else{panic!()};
            assert_eq!(f.pts(),Some(Timestamp::new(-4,clock())));
            assert_eq!(s.gop_index,2);assert_eq!(s.sent,4);
        }
    }
    #[test]
    fn partial_macroblock_reference_and_crop_are_separately_charged(){
        let budget=MemoryBudget::new(1<<20);
        for codec in ["mpeg1video","mpeg2video"]{
            let shape=VideoShape{width:30,height:30,format:PixelId::Yuv420p8};
            let mut first=anchor(codec).to_vec();
            // The original 32x32 coded macroblock array remains valid.
            first[4]=1;first[5]=0xe0;first[6]=30;
            let mut session=Session::new(codec,shape,StreamId(0),Epoch(0),budget.clone());
            session.submit(&packet(&budget,&first,0,0,Epoch(0),true).unwrap()).unwrap();
            assert_eq!(budget.used(),padded_shape(shape).bytes().unwrap()+shape.bytes().unwrap());
            let PullOutcome::Item(frame)=session.receive().unwrap()else{panic!()};
            let Frame::Video(video)=frame else{panic!()};
            assert_eq!(copy_tight(&video,shape).unwrap().len(),1350);
            drop(video);assert_eq!(budget.used(),1536);
            session.submit(&packet(&budget,&inter(codec),1,0,Epoch(0),false).unwrap()).unwrap();
            assert_eq!(budget.used(),1536+1350);
            session.discard(Epoch(1)).unwrap();assert_eq!(budget.used(),0);
        }
    }
    #[test]
    fn reference_and_pending_frame_share_payload_budget(){
        let budget=MemoryBudget::new(1<<20);
        let mut session=Session::new("mpeg1video",shape(),StreamId(0),Epoch(0),budget.clone());
        session.submit(&packet(&budget,anchor("mpeg1video"),0,0,Epoch(0),true).unwrap()).unwrap();
        assert_eq!(budget.used(),shape().bytes().unwrap());
        let PullOutcome::Item(frame)=session.receive().unwrap()else{panic!()};
        session.submit(&packet(&budget,&inter("mpeg1video"),1,0,Epoch(0),false).unwrap()).unwrap();
        assert_eq!(budget.used(),shape().bytes().unwrap()*2);
        drop(frame); assert_eq!(budget.used(),shape().bytes().unwrap());
        session.discard(Epoch(1)).unwrap();assert_eq!(budget.used(),0);
    }
}
