//! MPEG-4 AAC LC, complete raw access units with a compact AudioSpecificConfig.
//! Each AU yields 1024 coded samples (not gapless audible duration). Transport,
//! trimming, explicit HE-AAC, PCE, 960-sample frames and configuration changes
//! are not provided. This uses the Rust Symphonia codec, not libavcodec.
use fm_core::codec::{PullOutcome, SubmitStatus};
use fm_core::frame::{AudioDesc, AudioFrame, ChannelLayout, FrameAnnotations, PcmLayout};
use fm_core::layout::{SampleId, SamplePacking};
use fm_core::params::MediaParams;
use fm_core::provider::{CatalogBuilder, DecodeFactory, Direction, Factory, OpenConfig, Support};
use fm_core::registry::{Availability, Capability, MediaKind, Operation, Provider};
use fm_core::session::{CodecBackend, DecodeBackend};
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, TimeBase, Timestamp};
use symphonia_codec_aac::AacDecoder;
use symphonia_core::audio::{AudioBufferRef, Signal};
use symphonia_core::codecs::{CodecParameters, Decoder, DecoderOptions, CODEC_TYPE_AAC};
use symphonia_core::formats::Packet as SymPacket;

const N:usize=1024;
fn bad(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,m)}
fn unsupported(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
#[derive(Clone, Copy)]
struct Config { asc:[u8;2], rate:u32, channels:u16, pns:bool }
impl Config {
    fn parse(bytes:&[u8])->Option<Self>{
        // The only admitted trailing form is syncExtensionType=0x2b7,
        // extensionAudioObjectType=5, sbrPresentFlag=0 and zero alignment.
        // Never strip arbitrary extensions: they may change the output clock.
        let asc=match bytes {
            [hi,lo] | [hi,lo,0x56,0xe5,0x00] => [*hi,*lo],
            _=>return None,
        };
        let bits=u16::from_be_bytes(asc);
        let channels=match (bits>>3)&15{12=>8,ch@ (1|2|3|4|5|6)=>ch,_=>return None};
        if bits>>11!=2 || bits&7!=0 || !matches!(channels,1|2|3|4|5|6|8){return None}
        let rate=*[96000,88200,64000,48000,44100,32000,24000,22050,16000,12000,11025,8000,7350].get(((bits>>7)&15) as usize)?;
        Some(Self{asc,rate,channels,pns:false})
    }
    fn coding(self)->fm_core::params::CodingHints{
        use fm_core::params::ProfileId;
        let name=match self.channels{3=>"3.0-no-pns",4=>"4.0-no-pns",8=>"7.1-no-pns",5=>"5.0-back-no-pns",6=>"5.1-back-no-pns",_=>return Default::default()};
        fm_core::params::CodingHints{profile:Some(ProfileId::Named(if self.pns{name.replace("no-pns","pns")}else{name.into()})),..Default::default()}
    }
    fn layout(self)->ChannelLayout{use fm_core::frame::Speaker::*;match self.channels{
        1=>ChannelLayout::Mono,2=>ChannelLayout::Stereo,
        3=>ChannelLayout::ordered(&[FrontLeft,FrontRight,FrontCenter]).unwrap(),
        4=>ChannelLayout::ordered(&[FrontLeft,FrontRight,FrontCenter,BackCenter]).unwrap(),
        8=>ChannelLayout::ordered(&[FrontLeft,FrontRight,FrontCenter,LowFrequency,BackLeft,BackRight,SideLeft,SideRight]).unwrap(),
        5=>ChannelLayout::ordered(&[FrontLeft,FrontRight,FrontCenter,BackLeft,BackRight]).unwrap(),
        6=>ChannelLayout::ordered(&[FrontLeft,FrontRight,FrontCenter,LowFrequency,BackLeft,BackRight]).unwrap(),_=>unreachable!()}}
    fn probe(cfg:&OpenConfig)->Option<Self>{
        let s=cfg.stream();
        if cfg.direction()!=Direction::Decode || cfg.threads()!=1 || cfg.options().is_some() ||
           s.kind()!=MediaKind::Audio || s.codec_name()!="aac" || s.codec_tag().is_some() ||
           !s.metadata().is_empty() || !s.side_data().is_empty(){return None}
        let mut c=Self::parse(s.extradata()?.as_slice())?;
        let p=s.params()?;let MediaParams::Audio(a)=&p.media else{return None};
        if c.channels>2 && c.rate>=11025 && p.coding!=c.coding(){c.pns=true;}
        if p.coding!=c.coding() || a.sample_rate_hz!=Some(c.rate) || a.channels!=Some(c.channels) ||
           a.sample_id.is_some_and(|s|s!=SampleId::F32Le) || a.packing.is_some_and(|s|s!=SamplePacking::Interleaved) ||
           s.time_base()!=Some(TimeBase::new(1,c.rate).ok()?){return None}Some(c)
    }
    fn decoder(self)->Result<AacDecoder>{
        let mut p=CodecParameters::new();
        p.for_codec(CODEC_TYPE_AAC).with_extra_data(Box::new(self.asc));
        let mut d=AacDecoder::try_new(&p,&DecoderOptions::default()).map_err(|_|unsupported("AAC-LC decoder rejected configuration"))?;
        if self.pns{d.enable_surround_pns().map_err(|_|unsupported("AAC-LC PNS decoder profile"))?;}
        Ok(d)
    }
}
struct Session { c:Config, decoder:AacDecoder, out:Option<Frame>, end:bool, failed:bool, next:Option<i64>, budget:MemoryBudget }
impl Session {
    fn decode(&mut self,p:&Packet)->Result<Frame>{
        let c=self.c;let base=TimeBase::new(1,c.rate)?;
        let d=Timestamp::new(N as i64,base);
        if p.pts().is_some_and(|v|v.base()!=base)||p.dts().is_some()&&p.dts()!=p.pts()||
           p.duration().is_some_and(|v|v!=d){return Err(bad("AAC-LC packet sample clock mismatch"))}
        if p.flags().corrupt||p.flags().discard||!p.metadata().is_empty()||!p.side_data().is_empty(){
            return Err(unsupported("AAC-LC does not consume marked, trimmed or annotated packets"))
        }
        let bytes=p.payload().as_slice();let ch=usize::from(c.channels);
        if bytes.is_empty()||bytes.len()>768*ch{return Err(bad("AAC-LC raw access unit exceeds profile extent"))}
        if bytes.starts_with(&[0xff,0xf1])||bytes.starts_with(&[0xff,0xf9]){
            return Err(unsupported("AAC-LC requires raw data, not ADTS"))
        }
        let extent=N*ch*4;
        if extent>self.budget.limit().saturating_sub(self.budget.used()){
            return Err(MediaError::new(ErrorKind::ResourceLimit,"AAC-LC PCM budget"))
        }
        let input=SymPacket::new_from_slice(0,0,N as u64,bytes);
        if c.channels>2{self.failed=true;}
        let decoded=self.decoder.decode(&input).map_err(|e|match e {
            symphonia_core::errors::Error::Unsupported(reason)=>unsupported(reason),
            _=>bad("AAC-LC invalid coded access unit"),
        })?;
        let AudioBufferRef::F32(pcm)=decoded else{return Err(unsupported("AAC-LC backend format"))};
        if pcm.frames()!=N||pcm.spec().rate!=c.rate||pcm.spec().channels.count()!=ch{return Err(bad("AAC-LC backend format mismatch"))}
        let mut buf=Vec::with_capacity(extent);
        for i in 0..N{for lane in 0..ch{
            let sample=pcm.chan(lane)[i];
            if !sample.is_finite(){return Err(bad("non-finite AAC-LC sample"))}buf.extend_from_slice(&sample.to_le_bytes());
        }}
        let desc=AudioDesc{rate:c.rate,channels:c.layout(),samples_per_channel:N,packing:PcmLayout::Interleaved};
        let frame=Frame::Audio(AudioFrame::with_typed_annotations(p.stream(),p.epoch(),p.pts(),desc,SampleId::F32Le,
            SharedBytes::copy_from_slice(&self.budget,&buf)?,FrameAnnotations::new(Some(d),Default::default())?)?);self.failed=false;Ok(frame)
    }
}
impl CodecBackend<Packet,Frame> for Session{
    fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
        if self.end||self.failed{return Err(MediaError::new(ErrorKind::InvalidState,"AAC-LC decoder drained or failed; reset required"))}
        if self.out.is_some(){return Ok(SubmitStatus::NeedOutput)}
        let pts=p.pts().map(|t|t.ticks());
        if self.next.zip(pts).is_some_and(|(expected,actual)|expected!=actual){
            return Err(bad("AAC-LC timestamp discontinuity requires epoch reset"))
        }
        // Keep checking a known anchor across untimestamped AUs, without
        // fabricating an output PTS for those packets.
        let next=pts.or(self.next).map(|t|t.checked_add(N as i64).ok_or_else(||
            MediaError::new(ErrorKind::Overflow,"AAC-LC sample clock overflow"))).transpose()?;
        self.out=Some(self.decode(p)?);self.next=next;Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self)->Result<PullOutcome<Frame>>{if self.failed{return Err(bad("AAC-LC failed; reset required"))}Ok(match self.out.take(){Some(f)=>PullOutcome::Item(f),None if self.end=>PullOutcome::Eof,None=>PullOutcome::NeedInput})}
    fn finish(&mut self)->Result<()>{if self.failed{return Err(bad("AAC-LC failed; reset required"))}self.end=true;Ok(())}
    fn discard(&mut self,_:Epoch)->Result<()>{self.decoder=self.c.decoder()?;self.out=None;self.next=None;self.end=false;self.failed=false;Ok(())}
}
struct Native(MemoryBudget);
impl DecodeFactory for Native{
    fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if Config::probe(c).is_some(){Support::Supported}else{Support::Unsupported})}
    fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{
        let c=Config::probe(c).ok_or_else(||unsupported("unsupported AAC-LC configuration"))?;
        Ok(Box::new(Session{decoder:c.decoder()?,c,out:None,end:false,failed:false,next:None,budget:self.0.clone()}))
    }
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
    b.register(Capability::new("rust.symphonia.aac.decode".into(),"aac".into(),vec![],MediaKind::Audio,Operation::Decode,
        Provider::NativeRust,"0.5.5".into(),0,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(Native(budget.clone()))))?;
    Ok(())
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn asc_profile(){
        for (b,hz,ch) in [([0x12,0x10],44100,2),([0x11,0x88],48000,1)]{
            let c=Config::parse(&b).unwrap();assert_eq!((c.rate,c.channels),(hz,ch));assert!(c.decoder().is_ok());
        }
        for b in [[0x2a,0x10],[0x12,0x14],[0x12,0x00],[0x17,0x90],[0x12,0x38]]{assert!(Config::parse(&b).is_none())}
    }

    #[test]fn indexed_surround_rate_configs(){
        for idx in 0u16..13 {for cfg in [3u16,4,5,6,12] {
            let b=((2u16<<11)|(idx<<7)|(cfg<<3)).to_be_bytes();
            let c=Config::parse(&b).unwrap();
            assert_eq!(usize::from(c.channels),if cfg==12{8}else{usize::from(cfg)});
            assert!(c.decoder().is_ok());
            if c.rate>=11025{let pns=Config{pns:true,..c};assert_ne!(pns.coding(),c.coding());assert!(pns.decoder().is_ok());}
            let mut extended=b.to_vec();extended.extend_from_slice(&[0x56,0xe5,0x00]);
            assert_eq!(Config::parse(&extended).unwrap().asc,b);
            for tail in [&[0x56,0xe5][..], &[0x56,0xe5,0x80], &[0x56,0xe5,0x01], &[0x56,0xe5,0,0]] {
                let mut invalid=b.to_vec();invalid.extend_from_slice(tail);assert!(Config::parse(&invalid).is_none());
            }
        }}
        for idx in 13u16..=15 {assert!(Config::parse(&((2u16<<11)|(idx<<7)|(6<<3)).to_be_bytes()).is_none());}
    }
    fn session()->Session{
        let c=Config::parse(&[0x12,0x10]).unwrap();
        Session{decoder:c.decoder().unwrap(),c,out:None,end:false,failed:false,next:None,budget:MemoryBudget::new(65536)}
    }
    fn pkt(bytes:&[u8],i:usize)->Packet{
        use fm_core::{StreamId,packet::PacketHeader};
        let base=TimeBase::new(1,44100).unwrap();let pts=Some(Timestamp::new((i*N) as i64-1024,base));
        Packet::new(StreamId(3),Epoch(1),SharedBytes::copy_from_slice(&MemoryBudget::new(bytes.len()),bytes).unwrap(),
            PacketHeader{pts,dts:pts,duration:Some(Timestamp::new(N as i64,base)),..Default::default()},Default::default()).unwrap()
    }
    #[test]fn reject_empty_au_missing_element_and_unhandled_extension(){
        for b in [&[0xe0][..],&[0xc3,0xa0,0x38],&[0xff,0xf1],&[0x80],&[0x00]]{
            assert!(session().submit(&pkt(b,0)).is_err())
        }
    }

    /// Real 48k mono fixture: 2048 signed-16 PCM samples of 523 Hz sine
    /// (trunc(18000*sin(2*pi*523*i/48000))), reference FFmpeg 9.1 AAC at
    /// 64 kb/s, ADTS headers removed. PCM checkpoints are reference F32LE.
    #[test]fn mono_lc_three_stateful_reference_frames(){
        let c=Config::parse(&[0x11,0x88]).unwrap();
        let mut session=Session{decoder:c.decoder().unwrap(),c,out:None,end:false,failed:false,next:None,budget:MemoryBudget::new(65536)};
        let base=TimeBase::new(1,48000).unwrap();let d=Timestamp::new(N as i64, base);
        let rows:&[(&str,[u32;7])]=&[
            ("de02004c61766336332e32342e3130300002b8a933d222974dfcb5d6a751ae3725ae2d12e46d222033e3863dd36e4b767f5e9bf4dfc2f91b09ab9ab99d9d9da4676c26c26060606060606060606060606440c0c6c181819122446cd830303224488d9b366d122452ca6cdcb2cb2cb2cb2cb2cb2cb2cb2cb2cb2cb2cb2cb2cb2cb2cb2cb2cb2cb2cb2cb2cb0856b51001082a10856b5210010856b5210010856b52102a1c", [0x37a00f0b, 0x37f013d6, 0x38cbfcef, 0x39c5a068, 0x39ea2168, 0x3c4f03ab, 0xbccbcb08]),
            ("01488ddecb14626cc14429afaeb59fd7cf5a80f5eba3cbc043ec8a5e7728711d4933b130304e530304bcc0c12104d09a882a1768d7d0c861b10b2d5983fc5ee69578cf55a1af2a606bb67f3020e0", [0xbc8d69cd, 0x3edf1ad6, 0xbe720744, 0x3f0d6bc8, 0xbe84fe0a, 0xbe9cd7e5, 0x3ee0ecc2]),
            ("014899decb1341ccc3e5e786e69dddc9ca052e937be9241e829bc7b17c8fd29fd4bdad61f101c89fd940ffe5fb481fdd7ed207d17d540fff4a3ffd2fffa503ffd2fffa503ffd2fffa503ffd2fffa5fff4a00e8bd17a2803a2f45e8a00e8bd17a2f45000e", [0x3eeb76da, 0x3ef28520, 0xbf0a42ee, 0x3e6b514e, 0xbf0c9252, 0x3e6bb184, 0x3ef77976]),
        ];
        for (i,(hex,values)) in rows.iter().enumerate(){
            let bytes=(0..hex.len()).step_by(2).map(|p|u8::from_str_radix(&hex[p..p+2],16).unwrap()).collect::<Vec<_>>();
            let packet=Packet::new(fm_core::StreamId(2),Epoch(5),SharedBytes::copy_from_slice(&MemoryBudget::new(bytes.len()),&bytes).unwrap(),
                fm_core::packet::PacketHeader{pts:Some(Timestamp::new((i*N) as i64,base)),duration:Some(d),..Default::default()},Default::default()).unwrap();
            assert!(matches!(session.submit(&packet).unwrap(),SubmitStatus::Accepted));
            assert!(matches!(session.submit(&packet).unwrap(),SubmitStatus::NeedOutput));
            let PullOutcome::Item(Frame::Audio(a))=session.receive().unwrap() else{panic!("missing mono output")};
            assert_eq!(a.desc().channels,ChannelLayout::Mono);assert_eq!(a.bytes().len(),4096);
            if i==0{
                // Replaying the same timestamp without reset crosses an
                // epoch boundary while retaining the previous AU's overlap.
                assert!(session.submit(&packet).is_err());
                session.discard(Epoch(6)).unwrap();
                assert!(matches!(session.submit(&packet).unwrap(),SubmitStatus::Accepted));
                let PullOutcome::Item(Frame::Audio(again))=session.receive().unwrap() else{panic!("reset lost output")};
                assert_eq!(a.bytes(),again.bytes());
                let mut trailing=bytes;trailing.push(0);
                let mut dec=c.decoder().unwrap();
                assert!(dec.decode(&SymPacket::new_from_slice(0,0,N as u64,&trailing)).is_err());
            }
            for (k,v) in [0,15,53,117,512,1001,1023].into_iter().zip(values){
                let got=f32::from_le_bytes(a.bytes()[4*k..4*k+4].try_into().unwrap());
                assert!((got-f32::from_bits(*v)).abs()<0.0001);
            }
        }
        session.finish().unwrap();
        assert!(matches!(session.receive().unwrap(),PullOutcome::Eof));
    }
}
