//! Byte-preserving framing of an already aligned MPEG-1/2 Audio Layers I/II
//! or MPEG-1/2/2.5 Layer III
//! elementary stream. Not a decoder, file demuxer, sync scanner, CRC verifier,
//! gapless trimmer, or bit-reservoir validator. An ID3 prefix or trailing tag
//! is not skipped. Xing/Info/VBRI/LAME bytes inside a frame are retained.
//! Sample durations are *coded* samples, not decoded/audible length after
//! priming and padding. No assumption that frames are random-access points.
use fm_core::cancellation::CancellationToken;
use fm_core::codec::PullOutcome;
use fm_core::packet::PacketHeader;
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes,
              StreamId, TimeBase, Timestamp};
use crate::parser::Feed;

/// Maximum non-free-format frame size including padding: MPEG-1 Layer II,
/// 384 kb/s at 32 kHz + one byte. Older narrow Layer III API is preserved.
pub const MAX_MPEG_AUDIO_FRAME_BYTES:usize=1729;
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum MpegLayer { I, II, III }

fn invalid(m:&'static str)->MediaError {MediaError::new(ErrorKind::InvalidData,m)}
fn unsupported(m:&'static str)->MediaError {MediaError::new(ErrorKind::Unsupported,m)}
fn state(m:&'static str)->MediaError {MediaError::new(ErrorKind::InvalidState,m)}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum MpegVersion { Mpeg1, Mpeg2, Mpeg25 }

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum ChannelMode { Stereo, JointStereo, DualChannel, Mono }

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct MpegAudioHeader {
    pub version:MpegVersion,
    pub layer:MpegLayer,
    pub bitrate_kbps:u16,
    pub sample_rate:u32,
    pub channel_mode:ChannelMode,
    pub channels:u16,
    pub samples_per_frame:u16,
    pub frame_bytes:usize,
    /// Padding is one slot (four bytes in Layer I; one byte otherwise).
    pub padding:bool,
    /// The frame contains a two-byte protection word. Its value is not verified.
    pub has_crc:bool,
}
impl MpegAudioHeader {
    /// Parse the four-byte header prefix, not its payload. The incremental
    /// parser separately requires the complete declared frame before emission.
    pub fn parse(prefix:&[u8])->Result<Self>{
        Self::parse_layer(prefix,MpegLayer::III)
    }
    /// Explicit layer selection; never silently accepts a different codec.
    pub fn parse_layer(prefix:&[u8],expected:MpegLayer)->Result<Self>{
        let h=prefix.get(..4).ok_or_else(||invalid("truncated MPEG audio header"))?;
        if h[0]!=0xff || h[1]&0xe0!=0xe0 {return Err(invalid("missing aligned MPEG audio sync"));}
        let (version,div)=match (h[1]>>3)&3 {
            3=>(MpegVersion::Mpeg1,1),2=>(MpegVersion::Mpeg2,2),0=>(MpegVersion::Mpeg25,4),
            _=>return Err(invalid("reserved MPEG audio version")),
        };
        let layer=match (h[1]>>1)&3 {
            0=>return Err(invalid("reserved MPEG audio layer")),1=>MpegLayer::III,
            2=>MpegLayer::II,_=>MpegLayer::I,
        };
        if layer!=expected{return Err(unsupported("MPEG audio layer differs from selected parser"));}
        if version==MpegVersion::Mpeg25 && layer!=MpegLayer::III{return Err(unsupported("MPEG-2.5 outside Layer III profile"));}
        let has_crc=h[1]&1==0;
        let index=usize::from(h[2]>>4);
        const V1I:[u16;14]=[32,64,96,128,160,192,224,256,288,320,352,384,416,448];
        const V1II:[u16;14]=[32,48,56,64,80,96,112,128,160,192,224,256,320,384];
        const V1III:[u16;14]=[32,40,48,56,64,80,96,112,128,160,192,224,256,320];
        const LSFI:[u16;14]=[32,48,56,64,80,96,112,128,144,160,176,192,224,256];
        const LSFIIIII:[u16;14]=[8,16,24,32,40,48,56,64,80,96,112,128,144,160];
        let is_v1=version==MpegVersion::Mpeg1;
        let table=match (is_v1,layer){(true,MpegLayer::I)=>V1I,(true,MpegLayer::II)=>V1II,
            (true,MpegLayer::III)=>V1III,(false,MpegLayer::I)=>LSFI,_=>LSFIIIII};
        let bitrate_kbps=match index {
            0=>return Err(unsupported("free-format MPEG audio requires external frame sizing")),
            15=>return Err(invalid("reserved MPEG audio bitrate index")),
            x=>table[x-1],
        };
        let ri=usize::from((h[2]>>2)&3);
        let sample_rate=[44100,48000,32000].get(ri).ok_or_else(||invalid("reserved MPEG audio rate index"))?/div;
        if h[3]&3==2{return Err(invalid("reserved MPEG audio emphasis"));}
        let padding=h[2]&2!=0;
        let channel_mode=match h[3]>>6{0=>ChannelMode::Stereo,1=>ChannelMode::JointStereo,2=>ChannelMode::DualChannel,_=>ChannelMode::Mono};
        let channels=if channel_mode==ChannelMode::Mono{1}else{2};
        if is_v1 && layer==MpegLayer::II && ((channels==2 && matches!(bitrate_kbps,32|48|56|80)) ||
            (channels==1 && bitrate_kbps>=224)){
            return Err(invalid("MPEG-1 Layer II bitrate/channel combination"));
        }
        let samples_per_frame:u16=match layer{MpegLayer::I=>384,MpegLayer::II=>1152,
            MpegLayer::III if is_v1=>1152,MpegLayer::III=>576};
        let bitrate=u32::from(bitrate_kbps)*1000;
        let frame_bytes=if layer==MpegLayer::I {
            // Floor BEFORE multiplying by slot size; padding adds one 4-byte slot.
            ((12*bitrate/sample_rate)+u32::from(padding)) as usize*4
        }else{(u32::from(samples_per_frame/8)*bitrate/sample_rate) as usize+usize::from(padding)};
        let side=if layer==MpegLayer::III{match (is_v1,channels){(true,1)=>17,(true,_)=>32,(false,1)=>9,(false,_)=>17}}else{0};
        if frame_bytes<4+2*usize::from(has_crc)+side || frame_bytes>MAX_MPEG_AUDIO_FRAME_BYTES {
            return Err(invalid("MPEG audio frame does not fit its framing envelope"));
        }
        Ok(Self{version,layer,bitrate_kbps,sample_rate,channel_mode,channels,samples_per_frame,frame_bytes,padding,has_crc})
    }
}
#[derive(Debug)]
pub struct MpegAudioFrame {
    pub header:MpegAudioHeader,
    pub packet:Packet,
    /// Byte offset in the supplied raw elementary stream since new/reset,
    /// not an absolute file offset or decoder seek point.
    pub epoch_byte_offset:u64,
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum State { Open, Draining, Eof, Failed }

pub struct MpegAudioParser {
    stream:StreamId,
    epoch:Epoch,
    anchor:Option<i64>,
    layer:MpegLayer,
    samples:u64,
    bytes:u64,
    format:Option<(MpegVersion,u32,u16)>,
    header:Option<MpegAudioHeader>,
    staging:[u8;MAX_MPEG_AUDIO_FRAME_BYTES],
    len:usize,
    budget:MemoryBudget,
    state:State,
}
impl MpegAudioParser {
    /// Anchor is the coded PTS of the *first* sample, in ticks of the rate
    /// discovered in this epoch. None leaves the PTS/DTS unknown throughout.
    pub fn new(stream:StreamId,epoch:Epoch,anchor_ticks:Option<i64>,budget:MemoryBudget)->Self{
        Self::new_layer(stream,epoch,anchor_ticks,budget,MpegLayer::III)
    }
    pub fn new_layer(stream:StreamId,epoch:Epoch,anchor_ticks:Option<i64>,budget:MemoryBudget,layer:MpegLayer)->Self{
        Self{stream,epoch,anchor:anchor_ticks,layer,samples:0,bytes:0,format:None,header:None,
            staging:[0;MAX_MPEG_AUDIO_FRAME_BYTES],len:0,budget,state:State::Open}
    }
    fn ready(&self)->bool{self.header.is_some_and(|h|self.len==h.frame_bytes)}
    fn fail<T>(&mut self,error:MediaError)->Result<T>{self.state=State::Failed;Err(error)}

    /// At most one packet is retained. Feed returns the exact consumed prefix;
    /// after a ready packet, the caller retains any unconsumed suffix. Invalid
    /// framing fails the epoch *without consuming bytes from the failing call*.
    /// No implicit search for the next sync word inside payload/metadata.
    pub fn feed(&mut self,input:&[u8],token:&CancellationToken)->Result<Feed>{
        token.check()?;
        if self.state!=State::Open{return Err(state("MPEG audio ingress is sealed"));}
        if self.ready(){return Ok(Feed{consumed:0,packet_ready:true});}
        if self.header.is_none() {
            if input.len()<4-self.len {
                let end=self.len+input.len();self.staging[self.len..end].copy_from_slice(input);self.len=end;
                return Ok(Feed{consumed:input.len(),packet_ready:false});
            }
            let mut prefix=[0;4];prefix[..self.len].copy_from_slice(&self.staging[..self.len]);
            prefix[self.len..].copy_from_slice(&input[..4-self.len]);
            let h=match MpegAudioHeader::parse_layer(&prefix,self.layer){Ok(h)=>h,Err(e)=>return self.fail(e)};
            let format=(h.version,h.sample_rate,h.channels);
            if self.format.is_some_and(|saved|saved!=format){
                return self.fail(unsupported("MPEG audio version/rate/channel change requires a new epoch"));
            }
            if h.frame_bytes>self.budget.limit(){return self.fail(MediaError::new(ErrorKind::ResourceLimit,"MPEG audio packet exceeds budget limit"));}
            self.format=Some(format);self.header=Some(h);
        }
        let capacity=self.header.ok_or_else(||state("MPEG audio staging lacks header"))?.frame_bytes;
        let n=input.len().min(capacity-self.len);
        self.staging[self.len..self.len+n].copy_from_slice(&input[..n]);self.len+=n;
        Ok(Feed{consumed:n,packet_ready:self.len==capacity})
    }
    /// Quota pressure from outstanding packets and cancellation do not consume
    /// a ready packet. Only successful output advances byte and sample clocks.
    pub fn pull(&mut self,token:&CancellationToken)->Result<PullOutcome<MpegAudioFrame>>{
        token.check()?;
        match self.state{
            State::Failed=>return Err(state("MPEG audio epoch failed")),
            State::Eof=>return Ok(PullOutcome::Eof),
            State::Draining if self.len==0=>{self.state=State::Eof;return Ok(PullOutcome::Eof);}
            _=>(),
        }
        if !self.ready(){return Ok(PullOutcome::NeedInput);}
        let h=self.header.ok_or_else(||state("missing MPEG audio header"))?;
        let Some(next_samples)=self.samples.checked_add(u64::from(h.samples_per_frame)) else {
            return self.fail(MediaError::new(ErrorKind::Overflow,"MPEG audio sample count overflow"));
        };
        let Some(next_bytes)=self.bytes.checked_add(h.frame_bytes as u64) else {
            return self.fail(MediaError::new(ErrorKind::Overflow,"MPEG audio byte count overflow"));
        };
        let base=TimeBase::new(1,h.sample_rate)?;
        let pts=if let Some(origin)=self.anchor{
            let end=i128::from(origin)+i128::from(next_samples);
            if end>i128::from(i64::MAX){return self.fail(MediaError::new(ErrorKind::Overflow,"MPEG audio PTS overflow"));}
            Some(Timestamp::new((i128::from(origin)+i128::from(self.samples)) as i64,base))
        }else{None};
        let payload=SharedBytes::copy_from_slice(&self.budget,&self.staging[..self.len])?;
        let packet=Packet::new(self.stream,self.epoch,payload,PacketHeader{
            pts,dts:pts,duration:Some(Timestamp::new(i64::from(h.samples_per_frame),base)),
            ..Default::default()
        },Default::default())?;
        let frame=MpegAudioFrame{header:h,packet,epoch_byte_offset:self.bytes};
        self.samples=next_samples;self.bytes=next_bytes;self.len=0;self.header=None;
        Ok(PullOutcome::Item(frame))
    }
    pub fn finish(&mut self,token:&CancellationToken)->Result<()>{
        token.check()?;
        if self.state!=State::Open{return Err(state("MPEG audio ingress already sealed"));}
        if self.len!=0 && !self.ready(){return self.fail(invalid("truncated MPEG audio header or frame at EOF"));}
        self.state=State::Draining;Ok(())
    }
    /// Discard the partial/ready packet, change the stream epoch, reset the
    /// byte origin and let the next valid header establish a new sample clock.
    pub fn reset(&mut self,epoch:Epoch,anchor_ticks:Option<i64>)->Result<usize>{
        if epoch<=self.epoch{return Err(state("MPEG audio reset needs a newer epoch"));}
        let discarded=self.len;
        self.epoch=epoch;self.anchor=anchor_ticks;self.samples=0;self.bytes=0;
        self.format=None;self.header=None;self.len=0;self.state=State::Open;
        Ok(discarded)
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    use fm_core::cancellation::CancellationSource;
    fn token()->CancellationToken {CancellationSource::new(None).token()}
    fn parser(origin:Option<i64>,budget:usize)->MpegAudioParser{
        MpegAudioParser::new(StreamId(3),Epoch(4),origin,MemoryBudget::new(budget))
    }
    fn frame(header:[u8;4],fill:u8)->Vec<u8>{
        let mut v=vec![fill;MpegAudioHeader::parse(&header).unwrap().frame_bytes];
        v[..4].copy_from_slice(&header);v
    }
    fn take(p:&mut MpegAudioParser,t:&CancellationToken)->MpegAudioFrame{
        let PullOutcome::Item(f)=p.pull(t).unwrap() else {panic!("expected complete MP3 frame")};f
    }
    #[test]fn headers_cover_all_versions_padding_modes_and_crc_presence(){
        let one=MpegAudioHeader::parse(&[0xff,0xfb,0x90,0x44]).unwrap();
        assert_eq!((one.version,one.bitrate_kbps,one.sample_rate,one.channels,one.samples_per_frame,one.frame_bytes),
            (MpegVersion::Mpeg1,128,44100,2,1152,417));
        let two=MpegAudioHeader::parse(&[0xff,0xf2,0x46,0xc0]).unwrap();
        assert_eq!((two.version,two.bitrate_kbps,two.sample_rate,two.channels,two.samples_per_frame,two.frame_bytes),
            (MpegVersion::Mpeg2,32,24000,1,576,97));assert!(two.has_crc && two.padding);
        let low=MpegAudioHeader::parse(&[0xff,0xe3,0xea,0x80]).unwrap();
        assert_eq!((low.version,low.bitrate_kbps,low.sample_rate,low.channel_mode,low.frame_bytes),
            (MpegVersion::Mpeg25,160,8000,ChannelMode::DualChannel,1441));
        for v in [0u8,2,3]{for br in 1..=14{for rate in 0..3{for mode in 0..4{for crc_bit in 0..2{for pad in 0..2{
            let h=MpegAudioHeader::parse(&[255,0xe2|(v<<3)|crc_bit,(br<<4)|(rate<<2)|(pad<<1),mode<<6]).unwrap();
            let bits=u64::from(h.samples_per_frame)*u64::from(h.bitrate_kbps)*1000;
            assert_eq!(h.frame_bytes as u64,bits/(8*u64::from(h.sample_rate))+u64::from(pad));
            assert_eq!(h.has_crc,crc_bit==0);assert!(h.frame_bytes<=MAX_MPEG_AUDIO_FRAME_BYTES);
        }}}}}}
    }
    #[test]fn reserved_freeformat_and_non_es_inputs_are_explicit_errors(){
        let base=[0xff,0xfb,0x90,0];
        for i in 0..4{assert!(MpegAudioHeader::parse(&base[..i]).is_err());}
        for (i,x,kind) in [(0,0xfe,ErrorKind::InvalidData),(1,0x7b,ErrorKind::InvalidData),
            (1,0xeb,ErrorKind::InvalidData),(1,0xf9,ErrorKind::InvalidData),(1,0xfd,ErrorKind::Unsupported),
            (2,0,ErrorKind::Unsupported),(2,0xf0,ErrorKind::InvalidData),(2,0x9c,ErrorKind::InvalidData),
            (3,2,ErrorKind::InvalidData)] {
            let mut h=base;h[i]=x;assert_eq!(MpegAudioHeader::parse(&h).unwrap_err().kind,kind);
        }
        let mut p=parser(None,4096);let t=token();
        assert!(p.feed(b"ID3\x04\x00",&t).is_err());assert!(p.feed(&base,&t).is_err());
    }
    #[test]fn arbitrary_chunks_and_vbr_preserve_exact_payloads_positions_and_sample_times(){
        let t=token();
        let data=[frame([0xff,0xfb,0x90,0x40],0xff),frame([0xff,0xfa,0x52,0],0x11),
                  frame([0xff,0xfb,0xb0,0x80],0x55)];
        let bytes=data.concat();
        for step in [1,2,3,4,5,17,100,417,1000,4096]{
            let mut p=parser(Some(-8),4096);let mut outs=Vec::new();
            for chunk in bytes.chunks(step){
                let mut x=chunk;
                while !x.is_empty(){
                    let fed=p.feed(x,&t).unwrap();assert!(fed.consumed>0);x=&x[fed.consumed..];
                    if fed.packet_ready {outs.push(take(&mut p,&t));}
                }
            }
            p.finish(&t).unwrap();assert!(matches!(p.pull(&t).unwrap(),PullOutcome::Eof));
            assert_eq!(outs.len(),3);
            let mut offset=0;
            for (i,(f,expected)) in outs.iter().zip(&data).enumerate(){
                assert_eq!(f.packet.payload().as_slice(),expected);assert_eq!(f.epoch_byte_offset,offset);
                assert_eq!(f.packet.pts().unwrap().ticks(),-8+1152*i as i64);
                assert_eq!(f.packet.duration().unwrap().ticks(),1152);
                assert_eq!(f.packet.pts(),f.packet.dts());assert!(!f.packet.flags().key);
                offset+=expected.len() as u64;
            }
        }
    }
    #[test]fn eof_reset_format_change_and_corrupt_prefix_fail_closed(){
        let t=token();let x=frame([0xff,0xfb,0x90,0],0);
        let y=frame([0xff,0xe3,0x48,0xc0],0xc1);
        for n in [1,2,3,4,6,200,x.len()-1] {
            let mut p=parser(None,4096);assert_eq!(p.feed(&x[..n],&t).unwrap().consumed,n);assert!(p.finish(&t).is_err());
            assert!(p.pull(&t).is_err());assert_eq!(p.reset(Epoch(5),None).unwrap(),n);
        }
        let mut p=parser(None,4096);
        assert!(p.feed(&x,&t).unwrap().packet_ready);let first=take(&mut p,&t);
        assert!(first.packet.pts().is_none());assert!(first.packet.dts().is_none());
        assert_eq!(p.feed(&y[..2],&t).unwrap().consumed,2);
        assert_eq!(p.feed(&y[2..],&t).unwrap_err().kind,ErrorKind::Unsupported);
        assert_eq!(p.reset(Epoch(4),Some(8)).unwrap_err().kind,ErrorKind::InvalidState);
        assert_eq!(p.reset(Epoch(5),Some(8)).unwrap(),2);assert!(p.feed(&y,&t).unwrap().packet_ready);p.finish(&t).unwrap();
        let next=take(&mut p,&t);assert_eq!(next.epoch_byte_offset,0);assert_eq!(next.packet.epoch(),Epoch(5));
        assert_eq!(next.packet.pts().unwrap(),Timestamp::new(8,TimeBase::new(1,8000).unwrap()));
        assert!(matches!(p.pull(&t).unwrap(),PullOutcome::Eof));
        assert!(matches!(p.pull(&t).unwrap(),PullOutcome::Eof));
    }
    #[test]fn backpressure_cancellation_budget_retry_and_timeline_overflow(){
        let t=token();let x=frame([255,0xfb,0x90,0],0x33);let len=x.len();
        let mut p=parser(Some(0),len);
        assert!(p.feed(&x,&t).unwrap().packet_ready);let held=take(&mut p,&t);assert!(p.feed(&x,&t).unwrap().packet_ready);
        let blocked=p.feed(&x,&t).unwrap();assert_eq!((blocked.consumed,blocked.packet_ready),(0,true));
        assert_eq!(p.pull(&t).unwrap_err().kind,ErrorKind::ResourceLimit);
        let src=CancellationSource::new(None);src.cancel();assert_eq!(p.pull(&src.token()).unwrap_err().kind,ErrorKind::Cancelled);
        drop(held);let next=take(&mut p,&t);assert_eq!(next.epoch_byte_offset,len as u64);
        assert_eq!(next.packet.pts().unwrap().ticks(),1152);drop(next);
        let mut p=parser(Some(i64::MAX-100),len);assert!(p.feed(&x,&t).unwrap().packet_ready);
        assert_eq!(p.pull(&t).unwrap_err().kind,ErrorKind::Overflow);assert!(p.finish(&t).is_err());
        let mut small=parser(None,len-1);assert_eq!(small.feed(&x,&t).unwrap_err().kind,ErrorKind::ResourceLimit);
    }
    #[test]fn layer_i_and_ii_slot_math_and_profile_separation(){
        let one=MpegAudioHeader::parse_layer(&[0xff,0xff,0xe2,0],MpegLayer::I).unwrap();
        assert_eq!((one.samples_per_frame,one.frame_bytes),(384,488));
        let two=MpegAudioHeader::parse_layer(&[0xff,0xfd,0xea,0],MpegLayer::II).unwrap();
        assert_eq!((two.samples_per_frame,two.frame_bytes),(1152,1729));
        let lsf=MpegAudioHeader::parse_layer(&[0xff,0xf5,0xe8,0xc0],MpegLayer::II).unwrap();
        assert_eq!((lsf.samples_per_frame,lsf.frame_bytes),(1152,1440));
        assert!(MpegAudioHeader::parse(&[0xff,0xfd,0xea,0]).is_err());
        assert!(MpegAudioHeader::parse_layer(&[0xff,0xfd,0x10,0],MpegLayer::II).is_err());
        assert!(MpegAudioHeader::parse_layer(&[0xff,0xfd,0xe8,0xc0],MpegLayer::II).is_err());
        assert!(MpegAudioHeader::parse_layer(&[0xff,0xe5,0x80,0],MpegLayer::II).is_err());
    }
    #[test]fn explicit_layer_parser_frames_and_preserves_ticks(){
        let t=token();
        for (layer,h) in [(MpegLayer::I,[0xff,0xff,0xe2,0]),(MpegLayer::II,[0xff,0xfd,0xea,0])]{
            let hd=MpegAudioHeader::parse_layer(&h,layer).unwrap();
            let mut raw=vec![0x33;hd.frame_bytes];raw[..4].copy_from_slice(&h);
            let mut p=MpegAudioParser::new_layer(StreamId(8),Epoch(1),Some(-31),MemoryBudget::new(4096),layer);
            for k in 0..3{
                for chunk in raw.chunks(13){
                    assert_eq!(p.feed(chunk,&t).unwrap().consumed,chunk.len());
                }
                let f=take(&mut p,&t);
                assert_eq!(f.packet.payload().as_slice(),raw);
                assert_eq!(f.header.layer,layer);
                assert_eq!(f.epoch_byte_offset,(k*raw.len()) as u64);
                assert_eq!(f.packet.pts().unwrap().ticks(),-31+(k as i64)*i64::from(hd.samples_per_frame));
                assert_eq!(f.packet.duration().unwrap().ticks(),i64::from(hd.samples_per_frame));
            }
            p.finish(&t).unwrap();assert!(matches!(p.pull(&t).unwrap(),PullOutcome::Eof));
        }
    }

}
