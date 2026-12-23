//! UTF-8 SubRip and WebVTT elementary *cue payloads*, not container files.
//! One timed text cue per packet. No rendering, style, settings, identifier,
//! track header, SRT index/timestamp-line parsing, or implicit charset repair.
//! Only known millisecond timing and the canonical plain-text subset below.
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes,
              StreamDesc, StreamId, TimeBase, Timestamp};
use fm_core::codec::{Decoder, Encoder, PullOutcome, PushOutcome, SubmitStatus};
use fm_core::frame::FrameAnnotations;
use fm_core::packet::{PacketFlags, PacketHeader};
use fm_core::params::{CodecParams, MediaParams};
use fm_core::provider::{BackendPolicy,CatalogBuilder,DecodeFactory,Direction,EncodeFactory,
                        Factory,Instance,OpenConfig,Support};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider};
use fm_core::session::{CodecBackend,DecodeBackend,EncodeBackend};
use fm_core::stream::StreamOptions;
use fm_core::subtitle::{CueBody,CueText,SubtitleCue,TextFormat,MAX_TEXT_BYTES};

fn bad(s:&'static str)->MediaError { MediaError::new(ErrorKind::InvalidData,s) }
fn unsup(s:&'static str)->MediaError { MediaError::new(ErrorKind::Unsupported,s) }
fn cap()->MediaError { MediaError::new(ErrorKind::ResourceLimit,"subtitle text exceeds bounded profile") }
fn state()->MediaError { MediaError::new(ErrorKind::InvalidState,"invalid subtitle session state") }

#[derive(Clone,Copy,Debug,Eq,PartialEq)]
enum Syntax { SubRip, WebVtt, MovText, RawText }
/// Normal form of a supported tx3g sample description: default white Arial
/// 16, black background, default positioning; no track-specific styling.
pub const TX3G_DEFAULT:[u8;48]=[0,0,0,0,1,255,0,0,0,255,0,0,0,0,0,0,0,0,0,0,0,0,0,1,0,16,255,255,255,255,0,0,0,18,102,116,97,98,0,1,0,1,5,65,114,105,97,108];
fn tx3g_config(data:&[u8])->bool {
    let Some(tail)=data.strip_prefix(&TX3G_DEFAULT) else{return false;};
    tail.is_empty() || (tail.len()==20 && tail[..8]==*b"\0\0\0\x14btrt")
}
impl Syntax {
    fn name(self)->&'static str { match self { Self::SubRip=>"subrip",Self::WebVtt=>"webvtt",Self::MovText=>"mov_text",Self::RawText=>"text" } }
}
fn checked_utf8(raw:&[u8])->Result<&str> {
    if raw.len()>MAX_TEXT_BYTES {return Err(cap());}
    std::str::from_utf8(raw).map_err(|_|bad("cue is not UTF-8"))
}
fn plain(text:&str)->Result<()> {
    if text.is_empty(){return Err(unsup("empty text is not an implicit clear event"));}
    if text.chars().any(|c|(c.is_control() && c!='\n') || matches!(c,'\u{feff}'|'{'|'}'|'\\')){
        return Err(unsup("text control, BOM or override syntax not in plain profile"));
    }
    // A blank line separates container cues; do not silently trim or split.
    if text.split('\n').any(|line|line.is_empty() || line.trim()!=line){
        return Err(unsup("empty or edge-whitespace cue line"));
    }
    Ok(())
}
const ESCAPES:[(&str,&str);3]=[("&amp;","&"),("&lt;","<"),("&gt;",">")];
fn convert(syntax:Syntax,direction:Direction,raw:&[u8])->Result<Vec<u8>> {
    if syntax==Syntax::MovText {
        if raw.len()>usize::from(u16::MAX)+2 {return Err(cap());}
        let text=if direction==Direction::Decode{
            let n=raw.get(..2).ok_or_else(||bad("truncated tx3g sample length"))?;
            let n=usize::from(u16::from_be_bytes([n[0],n[1]]));
            if n>raw.len()-2{return Err(bad("tx3g text exceeds sample"));}
            if n!=raw.len()-2{return Err(unsup("tx3g style or other sample boxes not supported"));}
            &raw[2..]
        }else{raw};
        if text.is_empty(){return Err(unsup("use explicit tx3g Clear event"));}
        if text.len()>usize::from(u16::MAX){return Err(cap());}
        plain(checked_utf8(text)?)?;
        let mut out=Vec::new();let prefix=if direction==Direction::Encode{2}else{0};
        out.try_reserve_exact(text.len()+prefix).map_err(|_|cap())?;
        if prefix!=0{out.extend_from_slice(&(text.len() as u16).to_be_bytes());}
        out.extend_from_slice(text);return Ok(out);
    }
    let text=checked_utf8(raw)?;
    plain(text)?;
    if matches!(syntax,Syntax::SubRip|Syntax::RawText) {
        if text.contains(['<','>','&']) {return Err(unsup("HTML/entities outside plain subtitle profile"));}
        let mut out=Vec::new();out.try_reserve_exact(raw.len()).map_err(|_|cap())?;
        out.extend_from_slice(raw);return Ok(out);
    }
    if direction==Direction::Decode && text.contains(['<','>']) {
        return Err(unsup("WebVTT cue tags/timestamps or unescaped angle brackets"));
    }
    let mut out=Vec::new();
    if direction==Direction::Encode {
        let n=raw.iter().try_fold(0usize,|n,&b|n.checked_add(match b{b'&'=>5,b'<'|b'>'=>4,_=>1})).ok_or_else(cap)?;
        if n>MAX_TEXT_BYTES{return Err(cap());}
        out.try_reserve_exact(n).map_err(|_|cap())?;
        for &b in raw {
            match b {b'&'=>out.extend_from_slice(b"&amp;"),b'<'=>out.extend_from_slice(b"&lt;"),
                b'>'=>out.extend_from_slice(b"&gt;"),_=>out.push(b)}
        }
    } else {
        out.try_reserve_exact(raw.len()).map_err(|_|cap())?;
        let mut rest=text;
        while let Some(at)=rest.find('&') {
            out.extend_from_slice(&rest.as_bytes()[..at]);rest=&rest[at..];
            let (entity,value)=ESCAPES.iter().find(|(e,_)|rest.starts_with(e)).ok_or_else(||unsup("unsupported or unterminated WebVTT entity"))?;
            out.extend_from_slice(value.as_bytes());rest=&rest[entity.len()..];
        }
        out.extend_from_slice(rest.as_bytes());
    }
    Ok(out)
}

fn timing(clock:TimeBase,pts:Option<Timestamp>,duration:Option<Timestamp>)->Result<(Timestamp,Timestamp)> {
    let (p,d)=(pts.ok_or_else(||bad("cue needs explicit PTS"))?,duration.ok_or_else(||bad("cue needs explicit duration"))?);
    if p.base()!=clock||d.base()!=clock||d.ticks()<=0{return Err(unsup("requires positive cue duration and PTS in negotiated timebase"));}
    p.ticks().checked_add(d.ticks()).ok_or_else(||MediaError::new(ErrorKind::Overflow,"cue end overflow"))?;
    Ok((p,d))
}
#[derive(Clone)]
struct Native {syntax:Syntax,budget:MemoryBudget,clock:TimeBase}
impl Native {
    fn supported(&self,c:&OpenConfig,d:Direction)->bool{
        let s=c.stream();
        c.direction()==d&&c.threads()==1&&c.options().is_none()&&s.kind()==MediaKind::Subtitle
          &&s.codec_name()==self.syntax.name()&&s.time_base().is_some_and(|x|x.num()==1 && (x.den()==1000 || (matches!(self.syntax,Syntax::MovText|Syntax::RawText) && x.den()==1_000_000)))
          &&(if self.syntax==Syntax::MovText {s.extradata().is_some_and(|b|tx3g_config(b.as_slice()))
             &&s.codec_tag().is_none_or(|t|t==u32::from_le_bytes(*b"tx3g"))} else if self.syntax==Syntax::RawText {s.extradata().is_none()&&s.codec_tag().is_none_or(|t|t==u32::from_le_bytes(*b"UTF8"))}else{s.extradata().is_none()&&s.codec_tag().is_none()})&&s.metadata().is_empty()&&s.side_data().is_empty()
          &&s.params().is_some_and(|p|matches!(p.media,MediaParams::Subtitle)&&p.coding==Default::default())
    }
    fn decode(&self,input:&Packet)->Result<Frame>{
        let (p,d)=timing(self.clock,input.pts(),input.duration())?;
        if input.dts().is_some_and(|x|x!=p)||input.flags().corrupt||input.flags().discard
          ||!input.side_data().is_empty()||!input.metadata().is_empty(){return Err(unsup("cue packet timing/annotations cannot be represented"));}
        let body=if self.syntax==Syntax::MovText && input.payload().as_slice()==[0,0] { CueBody::Clear }else{
            let bytes=convert(self.syntax,Direction::Decode,input.payload().as_slice())?;
            CueBody::Text(CueText::from_utf8(TextFormat::Plain,&self.budget,&bytes)?)
        };
        Ok(Frame::Subtitle(SubtitleCue::new(input.stream(),input.epoch(),Some(p),body,FrameAnnotations::new(Some(d),Default::default())?)))
    }
    fn encode(&self,input:&Frame)->Result<Packet>{
        let Frame::Subtitle(c)=input else{return Err(unsup("text subtitle frame required"));};
        if !c.annotations().side_data().is_empty()||!c.annotations().metadata().is_empty(){
            return Err(unsup("styled/annotated cue not in plain profile"));
        }
        let (p,d)=timing(self.clock,c.pts(),c.duration())?;
        let bytes=match c.body() {
            CueBody::Text(t) if t.format()==TextFormat::Plain =>convert(self.syntax,Direction::Encode,t.bytes())?,
            CueBody::Clear if self.syntax==Syntax::MovText=>vec![0,0],
            _=>return Err(unsup("unsupported cue type or syntax"))
        };
        Packet::new(c.stream(),c.epoch(),SharedBytes::copy_from_slice(&self.budget,&bytes)?,
          PacketHeader{pts:Some(p),dts:Some(p),duration:Some(d),flags:PacketFlags{key:true,..Default::default()},..Default::default()},Default::default())
    }
}
struct Slot<O,F>{out:Option<O>,end:bool,op:F}
impl<I,O,F:Fn(&I)->Result<O>> CodecBackend<I,O> for Slot<O,F> {
    fn submit(&mut self,v:&I)->Result<SubmitStatus>{
        if self.end{return Err(state());}
        if self.out.is_some(){return Ok(SubmitStatus::NeedOutput);}
        self.out=Some((self.op)(v)?);Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self)->Result<PullOutcome<O>>{
        Ok(match self.out.take(){Some(x)=>PullOutcome::Item(x),None if self.end=>PullOutcome::Eof,None=>PullOutcome::NeedInput})
    }
    fn finish(&mut self)->Result<()>{self.end=true;Ok(())}
    fn discard(&mut self,_:Epoch)->Result<()>{self.end=false;self.out=None;Ok(())}
}
macro_rules! factory {
    ($trait:ident,$backend:ident,$input:ty,$direction:ident,$function:ident)=>{
        impl $trait for Native {
            fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if self.supported(c,Direction::$direction){Support::Supported}else{Support::Unsupported})}
            fn open(&self,c:&OpenConfig)->Result<Box<$backend>>{
                if !self.supported(c,Direction::$direction){return Err(unsup("unsupported subtitle stream config"));}
                let mut copy=self.clone();copy.clock=c.stream().time_base().ok_or_else(state)?;
                Ok(Box::new(Slot{out:None,end:false,op:move|i:&$input|copy.$function(i)}))
            }
        }
    }
}
factory!(DecodeFactory,DecodeBackend,Packet,Decode,decode);
factory!(EncodeFactory,EncodeBackend,Frame,Encode,encode);
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
    for syntax in [Syntax::SubRip,Syntax::WebVtt,Syntax::MovText,Syntax::RawText] {
        let f=Native{syntax,budget:budget.clone(),clock:TimeBase::new(1,1000)?};
        for (dir,op,fac) in [("decode",Operation::Decode,Factory::Decode(Box::new(f.clone()))),("encode",Operation::Encode,Factory::Encode(Box::new(f)))] {
            b.register(Capability::new(format!("native.{}.{}",syntax.name(),dir),syntax.name().into(),vec![],
               MediaKind::Subtitle,op,Provider::NativeRust,env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?,fac)?;
        }
    }
    Ok(())
}
/// Qualification helper: dispatch through the actual guarded provider registry.
/// IO is a single *demuxed payload* on decode, a single plain cue on encode.
pub fn fixture(codec:&str,direction:Direction,pts_ms:i64,duration_ms:i64,input:&[u8])->Result<Vec<u8>>{
    if input.len()>MAX_TEXT_BYTES{return Err(cap());}
    let id=StreamId(0);let ep=Epoch(0);let ms=TimeBase::new(1,1000)?;
    let pts=Some(Timestamp::new(pts_ms,ms));let duration=Some(Timestamp::new(duration_ms,ms));
    let stream=StreamDesc::new(id,ep,MediaKind::Subtitle,codec,StreamOptions{
        time_base:Some(ms),params:Some(CodecParams::unspecified(MediaKind::Subtitle)),
        extradata:if codec=="mov_text"{Some(SharedBytes::copy_from_slice(&MemoryBudget::new(48),&TX3G_DEFAULT)?)}else{None},..Default::default()})?;
    let cfg=OpenConfig::new(stream,direction,BackendPolicy::Exact(Provider::NativeRust),1)?;
    let budget=MemoryBudget::new(2*MAX_TEXT_BYTES);
    let mut cat=CatalogBuilder::new();register(&mut cat,&budget)?;let cat=cat.freeze();
    let opened=cat.select(&cfg)?.open()?;
    match opened.instance {
        Instance::Decode(mut dec)=>{
            let pkt=Packet::new(id,ep,SharedBytes::copy_from_slice(&budget,input)?,PacketHeader{pts,dts:pts,duration,..Default::default()},Default::default())?;
            if !matches!(dec.push(pkt).map_err(|e|e.error)?,PushOutcome::Accepted){return Err(state());}
            dec.finish()?;
            let PullOutcome::Item(frame)=dec.pull()? else{return Err(state());};
            fm_core::stream_contract::validate_frame_against_stream(cfg.stream(),&frame)?;
            let Frame::Subtitle(c)=frame else{return Err(state());};
            if c.pts()!=pts||c.duration()!=duration||!matches!(dec.pull()?,PullOutcome::Eof){return Err(state());}
            match c.body(){CueBody::Text(t) if t.format()==TextFormat::Plain=>Ok(t.bytes().to_vec()),
                CueBody::Clear if codec=="mov_text"=>Ok(Vec::new()),_=>Err(state())}
        }
        Instance::Encode(mut enc)=>{
            let cue=CueText::from_utf8(TextFormat::Plain,&budget,input)?;
            let frame=Frame::Subtitle(SubtitleCue::new(id,ep,pts,CueBody::Text(cue),FrameAnnotations::new(duration,Default::default())?));
            if !matches!(enc.push(frame).map_err(|e|e.error)?,PushOutcome::Accepted){return Err(state());}
            enc.finish()?;let PullOutcome::Item(p)=enc.pull()? else{return Err(state());};
            if p.pts()!=pts||p.dts()!=pts||p.duration()!=duration||!matches!(enc.pull()?,PullOutcome::Eof){return Err(state());}
            Ok(p.payload().as_slice().to_vec())
        }
    }
}
#[cfg(test)]
mod tests{
    use super::*;
    fn bytes(b:&[u8])->SharedBytes{SharedBytes::copy_from_slice(&MemoryBudget::new(b.len()),b).unwrap()}
    fn ms(n:i64)->Timestamp{Timestamp::new(n,TimeBase::new(1,1000).unwrap())}
    fn native(b:usize)->Native{Native{syntax:Syntax::WebVtt,budget:MemoryBudget::new(b),clock:ms(1).base()}}
    #[test]fn raw_text_accepts_utf8_tag_and_explicit_microsecond_clock(){
        let b=MemoryBudget::new(2048); let clock=TimeBase::new(1,1_000_000).unwrap();
        let f=Native{syntax:Syntax::RawText,budget:b.clone(),clock};
        let make=|tag| OpenConfig::new(StreamDesc::new(StreamId(7),Epoch(0),MediaKind::Subtitle,"text",
            StreamOptions{time_base:Some(clock),codec_tag:tag,params:Some(CodecParams::unspecified(MediaKind::Subtitle)),..Default::default()}).unwrap(),
            Direction::Decode,BackendPolicy::Exact(Provider::NativeRust),1).unwrap();
        assert!(f.supported(&make(Some(u32::from_le_bytes(*b"UTF8"))),Direction::Decode));
        assert!(!f.supported(&make(Some(u32::from_le_bytes(*b"UTF7"))),Direction::Decode));
        let p=Timestamp::new(-120,clock); let d=Timestamp::new(250_000,clock);
        let pkt=Packet::new(StreamId(7),Epoch(0),SharedBytes::copy_from_slice(&b,b"plain text").unwrap(),
            PacketHeader{pts:Some(p),dts:Some(p),duration:Some(d),..Default::default()},Default::default()).unwrap();
        let cue=f.decode(&pkt).unwrap();
        assert_eq!(cue.pts(),Some(p));assert_eq!(cue.duration(),Some(d));
        let Frame::Subtitle(c)=cue else{panic!()};let CueBody::Text(t)=c.body() else{panic!()};assert_eq!(t.bytes(),b"plain text");
    }
    #[test]fn unicode_multiline_and_negative_anchor_via_catalog(){
        let text="Résumé — Привет 🌱\n第二行".as_bytes();
        for n in ["subrip","webvtt","text"]{
            let packet=fixture(n,Direction::Encode,-125,1625,text).unwrap();
            assert_eq!(fixture(n,Direction::Decode,-125,1625,&packet).unwrap(),text);
        }
        assert!(fixture("ass",Direction::Decode,0,100,text).is_err());
    }
    #[test]fn webvtt_entities_escape_once_and_do_not_create_markup(){
        let s=b"A <name> & &amp;";
        let encoded=fixture("webvtt",Direction::Encode,0,1,s).unwrap();
        assert_eq!(encoded,b"A &lt;name&gt; &amp; &amp;amp;");
        assert_eq!(fixture("webvtt",Direction::Decode,0,1,&encoded).unwrap(),s);
        for v in [b"<b>B</b>".as_slice(),b"? &quot;",b"&",b"A > B",b"&amp"]{
            assert!(fixture("webvtt",Direction::Decode,0,1,v).is_err());
        }
        assert!(fixture("subrip",Direction::Encode,0,1,s).is_err());
    }
    #[test]fn rejects_invalid_text_controls_blank_lines_and_overflow(){
        for n in ["subrip","webvtt","text"]{
            for b in [&[][..],b" x",b"line\n\nx",b"x\r\ny",b"x\0",b"{\\an8}x",b"\xEF\xBB\xBFfoo",b"\xff"] {
                assert!(fixture(n,Direction::Decode,0,1,b).is_err());
            }
            assert!(fixture(n,Direction::Decode,i64::MAX,1,b"ok").is_err());
            assert!(fixture(n,Direction::Decode,1,0,b"ok").is_err());
        }
        let max=vec![b'x';MAX_TEXT_BYTES];assert_eq!(fixture("subrip",Direction::Decode,0,1,&max).unwrap().len(),MAX_TEXT_BYTES);
        assert!(fixture("subrip",Direction::Decode,0,1,&vec![b'x';MAX_TEXT_BYTES+1]).is_err());
        assert_eq!(fixture("webvtt",Direction::Encode,0,1,&vec![b'&';MAX_TEXT_BYTES/5+1]).unwrap_err().kind,ErrorKind::ResourceLimit);
    }
    #[test]fn rejects_metadata_timing_changes_and_non_plain_bodies(){
        let f=native(64);
        let id=StreamId(0);let ep=Epoch(0);
        let mut h=PacketHeader{pts:Some(ms(-12)),dts:Some(ms(-13)),duration:Some(ms(7)),..Default::default()};
        let packet=|h,a|Packet::new(id,ep,bytes(b"x"),h,a).unwrap();
        assert!(f.decode(&packet(h,Default::default())).is_err());
        h.dts=None;h.flags.corrupt=true;assert!(f.decode(&packet(h,Default::default())).is_err());h.flags.corrupt=false;
        let mut a=fm_core::packet::PacketAnnotations::default();a.push_side(fm_core::packet::SideData{kind:fm_core::packet::SideDataKind::Opaque{namespace:*b"vtt ",type_id:1},data:bytes(b"align:start")}).unwrap();
        assert!(f.decode(&packet(h,a)).is_err());
        h.duration=None;assert!(f.decode(&packet(h,Default::default())).is_err());
        for body in [CueBody::Clear,CueBody::Text(CueText::from_utf8(TextFormat::Ass,&MemoryBudget::new(8),b"test").unwrap())]{
            let fr=Frame::Subtitle(SubtitleCue::new(id,ep,Some(ms(0)),body,FrameAnnotations::new(Some(ms(1)),Default::default()).unwrap()));
            assert!(f.encode(&fr).is_err());
        }
        assert!(f.budget.used()==0);
    }
    #[test]fn registry_backpressure_reset_budget_and_epoch(){
        let id=StreamId(3);let e=Epoch(0);let budget=MemoryBudget::new(3);
        let cfg=OpenConfig::new(StreamDesc::new(id,e,MediaKind::Subtitle,"subrip",StreamOptions{time_base:Some(ms(1).base()),params:Some(CodecParams::unspecified(MediaKind::Subtitle)),..Default::default()}).unwrap(),Direction::Decode,BackendPolicy::Exact(Provider::NativeRust),1).unwrap();
        let mut cat=CatalogBuilder::new();register(&mut cat,&budget).unwrap();let cat=cat.freeze();
        let Instance::Decode(mut dec)=cat.select(&cfg).unwrap().open().unwrap().instance else{panic!()};
        let pkt=|ep|Packet::new(id,ep,bytes(b"abc"),PacketHeader{pts:Some(ms(-1)),duration:Some(ms(2)),..Default::default()},Default::default()).unwrap();
        assert!(matches!(dec.push(pkt(e)),Ok(PushOutcome::Accepted)));
        let PushOutcome::NeedOutput(wait)=dec.push(pkt(e)).unwrap() else{panic!()};
        let PullOutcome::Item(frame)=dec.pull().unwrap()else{panic!()};assert_eq!(frame.pts(),Some(ms(-1)));
        assert_eq!(dec.push(wait).unwrap_err().error.kind,ErrorKind::ResourceLimit);
        drop(frame);assert_eq!(budget.used(),0);dec.reset(Epoch(1)).unwrap();
        assert!(matches!(dec.push(pkt(Epoch(1))),Ok(PushOutcome::Accepted)));
        dec.finish().unwrap();assert!(matches!(dec.pull(),Ok(PullOutcome::Item(_))));assert!(matches!(dec.pull(),Ok(PullOutcome::Eof)));
    }
    #[test]fn tx3g_config_prefix_clears_and_timebase(){
        let text="雪 & rain".as_bytes();let p=fixture("mov_text",Direction::Encode,5,9,text).unwrap();
        assert_eq!(usize::from(u16::from_be_bytes([p[0],p[1]])),text.len());assert_eq!(&p[2..],text);
        assert_eq!(fixture("mov_text",Direction::Decode,5,9,&p).unwrap(),text);
        assert!(fixture("mov_text",Direction::Decode,5,9,&[0,0]).unwrap().is_empty());
        for v in [vec![0],vec![0,3,1],vec![0,1,b'x',0],vec![0,2,255,254]]{
            assert!(fixture("mov_text",Direction::Decode,0,1,&v).is_err());
        }
        let max=vec![b'x';65535];assert_eq!(fixture("mov_text",Direction::Encode,0,1,&max).unwrap().len(),65537);
        assert!(fixture("mov_text",Direction::Encode,0,1,&vec![b'x';65536]).is_err());
        let mut full=TX3G_DEFAULT.to_vec();full.extend_from_slice(b"\0\0\0\x14btrt");full.extend_from_slice(&[0;12]);
        assert!(tx3g_config(&full));full[47]^=1;assert!(!tx3g_config(&full));assert!(!tx3g_config(&[]));
        let micros=TimeBase::new(1,1_000_000).unwrap();let f=Native{syntax:Syntax::MovText,budget:MemoryBudget::new(2),clock:micros};
        let cue=Frame::Subtitle(SubtitleCue::new(StreamId(0),Epoch(0),Some(Timestamp::new(123,micros)),CueBody::Clear,
            FrameAnnotations::new(Some(Timestamp::new(456,micros)),Default::default()).unwrap()));
        let packet=f.encode(&cue).unwrap();assert_eq!(packet.payload().as_slice(),[0,0]);assert_eq!(packet.duration(),cue.duration());
        assert!(matches!(f.decode(&packet),Ok(Frame::Subtitle(c)) if matches!(c.body(),CueBody::Clear)&&c.pts()==cue.pts()));
    }
}
