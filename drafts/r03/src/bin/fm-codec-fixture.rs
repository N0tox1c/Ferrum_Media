#![forbid(unsafe_code)]
//! Qualification fixture driver, not a released encoder/decoder CLI.
//! One bounded block per invocation, no filesystem/network discovery.
use fm_core::{Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes,
    StreamDesc,StreamId,TimeBase,Timestamp};
use fm_core::codec::{Decoder,Encoder,PullOutcome,PushOutcome,PushResult};
use fm_core::frame::{AudioDesc,AudioFrame,ChannelLayout,FrameAnnotations,PcmLayout};
use fm_core::layout::{SampleId,SamplePacking};
use fm_core::packet::PacketHeader;
use fm_core::params::{AudioParams,CodecParams,MediaParams};
use fm_core::provider::{BackendPolicy,Direction,Instance,OpenConfig};
use fm_core::registry::{MediaKind,Provider};
use fm_core::stream::StreamOptions;
use fm_r03_draft::{catalog, MAX_PACKET_BYTES};
use std::io::{self,Read,Write};

fn invalid(m:&'static str)->MediaError { MediaError::new(ErrorKind::InvalidData,m) }
fn unsupported(m:&'static str)->MediaError { MediaError::new(ErrorKind::Unsupported,m) }
fn state(m:&'static str)->MediaError { MediaError::new(ErrorKind::InvalidState,m) }
fn accepted<T>(outcome:PushResult<T>)->Result<()> {
    match outcome {Ok(PushOutcome::Accepted)=>Ok(()),Ok(PushOutcome::NeedOutput(_))=>Err(state("unexpected fixture backpressure")),Err(e)=>Err(e.error)}
}
fn format(codec:&str)->Result<(SampleId,usize)> {
    Ok(match codec {
        "pcm_u8"|"pcm_sga"|"pcm_s8"|"pcm_s8_planar"=>(SampleId::U8,1),
        "pcm_s16le"|"pcm_vidc"|"pcm_s24daud"|"pcm_s16le_planar"|"pcm_s16be_planar"|"pcm_u16le"|"pcm_u16be"=>(SampleId::S16Le,2),"pcm_s16be"=>(SampleId::S16Be,2),
        "pcm_s24le"|"pcm_s24le_planar"|"pcm_s24be"|"pcm_u24le"|"pcm_u24be"=>(SampleId::S24Le,3),"pcm_s32le"|"pcm_lxf"|"pcm_s32le_planar"|"pcm_s32be"|"pcm_u32le"|"pcm_u32be"=>(SampleId::S32Le,4),
        "pcm_f32le"|"pcm_f32be"|"pcm_f16le"|"pcm_f24le"=>(SampleId::F32Le,4),"pcm_f64le"|"pcm_f64be"=>(SampleId::F64Le,8),"pcm_s64le"|"pcm_s64be"=>(SampleId::S64Le,8),
        "adpcm_argo"=>(SampleId::S16Le,2),
        "pcm_mulaw"|"pcm_alaw"|"adpcm_ima_wav"|"adpcm_swf"|"adpcm_ima_amv"|"adpcm_ima_alp"|"adpcm_ima_ws"|"adpcm_ima_apm"|"adpcm_ima_smjpeg"|"adpcm_ima_iss"|"adpcm_4xm"|"adpcm_ima_acorn"|"adpcm_ima_ea_eacs"|"adpcm_ima_ea_sead"|"adpcm_ima_oki"|"adpcm_ima_ssi"|"adpcm_ima_apc"|"adpcm_ct"|"adpcm_thp"|"adpcm_thp_le"|"adpcm_ima_dk3"|"adpcm_ima_dk4"|"adpcm_yamaha"|"adpcm_adx"|"adpcm_ms"|"flac"|"tta"|"adpcm_ima_qt"|"alac"=>(SampleId::S16Le,2),
        _=>return Err(unsupported("fixture codec not registered in this wave"))
    })
}
fn layout(channels:u16)->Result<ChannelLayout>{
    match channels{1=>Ok(ChannelLayout::Mono),2=>Ok(ChannelLayout::Stereo),_=>Err(unsupported("fixture requires mono/stereo"))}
}
fn stream(codec:&str,rate:u32,channels:u16,sample_id:SampleId)->Result<StreamDesc>{
    if codec=="flac"{fm_r03_draft::flac::channel_layout(channels)?;}else{layout(channels)?;}
    StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,codec,StreamOptions{
        time_base:Some(TimeBase::new(1,rate)?),
        params:Some(CodecParams{media:MediaParams::Audio(AudioParams{
            sample_rate_hz:Some(rate),channels:Some(channels),sample_id:Some(sample_id),packing:Some(SamplePacking::Interleaved)}),coding:if codec=="adpcm_adx"{fm_core::params::CodingHints{profile:Some(fm_core::params::ProfileId::Named("adx-v3-500hz".into())),..Default::default()}}else{Default::default()}}),
        ..Default::default()
    })
}
fn read_bound(limit:usize)->Result<Vec<u8>> {
    let mut v=Vec::new();
    io::stdin().lock().take((limit+1) as u64).read_to_end(&mut v)
        .map_err(|_| MediaError::new(ErrorKind::Io,"fixture read failed"))?;
    if v.is_empty() || v.len()>limit {return Err(invalid("empty or oversized fixture input"));}
    Ok(v)
}
fn run_codec(action:&str,codec:&str,rate:u32,channels:u16,pts_ticks:i64,explicit_frames:Option<usize>)->Result<Vec<u8>> {
    let (sample_id,lane_bytes)=format(codec)?;
    run_codec_typed(action,codec,rate,channels,pts_ticks,explicit_frames,sample_id,lane_bytes)
}
fn run_codec_typed(action:&str,codec:&str,rate:u32,channels:u16,pts_ticks:i64,explicit_frames:Option<usize>,sample_id:SampleId,lane_bytes:usize)->Result<Vec<u8>> {
    let stream=stream(codec,rate,channels,sample_id)?;
    let c=usize::from(channels);
    let direction=match action{"decode"=>Direction::Decode,"encode"=>Direction::Encode,_=>return Err(invalid("expected encode or decode"))};
    let budget=MemoryBudget::new(if codec=="tta"{2*1024*1024}else if codec=="flac"{512*1024}else{128*1024});
    let registry=catalog(&budget)?;
    let cfg=OpenConfig::new(stream,direction,BackendPolicy::Exact(Provider::NativeRust),1)?;
    let selected=registry.select(&cfg)?;
    let opened=selected.open()?;
    let limit=if codec=="tta" { if action=="decode"{512*1024}else{65536*usize::from(channels)*2} }else if codec=="flac" {
        if action=="decode"{fm_r03_draft::MAX_FLAC_FRAME_BYTES}else{fm_r03_draft::MAX_FLAC_BLOCK_FRAMES*usize::from(channels)*lane_bytes}
    }else if codec=="adpcm_swf"{if action=="decode"{4101}else{16384}}else if codec=="adpcm_ms"&&action=="encode" {16*1024}else{MAX_PACKET_BYTES};
    let input=read_bound(limit)?;
    let base=TimeBase::new(1,rate)?;
    let pts=Some(Timestamp::new(pts_ticks,base));
    match opened.instance {
        Instance::Decode(mut decoder)=>{
            let frames = if codec=="pcm_lxf"{if input.len()%(5*c)!=0{return Err(invalid("incomplete LXF packet"))}input.len()/(5*c)*2}else if codec=="adpcm_argo"{if input.len()%(17*c)!=0{return Err(invalid("ARGO group extent"))}input.len()/(17*c)*32}else if codec=="adpcm_swf"{4096}else if codec=="adpcm_ima_qt"{if input.len()!=34*c{return Err(invalid("wrong IMA QT atom extent"));}64}else if matches!(codec,"flac"|"tta"){explicit_frames.ok_or_else(||invalid("lossless fixture requires frame size from demuxer"))?}else if codec=="adpcm_ms"{
                let header=7*c;
                if input.len()<header||(2*(input.len()-header))%c!=0{return Err(invalid("invalid MS ADPCM block length"));}
                2+(2*(input.len()-header))/c
            }else if codec=="adpcm_adx"{if input.len()%(18*c)!=0{return Err(invalid("ADX group extent"))}input.len()/(18*c)*32}else if codec=="adpcm_ima_ea_eacs"{let header=4+8*c;if input.len()<=header{return Err(invalid("EACS header extent"))}(input.len()-header)*2/c}else if matches!(codec,"adpcm_ima_ea_sead"|"adpcm_yamaha"|"adpcm_ima_oki"|"adpcm_ima_ssi"|"adpcm_ima_apc"|"adpcm_ct"){if (2*input.len())%c!=0{return Err(invalid("Yamaha frame extent"))}2*input.len()/c}else if matches!(codec,"adpcm_ima_alp"|"adpcm_ima_ws"|"adpcm_ima_apm"){if input.len()%c!=0{return Err(invalid("IMA incomplete channel group"))}2*input.len()/c}else if matches!(codec,"adpcm_ima_smjpeg"|"adpcm_ima_iss"){if input.len()<4{return Err(invalid("SMJPEG block header extent"))}2*(input.len()-4)}else if matches!(codec,"adpcm_4xm"|"adpcm_ima_acorn"){if input.len()<=4*c||(input.len()-4*c)%c!=0{return Err(invalid("ADPCM anchored block extent"))}2*(input.len()-4*c)/c}else if codec=="adpcm_ima_amv"{if input.len()<8{return Err(invalid("AMV block header extent"))}2*(input.len()-8)}else if matches!(codec,"adpcm_thp"|"adpcm_thp_le"){let head=8+36*c;if input.len()<head+8*c||(input.len()-head)%(8*c)!=0{return Err(invalid("THP complete group extent"))}(input.len()-head)/(8*c)*14}else if codec=="adpcm_ima_dk3"{if c!=2||input.len()<19||(input.len()-16)%3!=0{return Err(invalid("DK3 block extent"))}(input.len()-16)/3*4}else if codec=="adpcm_ima_dk4"{if input.len()<4*c||(2*(input.len()-4*c))%c!=0{return Err(invalid("DK4 frame extent"))}1+2*(input.len()-4*c)/c}else if codec=="adpcm_ima_wav"{
                let header=4*c;
                if input.len()<header || (input.len()-header)%(4*c)!=0 {return Err(invalid("invalid IMA block length"));}
                1+((input.len()-header)/(4*c))*8
            }else{
                let coded=if matches!(codec,"pcm_mulaw"|"pcm_alaw"|"pcm_vidc"){1}else if codec=="pcm_s24daud"{3}else{lane_bytes};
                if input.len()%(c*coded)!=0{return Err(invalid("incomplete sample frame"));}
                input.len()/(c*coded)
            };
            let duration=Some(Timestamp::new(frames as i64,base));
            let q=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,&input)?,PacketHeader{pts,duration,..Default::default()},Default::default())?;
            accepted(decoder.push(q))?;
            decoder.finish()?;
            let PullOutcome::Item(frame)=decoder.pull()? else {return Err(state("no decoded block"));};
            fm_core::stream_contract::validate_frame_against_stream(cfg.stream(),&frame)?;
            if frame.pts()!=pts || frame.duration()!=duration{return Err(state("decoded timing mismatch"));}
            let Frame::Audio(audio)=frame else{return Err(state("not audio"));};
            if audio.desc().samples_per_channel!=frames{return Err(state("decoded frame count mismatch"));}
            if !matches!(decoder.pull()?,PullOutcome::Eof){return Err(state("unexpected delayed decoder output"));}
            Ok(audio.bytes().to_vec())
        }
        Instance::Encode(mut encoder)=>{
            if input.len()%(c*lane_bytes)!=0{return Err(invalid("incomplete sample frame"));}
            let frames=input.len()/(c*lane_bytes);
            let duration=Some(Timestamp::new(frames as i64,base));
            let frame=Frame::Audio(AudioFrame::with_typed_annotations(StreamId(0),Epoch(0),pts,
                AudioDesc{rate,channels:if codec=="flac"{fm_r03_draft::flac::channel_layout(channels)?}else{layout(channels)?},samples_per_channel:frames,packing:PcmLayout::Interleaved},
                sample_id,SharedBytes::copy_from_slice(&budget,&input)?,FrameAnnotations::new(duration,Default::default())?)?);
            accepted(encoder.push(frame))?;encoder.finish()?;
            let PullOutcome::Item(packet)=encoder.pull()? else {return Err(state("no encoded packet"));};
            if packet.pts()!=pts||packet.duration()!=duration{return Err(state("encoded timing mismatch"));}
            if !matches!(encoder.pull()?,PullOutcome::Eof){return Err(state("unexpected delayed encoder output"));}
            Ok(packet.payload().as_slice().to_vec())
        }
    }
}
fn pixel(name:&str)->Result<fm_core::layout::PixelId>{
    use fm_core::layout::PixelId::*;
    Ok(match name{
        "gray"=>Gray8,"gray10le"=>Gray10Le,"gray12le"=>Gray12Le,"gray16le"=>Gray16Le,"gray16be"=>Gray16Be,"rgb24"=>Rgb24,"bgr24"=>Bgr24,
        "rgba"=>Rgba8,"bgra"=>Bgra8,"yuv420p"=>Yuv420p8,"yuv422p"=>Yuv422p8,"yuv444p"=>Yuv444p8,"yuv411p"=>Yuv411p8,"yuv410p"=>Yuv410p8,
        "nv12"=>Nv12,"nv21"=>Nv21,"yuv420p10le"=>Yuv420p10Le,"yuv420p10be"=>Yuv420p10Be,
        "yuv420p12le"=>Yuv420p12Le,"yuv420p12be"=>Yuv420p12Be,"yuv420p16le"=>Yuv420p16Le,"yuv420p16be"=>Yuv420p16Be,
        "p010le"=>P010Le,"rgb48le"=>Rgb48Le,"rgb48be"=>Rgb48Be,"rgba64le"=>Rgba64Le,"rgba64be"=>Rgba64Be,
        "yuv422p10le"=>Yuv422p10Le,"yuv422p10be"=>Yuv422p10Be,"yuv444p12le"=>Yuv444p12Le,
        "yuv444p12be"=>Yuv444p12Be,"yuv444p16le"=>Yuv444p16Le,"yuv444p16be"=>Yuv444p16Be,
        "yuva420p"=>Yuva420p8,"yuva420p10le"=>Yuva420p10Le,"yuva420p10be"=>Yuva420p10Be,
        "yuva444p16le"=>Yuva444p16Le,"yuva444p16be"=>Yuva444p16Be,"p016le"=>P016Le,"p016be"=>P016Be,
        _=>return Err(unsupported("unsupported fixture pixel format"))
    })
}
fn run_video(action:&str,codec:&str,name:&str,w:u32,h:u32,indexed_bmp:bool)->Result<Vec<u8>>{
    run_video_extra(action,codec,name,w,h,indexed_bmp,None)
}
fn run_video_extra(action:&str,codec:&str,name:&str,w:u32,h:u32,indexed_bmp:bool,extra:Option<&[u8]>)->Result<Vec<u8>>{
    run_video_profile(action,codec,name,w,h,indexed_bmp,extra,None)
}
fn run_video_profile(action:&str,codec:&str,name:&str,w:u32,h:u32,indexed_bmp:bool,extra:Option<&[u8]>,profile:Option<&str>)->Result<Vec<u8>>{
    use fm_core::params::{VideoParams,CodedSize,CodingHints,ProfileId};
    use fm_r03_draft::video::{self,VideoShape};
    let format=pixel(name)?;
    let shape=VideoShape{width:w,height:h,format};
    let extent=shape.bytes()?;
    let clock=TimeBase::new(1,25)?;
    let pts=Some(Timestamp::new(0,clock));
    let duration=Some(Timestamp::new(1,clock));
    let budget=MemoryBudget::new(64*1024*1024);
    let stream=StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Video,codec,StreamOptions{
        extradata:extra.map(|x|SharedBytes::copy_from_slice(&budget,x)).transpose()?,time_base:Some(clock),params:Some(CodecParams{media:MediaParams::Video(VideoParams{
            coded:Some(CodedSize{width:w,height:h}),pixel_id:Some(format),nominal_fps:None}),coding:if let Some(profile)=profile{CodingHints{profile:Some(ProfileId::Named(profile.into())),..Default::default()}}else if indexed_bmp{CodingHints{profile:Some(ProfileId::Named("adaptive-lossless".into())),..Default::default()}}else if codec=="msvideo1"{CodingHints{profile:Some(ProfileId::Named("rgb555-intra".into())),..Default::default()}}else{Default::default()}}),..Default::default()})?;
    let direction=if action=="video-decode"{Direction::Decode}else{Direction::Encode};
    let cfg=OpenConfig::new(stream,direction,BackendPolicy::Exact(Provider::NativeRust),1)?;
    let registry=catalog(&budget)?;
    let selected=registry.select(&cfg)?;
    if indexed_bmp&&selected.capability().id()!="native.bmp.adaptive-lossless.encode"{return Err(state("wrong BMP adaptive provider"));}
    let opened=selected.open()?;
    match opened.instance{
        Instance::Decode(mut decoder)=>{
            let input=read_bound(fm_r03_draft::MAX_CODED_VIDEO_BYTES)?;
            let p=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,&input)?,PacketHeader{pts,duration,..Default::default()},Default::default())?;
            accepted(decoder.push(p))?;decoder.finish()?;
            let PullOutcome::Item(frame)=decoder.pull()? else{return Err(state("no decoded video frame"));};
            fm_core::stream_contract::validate_frame_against_stream(cfg.stream(),&frame)?;
            if frame.pts()!=pts||frame.duration()!=duration{return Err(state("video timing mismatch"));}
            let Frame::Video(v)=frame else{return Err(state("not host video"));};
            let bytes=video::copy_tight(&v,shape)?;
            if !matches!(decoder.pull()?,PullOutcome::Eof){return Err(state("unexpected delayed frame"));}
            Ok(bytes)
        }
        Instance::Encode(mut encoder)=>{
            let input=read_bound(extent)?;
            if input.len()!=extent{return Err(invalid("wrong raw video fixture extent"));}
            let frame=video::canonical_frame(shape,codec,StreamId(0),Epoch(0),pts,duration,SharedBytes::copy_from_slice(&budget,&input)?)?;
            accepted(encoder.push(frame))?;encoder.finish()?;
            let PullOutcome::Item(p)=encoder.pull()? else{return Err(state("no encoded video packet"));};
            if p.pts()!=pts||p.duration()!=duration{return Err(state("video packet timing mismatch"));}
            if !matches!(encoder.pull()?,PullOutcome::Eof){return Err(state("unexpected delayed video packet"));}
            Ok(p.payload().as_slice().to_vec())
        }
    }
}
fn run_audio_sequence(codec:&str,rate:u32,channels:u16)->Result<Vec<u8>> {
    let pns=codec=="aac-pns";let dolby_alt=matches!(codec,"ac3-lfe"|"eac3-lfe");let dolby_back=matches!(codec,"ac3-back"|"eac3-back");let dolby_extra=matches!(codec,"ac3-extra-lfe"|"eac3-extra-lfe");let codec=if pns{"aac"}else if dolby_extra{codec.strip_suffix("-extra-lfe").unwrap()}else if dolby_alt{codec.strip_suffix("-lfe").unwrap()}else if dolby_back{codec.strip_suffix("-back").unwrap()}else{codec};
    if dolby_extra&&!matches!(channels,2|4){return Err(unsupported("Dolby extra LFE fixture shape"));}
    if dolby_back&&!matches!(channels,3|4){return Err(unsupported("Dolby back-center fixture shape"));}
    if dolby_alt&&!matches!(channels,3|4|5){return Err(unsupported("Dolby alternate LFE fixture shape"));}
    if pns&&!matches!(channels,3|4|5|6|8){return Err(unsupported("AAC PNS fixture surround"));}
    if !matches!(codec,"mp1"|"mp2"|"mp3"|"aac"|"vorbis"|"opus"|"ac3"|"eac3"){return Err(unsupported("unsupported sequence decoder"));}
    if !(matches!(codec,"ac3"|"eac3")&&matches!(rate,32000|44100|48000)&&matches!(channels,3|4|5|6))&&!(codec=="aac"&&matches!(channels,3|4|5|6|8)){layout(channels)?;}
    let bytes=read_bound(16*1024*1024)?;
    fn field<'a>(bytes:&'a [u8],p:&mut usize,n:usize)->Result<&'a[u8]>{
        let end=p.checked_add(n).ok_or_else(||invalid("sequence extent overflow"))?;
        let out=bytes.get(*p..end).ok_or_else(||invalid("truncated sequence field"))?;*p=end;Ok(out)
    }
    fn u32be(bytes:&[u8],p:&mut usize)->Result<u32>{
        Ok(u32::from_be_bytes(field(bytes,p,4)?.try_into().map_err(|_|invalid("u32 extent"))?))
    }
    let mut pos=0;let config_len=u32be(&bytes,&mut pos)? as usize;
    if config_len>1024*1024{return Err(invalid("sequence config cap"));}
    let config=field(&bytes,&mut pos,config_len)?;
    let budget=MemoryBudget::new(8*1024*1024);
    let base=TimeBase::new(1,rate)?;
    let s=StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,codec,StreamOptions{
        time_base:Some(base),extradata:if config.is_empty(){None}else{Some(SharedBytes::copy_from_slice(&budget,config)?)},
        params:Some(CodecParams{media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(rate),
            channels:Some(channels),sample_id:Some(SampleId::F32Le),packing:Some(SamplePacking::Interleaved)}),coding:if dolby_extra{fm_core::params::CodingHints{profile:Some(fm_core::params::ProfileId::Named(if channels==2{"mono-lfe".into()}else{"2.1-back".into()})),..Default::default()}}else if matches!(codec,"ac3"|"eac3")&&matches!(channels,3|4|5|6){fm_core::params::CodingHints{profile:Some(fm_core::params::ProfileId::Named(if dolby_alt{match channels{3=>"2.1",4=>"3.1",5=>"4.1",_=>unreachable!()}.into()}else if dolby_back{if channels==3{"3.0-back".into()}else{"4.0".into()}}else{match channels{3=>"3.0",4=>"quad-side",5=>"5.0-side",_=>"5.1-side"}.into()})),..Default::default()}}else if codec=="aac"&&matches!(channels,3|4|5|6|8){fm_core::params::CodingHints{profile:Some(fm_core::params::ProfileId::Named({let n=match channels{3=>"3.0-no-pns",4=>"4.0-no-pns",5=>"5.0-back-no-pns",6=>"5.1-back-no-pns",_=>"7.1-no-pns"};if pns{n.replace("no-pns","pns")}else{n.into()}})),..Default::default()}}else{Default::default()}}),..Default::default()})?;
    let cfg=OpenConfig::new(s,Direction::Decode,BackendPolicy::Exact(Provider::NativeRust),1)?;
    let cat=catalog(&budget)?;
    let Instance::Decode(mut dec)=cat.select(&cfg)?.open()?.instance else{return Err(state("missing sequence decoder"));};
    let mut output=Vec::new();let mut packets=0;
    while pos<bytes.len(){
        packets+=1;if packets>8192{return Err(invalid("too many fixture packets"));}
        let pt=i64::from_be_bytes(field(&bytes,&mut pos,8)?.try_into().map_err(|_|invalid("pts extent"))?);
        let count=u32be(&bytes,&mut pos)?;if count>8192{return Err(invalid("sequence duration cap"));}
        let len=u32be(&bytes,&mut pos)? as usize;if len==0||len>1024*1024{return Err(invalid("sequence packet cap"));}
        let payload=field(&bytes,&mut pos,len)?;
        let pts=Some(Timestamp::new(pt,base));let duration=Some(Timestamp::new(i64::from(count),base));
        let p=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,payload)?,PacketHeader{pts,duration,..Default::default()},Default::default())?;
        accepted(dec.push(p))?;
        match dec.pull()?{
            PullOutcome::NeedInput if codec=="vorbis"&&packets==1&&count==0=>{},
            PullOutcome::Item(frame)=>{
                fm_core::stream_contract::validate_frame_against_stream(cfg.stream(),&frame)?;
                if frame.pts()!=pts||frame.duration()!=duration{return Err(state("sequence output timing mismatch"));}
                let Frame::Audio(a)=frame else{return Err(state("sequence output not audio"));};
                if a.desc().samples_per_channel!=count as usize||a.format()!=SampleId::F32Le{return Err(state("sequence frame shape mismatch"));}
                if output.len().checked_add(a.bytes().len()).map_or(true,|n|n>64*1024*1024){return Err(invalid("sequence output cap"));}
                output.try_reserve(a.bytes().len()).map_err(|_|invalid("sequence output allocation"))?;
                output.extend_from_slice(a.bytes());
                if !matches!(dec.pull()?,PullOutcome::NeedInput){return Err(state("unexpected additional output"));}
            }
            _=>return Err(state("sequence output progress mismatch")),
        }
    }
    if packets==0{return Err(invalid("no sequence packets"));}
    dec.finish()?;if !matches!(dec.pull()?,PullOutcome::Eof){return Err(state("sequence expected EOF"));}
    Ok(output)
}
fn run(args:&[String])->Result<Vec<u8>> {
    if args.len()==1&&args[0]=="trace-av1-88"{return fm_r03_draft::trace_av1_88::fixture(&read_bound(16<<20)?);}
    if args.len()==1&&args[0]=="trace-hevc-87"{return fm_r03_draft::trace_hevc87::fixture(&read_bound(16<<20)?);}
    if args.len()==1&&args[0]=="trace-avc-86"{return fm_r03_draft::trace_avc86::fixture(&read_bound(16<<20)?);}
    if args.len()==1&&args[0]=="trace-mpeg2-85"{return fm_r03_draft::trace_headers85::fixture(&read_bound(16<<20)?);}
    if args.len()==4&&args[0]=="diagnostic83"{
        let num=args[2].parse::<u32>().map_err(|_|invalid("bad clock numerator"))?;
        let den=args[3].parse::<u32>().map_err(|_|invalid("bad clock denominator"))?;
        return fm_r03_draft::showinfo83::fixture(&args[1],num,den,&read_bound(16<<20)?);
    }
    if args.len()==4 && args[0]=="fraps-huff-decode63" {
        use fm_core::layout::PixelId;
        let format=match args[1].as_str(){"bgr24"=>PixelId::Bgr24,"yuv420p"=>PixelId::Yuv420p8,_=>return Err(invalid("Fraps compressed format"))};
        let shape=fm_r03_draft::video::VideoShape{width:args[2].parse().map_err(|_|invalid("Fraps width"))?,height:args[3].parse().map_err(|_|invalid("Fraps height"))?,format};
        return fm_r03_draft::fraps_huff63::fixture(shape,&read_bound(fm_r03_draft::MAX_CODED_VIDEO_BYTES)?);
    }
    if args.len()==3 && args[0]=="cscd-temporal-encode62"{
        let s=fm_r03_draft::video::VideoShape{width:args[1].parse().map_err(|_|invalid("CSCD width"))?,height:args[2].parse().map_err(|_|invalid("CSCD height"))?,format:fm_core::layout::PixelId::Bgr24};
        return fm_r03_draft::cscd_encode62::fixture(s,&read_bound(64*1024*1024)?);
    }
    if args.len()==3 && args[0]=="cscd-temporal-decode61"{
        return fm_r03_draft::cscd_temporal61::fixture(args[1].parse().map_err(|_|invalid("CSCD width"))?,args[2].parse().map_err(|_|invalid("CSCD height"))?,&read_bound(64*1024*1024)?);
    }
    if args.len()==4 && matches!(args[0].as_str(),"qtrle-temporal-decode57"|"qtrle-temporal-encode59") {
        use fm_core::layout::PixelId;
        let format=match args[1].as_str(){"rgb24"=>PixelId::Rgb24,"rgba"=>PixelId::Rgba8,_=>return Err(invalid("qtrle temporal pixel format"))};
        let shape=fm_r03_draft::video::VideoShape{width:args[2].parse().map_err(|_|invalid("width"))?,height:args[3].parse().map_err(|_|invalid("height"))?,format};
        return if args[0]=="qtrle-temporal-encode59"{fm_r03_draft::qtrle_encode59::fixture(shape,&read_bound(64*1024*1024)?)}else{fm_r03_draft::qtrle_temporal57::catalog_fixture(shape,&read_bound(64*1024*1024)?)};
    }
    if args==["parser-catalog"]||args==["bsf-catalog"] {
        use std::fmt::Write;
        let mut out=String::new();
        if args[0]=="parser-catalog"{
            let c=fm_r03_draft::parser::ParserCatalog::new()?;
            for d in c.descriptors(){writeln!(&mut out,"{}\t{}",d.name(),d.id()).map_err(|_|state("parser catalog output"))?;}
        }else{
            let c=fm_r03_draft::bsf::BsfCatalog::new()?;
            for d in c.descriptors(){writeln!(&mut out,"{}\t{}",d.name(),d.id()).map_err(|_|state("BSF catalog output"))?;}
        }
        return Ok(out.into_bytes())
    }
    if args.len()==4&&args[0]=="vorbis-encode"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad Vorbis rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad Vorbis channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad Vorbis PTS"))?;
        let input=read_bound(fm_r03_draft::vorbis_encode29::MAX_INPUT)?;
        return fm_r03_draft::vorbis_encode29::fixture_encode(rate,channels,pts,&input);
    }
    if args.len()==5&&matches!(args[0].as_str(),"dts-bitrate-encode87"|"dts-bitrate-decode87"){
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad DTS rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad DTS channels"))?;
        let bitrate=args[3].parse::<u32>().map_err(|_|invalid("bad DTS bitrate"))?;
        let pts=args[4].parse::<i64>().map_err(|_|invalid("bad DTS PTS"))?;
        return if args[0]=="dts-bitrate-encode87"{fm_r03_draft::dts_encode29::fixture_bitrate87(rate,channels,bitrate,pts,&read_bound(4*1024*1024)?)}else{fm_r03_draft::dts28::fixture_bitrate87(rate,channels,bitrate,pts,&read_bound(fm_r03_draft::dts28::MAX_CODED)?)};
    }
    if args.len()==4&&matches!(args[0].as_str(),"dts-core-encode"|"dts-core-surround-encode"|"dts-core-extension-encode"|"dts-core-lfe-encode"|"dts-core-rd-encode"|"dts-core-alt-lfe-encode"|"dts-core-clock-encode"|"dts-core-alt-clock-encode"){
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad DTS rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad DTS channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad DTS PTS"))?;
        let input=read_bound(4*1024*1024)?;
        return if args[0]=="dts-core-alt-clock-encode"{fm_r03_draft::dts_encode29::fixture_alt86(rate,channels,pts,&input)}else if args[0]=="dts-core-clock-encode"{fm_r03_draft::dts_encode29::fixture_clock85(rate,channels,pts,&input)}else if args[0]=="dts-core-alt-lfe-encode"{fm_r03_draft::dts_encode29::fixture_alt81(rate,channels,pts,&input)}else if args[0]=="dts-core-rd-encode"{fm_r03_draft::dts_encode29::fixture_rd80(rate,channels,pts,&input)}else if args[0]=="dts-core-lfe-encode"{fm_r03_draft::dts_encode29::fixture_lfe79(rate,channels,pts,&input)}else if args[0]=="dts-core-extension-encode"{fm_r03_draft::dts_encode29::fixture_extension(rate,channels,pts,&input)}else if args[0]=="dts-core-surround-encode"{fm_r03_draft::dts_encode29::fixture_new(rate,channels,pts,&input)}else{fm_r03_draft::dts_encode29::fixture(rate,channels,pts,&input)};
    }
    if args.len()==4&&matches!(args[0].as_str(),"dts-decode"|"dts-alt-lfe-decode"|"dts-clock-decode"|"dts-alt-clock-decode"|"dts-low-lfe-decode"){
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad DTS rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad DTS channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad DTS PTS"))?;
        let input=read_bound(fm_r03_draft::dts28::MAX_CODED)?;
        return if args[0]=="dts-low-lfe-decode"{fm_r03_draft::dts28::fixture_low_lfe86(rate,channels,pts,&input)}else if args[0]=="dts-alt-clock-decode"{fm_r03_draft::dts28::fixture_alt86(rate,channels,pts,&input)}else if args[0]=="dts-clock-decode"{fm_r03_draft::dts28::fixture_clock85(rate,channels,pts,&input)}else if args[0]=="dts-alt-lfe-decode"{fm_r03_draft::dts28::fixture_alt81(rate,channels,pts,&input)}else{fm_r03_draft::dts28::fixture(rate,channels,pts,&input)};
    }
    if args.len()==6&&args[0]=="ape-profile49-decode"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad APE rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad APE channels"))?;
        let bits=args[3].parse::<u16>().map_err(|_|invalid("bad APE width"))?;
        let level=args[4].parse::<u16>().map_err(|_|invalid("bad APE compression level"))?;
        let pts=args[5].parse::<i64>().map_err(|_|invalid("bad APE PTS"))?;
        return fm_r03_draft::ape27::fixture_profile(rate,channels,bits,level,pts,&read_bound(fm_r03_draft::ape27::MAX_CODED)?);
    }
    if args.len()==5&&args[0]=="ape-fixture49-file"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad APE rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad APE channels"))?;
        let bits=args[3].parse::<u16>().map_err(|_|invalid("bad APE width"))?;
        let level=args[4].parse::<u16>().map_err(|_|invalid("bad APE compression level"))?;
        return fm_r03_draft::ape27::fixture_file(rate,channels,bits,level,&read_bound(6*fm_r03_draft::ape27::MAX_FRAMES)?);
    }
    if args.len()==4&&args[0]=="ape-decode"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad APE rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad APE channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad APE PTS"))?;
        let input=read_bound(fm_r03_draft::ape27::MAX_CODED)?;
        return fm_r03_draft::ape27::fixture(rate,channels,pts,&input);
    }
    if args.len()==4&&args[0]=="mpeg4-ip-encode"{
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad count"))?;
        let input=read_bound(16*1024*1024)?;
        return fm_r03_draft::mpeg4_ip_encode30::fixture_encode(w,h,n,&input);
    }
    if args.len()==3&&matches!(args[0].as_str(),"mpeg4-ipb-decode"|"mpeg4-qpel-ipb-decode"|"mpeg4-matrix-ipb-decode"){
        let w=args[1].parse::<u16>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u16>().map_err(|_|invalid("bad video height"))?;
        return fm_r03_draft::mpeg4_ipb32::fixture_extended(w,h,&read_bound(16*1024*1024)?,args[0]=="mpeg4-qpel-ipb-decode",args[0]=="mpeg4-matrix-ipb-decode");
    }
    if args.len()==3&&args[0]=="mpeg4-ip-decode"{
        let w=args[1].parse::<u16>().map_err(|_|invalid("bad MPEG4 width"))?;
        let h=args[2].parse::<u16>().map_err(|_|invalid("bad MPEG4 height"))?;
        let input=read_bound(16*1024*1024)?;
        return fm_r03_draft::mpeg4_ip28::fixture(w,h,&input);
    }
    if args.len()==4&&args[0]=="h263-ip-encode33"{
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad count"))?;
        return fm_r03_draft::h263_ip_encode33::fixture_encode(w,h,n,&read_bound(16*1024*1024)?);
    }
    if args.len()==3&&args[0]=="h263-ip-decode"{
        let w=args[1].parse::<u16>().map_err(|_|invalid("bad H263 width"))?;
        let h=args[2].parse::<u16>().map_err(|_|invalid("bad H263 height"))?;
        let input=read_bound(16*1024*1024)?;
        return fm_r03_draft::h263_ip27::fixture(w,h,&input);
    }
    if args.len()==4&&matches!(args[0].as_str(),"wavpack-decode"|"wavpack-encode"|"wavpack24-decode"|"wavpack24-encode"|"wavpack32-decode"|"wavpack32-encode"|"wavpackf32-decode"|"wavpackf32-encode"){
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad WavPack rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad WavPack channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad WavPack PTS"))?;
        let input=read_bound(fm_r03_draft::wavpack26::MAX_CODED)?;
        return fm_r03_draft::wavpack26::fixture(&args[0],rate,channels,pts,&input);
    }
    if args.len()==5&&matches!(args[0].as_str(),"h264-b2-decode60"|"h264-b4-decode67"|"h264-b4-implicit68"|"h264-b4-weighted-pb69"|"h264-bpyramid-strict70"|"h264-bpyramid-sliding73"|"h264-bpyramid-normal74"|"h264-bpyramid-weighted75") {
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad B-picture width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad B-picture height"))?;
        let profile=args[3].parse::<u16>().map_err(|_|invalid("bad AVC profile"))?;
        let count=args[4].parse::<usize>().map_err(|_|invalid("bad B-picture count"))?;
        let input=read_bound(16*1024*1024)?;
        return fm_r03_draft::h264_b2_decode60::fixture_decode_normal(w,h,profile,count,&input,if matches!(args[0].as_str(),"h264-b2-decode60"|"h264-bpyramid-strict70"|"h264-bpyramid-sliding73"|"h264-bpyramid-normal74"|"h264-bpyramid-weighted75"){2}else{4},matches!(args[0].as_str(),"h264-b4-implicit68"|"h264-b4-weighted-pb69"|"h264-bpyramid-sliding73"|"h264-bpyramid-weighted75"),matches!(args[0].as_str(),"h264-b4-weighted-pb69"|"h264-bpyramid-weighted75"),matches!(args[0].as_str(),"h264-bpyramid-strict70"|"h264-bpyramid-sliding73"|"h264-bpyramid-normal74"|"h264-bpyramid-weighted75"),args[0]=="h264-bpyramid-sliding73",matches!(args[0].as_str(),"h264-bpyramid-normal74"|"h264-bpyramid-weighted75"));
    }

    if args.len()==5&&args[0]=="h264-b-decode" {
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad B-picture width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad B-picture height"))?;
        let profile=args[3].parse::<u16>().map_err(|_|invalid("bad AVC profile"))?;
        let count=args[4].parse::<usize>().map_err(|_|invalid("bad B-picture count"))?;
        let input=read_bound(16*1024*1024)?;
        return fm_r03_draft::h264_b26::fixture_decode(w,h,profile,count,&input);
    }
    if args.len()==2&&args[0]=="filter-units" {
        use fm_r03_draft::aud_bsf26::Codec;
        let codec=match args[1].as_str(){"h264"=>Codec::H264,"hevc"=>Codec::Hevc,_=>return Err(invalid("bad SEI codec"))};
        let input=read_bound(fm_r03_draft::MAX_CODED_VIDEO_BYTES)?;
        let budget=MemoryBudget::new(64*1024*1024);
        let source=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,&input)?,Default::default(),Default::default())?;
        let mut f=fm_r03_draft::bsf::BsfCatalog::new()?.open_filter_units("filter_units",codec,budget,StreamId(0),Epoch(0))?;
        let result=f.transform(&source)?;
        f.finish()?;
        return Ok(result.payload().as_slice().to_vec());
    }
    if args.len()==4&&args[0]=="pcm-rechunk"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad PCM rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad PCM channels"))?;
        let samples=args[3].parse::<usize>().map_err(|_|invalid("bad PCM sample count"))?;
        let input=read_bound(2*1024*1024)?;
        return fm_r03_draft::pcm_rechunk28::fixture(rate,channels,samples,&input);
    }
    if args.len()==2&&args[0]=="text-bsf"{
        let input=read_bound(65537)?;
        let budget=MemoryBudget::new(256*1024);
        let source=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,&input)?,Default::default(),Default::default())?;
        let mut f=fm_r03_draft::bsf::BsfCatalog::new()?.open_text_framing(&args[1],budget,StreamId(0),Epoch(0))?;
        let result=f.transform(&source)?;f.finish()?;
        return Ok(result.payload().as_slice().to_vec());
    }
    if args.len()==2&&args[0]=="mpeg2-aspect"{
        let wide=match args[1].as_str(){"4:3"=>false,"16:9"=>true,_=>return Err(invalid("bad MPEG2 DAR"))};
        let input=read_bound(fm_r03_draft::MAX_CODED_VIDEO_BYTES)?;
        let budget=MemoryBudget::new(64*1024*1024);
        let source=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,&input)?,Default::default(),Default::default())?;
        let mut f=fm_r03_draft::bsf::BsfCatalog::new()?.open_mpeg2_aspect("mpeg2_metadata",wide,budget,StreamId(0),Epoch(0))?;
        let result=f.transform(&source)?;f.finish()?;
        return Ok(result.payload().as_slice().to_vec());
    }
    if args.len()==1&&args[0]=="vp9-raw-reorder82"{
        return fm_r03_draft::vp9_raw_reorder82::fixture(&read_bound(16<<20)?);
    }
    if args.len()==4&&args[0]=="dts2pts81"{
        let delay=args[1].parse().map_err(|_|invalid("bad decode delay"))?;
        let num=args[2].parse().map_err(|_|invalid("bad timebase numerator"))?;
        let den=args[3].parse().map_err(|_|invalid("bad timebase denominator"))?;
        return fm_r03_draft::dts2pts81::fixture(delay,num,den,&read_bound(16<<20)?);
    }
    if args.len()==1&&args[0]=="truehd-core80"{
        return fm_r03_draft::truehd_core80::fixture(&read_bound(16<<20)?);
    }
    if args.len()==1&&args[0]=="h264-pps76"{
        return fm_r03_draft::h264_pps76::fixture(&read_bound(16<<20)?);
    }
    if args.len()==2&&args[0]=="dovi-split75"{
        use fm_r03_draft::dovi_split75::Mode;
        let mode=match args[1].as_str(){"bl"=>Mode::Bl,"bl_rpu"=>Mode::BlRpu,"el"=>Mode::El,"el_rpu"=>Mode::ElRpu,_=>return Err(invalid("bad dovi split mode"))};
        return fm_r03_draft::dovi_split75::fixture(mode,&read_bound(16<<20)?);
    }
    if args.len()==1&&args[0]=="skip-samples73"{
        return fm_r03_draft::side_data73::fixture(&read_bound(16<<20)?);
    }
    if args.len()==4&&args[0]=="noise73"{
        let cfg=fm_r03_draft::noise73::Config{amount:args[1].parse().map_err(|_|invalid("bad noise amount"))?,period:args[2].parse().map_err(|_|invalid("bad noise drop period"))?,phase:args[3].parse().map_err(|_|invalid("bad noise drop phase"))?};
        return fm_r03_draft::noise73::fixture(cfg,&read_bound(32<<20)?);
    }
    if args.len()==2&&args[0]=="dv-marker68"{
        let mask=args[1].parse().map_err(|_|invalid("bad DV STA mask"))?;
        let budget=MemoryBudget::new(1<<20);let s=StreamId(0);let e=Epoch(0);
        let mut f=fm_r03_draft::bsf::BsfCatalog::new()?.open_dv_marker("dv_error_marker",mask,budget.clone(),s,e)?;
        let p=Packet::new(s,e,SharedBytes::copy_from_slice(&budget,&read_bound(144000)?)?,Default::default(),Default::default())?;
        let q=f.transform(&p)?;f.finish()?;return Ok(q.payload().as_slice().to_vec());
    }
    if args.len()==4&&args[0]=="hapqa-extract67"{
        use fm_r03_draft::hapqa67::Texture;
        let tex=match args[1].as_str(){"color"=>Texture::Color,"alpha"=>Texture::Alpha,_=>return Err(invalid("bad HAP texture"))};
        let w=args[2].parse().map_err(|_|invalid("bad HAP width"))?;
        let h=args[3].parse().map_err(|_|invalid("bad HAP height"))?;
        let budget=MemoryBudget::new(64<<20);let s=StreamId(0);let e=Epoch(0);
        let mut f=fm_r03_draft::bsf::BsfCatalog::new()?.open_hapqa("hapqa_extract",tex,w,h,budget.clone(),s,e)?;
        let p=Packet::new(s,e,SharedBytes::copy_from_slice(&budget,&read_bound(32<<20)?)?,Default::default(),Default::default())?;
        let q=f.transform(&p)?;f.finish()?;return Ok(q.payload().as_slice().to_vec());
    }
    if args.len()==1&&args[0]=="cc436m-decode65" {
        return fm_r03_draft::cc436m65::fixture(fm_r03_draft::cc436m65::Mode::Decode,&read_bound(16<<20)?);
    }
    if args.len()==5&&args[0]=="cc436m-encode65" {
        let c=fm_r03_draft::cc436m65::Config{
            line:args[1].parse::<u16>().map_err(|_|invalid("bad SMPTE line"))?,
            wrapping:args[2].parse::<u8>().map_err(|_|invalid("bad SMPTE wrapping"))?,
            rate_code:args[3].parse::<u8>().map_err(|_|invalid("bad CDP rate code"))?,
            initial_sequence:args[4].parse::<u16>().map_err(|_|invalid("bad CDP sequence"))?
        };
        return fm_r03_draft::cc436m65::fixture(fm_r03_draft::cc436m65::Mode::Encode(c),&read_bound(16<<20)?);
    }
    if args.len()==1&&args[0]=="dca-core58" {
        let input=read_bound(81920)?;let budget=MemoryBudget::new(98304);
        let source=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,&input)?,Default::default(),Default::default())?;
        let mut f=fm_r03_draft::bsf::BsfCatalog::new()?.open_dca_core("dca_core",budget,StreamId(0),Epoch(0))?;
        let q=f.transform(&source)?;f.finish()?;return Ok(q.payload().as_slice().to_vec());
    }
    if args.len()==1&&args[0]=="eac3-core57" {
        let input=read_bound(8192)?;let budget=MemoryBudget::new(16384);
        let source=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,&input)?,Default::default(),Default::default())?;
        let mut f=fm_r03_draft::bsf::BsfCatalog::new()?.open_eac3_core("eac3_core",budget,StreamId(0),Epoch(0))?;
        let q=f.transform(&source)?;f.finish()?;return Ok(q.payload().as_slice().to_vec());
    }
    if args.len()==6&&args[0]=="trim56" {
        use fm_r03_draft::trim56::Mode;
        let mode=match args[1].as_str(){"pkt_index"=>Mode::Index,"pts"=>Mode::Pts,"dts"=>Mode::Dts,"msec_pt"=>Mode::MillisecondsPts,"msec_dt"=>Mode::MillisecondsDts,_=>return Err(invalid("bad trim mode"))};
        let start=args[2].parse::<i64>().map_err(|_|invalid("bad trim start"))?;
        let end=args[3].parse::<i64>().map_err(|_|invalid("bad trim end"))?;
        let num=args[4].parse::<u32>().map_err(|_|invalid("bad trim clock num"))?;
        let den=args[5].parse::<u32>().map_err(|_|invalid("bad trim clock den"))?;
        return fm_r03_draft::trim56::fixture(mode,start,end,num,den,&read_bound(16<<20)?);
    }
    if args.len()==5&&args[0]=="setts55" {
        let scale=args[1].parse::<i64>().map_err(|_|invalid("bad setts scale"))?;
        let offset=args[2].parse::<i64>().map_err(|_|invalid("bad setts offset"))?;
        let num=args[3].parse::<u32>().map_err(|_|invalid("bad setts clock num"))?;
        let den=args[4].parse::<u32>().map_err(|_|invalid("bad setts clock den"))?;
        return fm_r03_draft::setts55::fixture(scale,offset,num,den,&read_bound(16<<20)?);
    }
    if args==["vvc-mp4toannexb54"] {
        return fm_r03_draft::vvc_mp4toannexb54::fixture(&read_bound(16*1024+256)?);
    }
    if args.len()==2&&args[0]=="vvc-aud53" {
        use fm_r03_draft::vvc_aud53::Mode;
        let mode=match args[1].as_str(){"pass"=>Mode::Pass,"insert"=>Mode::Insert,"remove"=>Mode::Remove,_=>return Err(invalid("bad VVC AUD mode"))};
        return fm_r03_draft::vvc_aud53::fixture(mode,&read_bound(16*1024)?);
    }
    if args.len()==3&&args[0]=="aud-bsf" {
        use fm_r03_draft::aud_bsf26::Mode;
        let name=match args[1].as_str(){"h264"=>"h264_metadata","hevc"=>"hevc_metadata",_=>return Err(invalid("bad AUD codec"))};
        let mode=match args[2].as_str(){"pass"=>Mode::Pass,"insert"=>Mode::Insert,"remove"=>Mode::Remove,_=>return Err(invalid("bad AUD mode"))};
        let input=read_bound(fm_r03_draft::MAX_CODED_VIDEO_BYTES)?;
        let budget=MemoryBudget::new(64*1024*1024);
        let source=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,&input)?,Default::default(),Default::default())?;
        let mut f=fm_r03_draft::bsf::BsfCatalog::new()?.open_aud(name,mode,budget,StreamId(0),Epoch(0))?;
        let result=f.transform(&source)?;
        f.finish()?;
        return Ok(result.payload().as_slice().to_vec());
    }
    if args==["opus-parse"] {
        let input=read_bound(16*1024*1024)?;
        return fm_r03_draft::opus_parser25::fixture(&input);
    }
    if args.len()==2&&matches!(args[0].as_str(),"mlp-parse"|"truehd-parse"){
        let chunk=args[1].parse::<usize>().map_err(|_|invalid("bad parser chunk"))?;
        let kind=if args[0]=="mlp-parse"{fm_r03_draft::mlp_parser30::Kind::Mlp}else{fm_r03_draft::mlp_parser30::Kind::TrueHd};
        return fm_r03_draft::mlp_parser30::fixture(kind,&read_bound(16*1024*1024)?,chunk);
    }
    if args.len()==2&&args[0]=="vvc-parse"{
        let chunk=args[1].parse::<usize>().map_err(|_|invalid("bad parser chunk"))?;
        return fm_r03_draft::vvc_parser30::fixture(chunk,&read_bound(16*1024*1024)?);
    }
    if args.len()==2&&args[0]=="dts-parse"{
        let chunk=args[1].parse::<usize>().map_err(|_|invalid("bad DTS chunk"))?;
        let input=read_bound(16*1024*1024)?;
        return fm_r03_draft::dts_parser25::fixture(&input,chunk);
    }
    if args==["chomp"] {
        let input=read_bound(fm_r03_draft::MAX_CODED_VIDEO_BYTES)?;
        let budget=MemoryBudget::new(64*1024*1024);
        let source=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,&input)?,Default::default(),Default::default())?;
        let mut b=fm_r03_draft::bsf::BsfCatalog::new()?.open_chomp("chomp",StreamId(0),Epoch(0))?;
        let packet=b.transform(&source)?;b.finish()?;return Ok(packet.payload().as_slice().to_vec())
    }
    if args.len()==2&&args[0]=="av1-td" {
        use fm_r03_draft::av1_td25::Mode;
        let mode=match args[1].as_str(){"pass"=>Mode::Pass,"insert"=>Mode::Insert,"remove"=>Mode::Remove,_=>return Err(invalid("bad AV1 temporal delimiter mode"))};
        let input=read_bound(fm_r03_draft::MAX_CODED_VIDEO_BYTES)?;
        let budget=MemoryBudget::new(64*1024*1024);
        let source=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,&input)?,Default::default(),Default::default())?;
        let mut b=fm_r03_draft::bsf::BsfCatalog::new()?.open_av1_td("av1_metadata",mode,budget,StreamId(0),Epoch(0))?;
        let packet=b.transform(&source)?;b.finish()?;return Ok(packet.payload().as_slice().to_vec())
    }

    if args.len()==3&&args[0]=="bmp-indexed-encode" {
        let width=args[1].parse::<u32>().map_err(|_|invalid("bad BMP width"))?;
        let height=args[2].parse::<u32>().map_err(|_|invalid("bad BMP height"))?;
        return run_video("video-encode","bmp","bgr24",width,height,true);
    }
    if args.len()==5&&args[0]=="mpeg-packet-sequence-decode" {
        let w=args[2].parse::<u32>().map_err(|_|invalid("bad MPEG width"))?;
        let h=args[3].parse::<u32>().map_err(|_|invalid("bad MPEG height"))?;
        let count=args[4].parse::<usize>().map_err(|_|invalid("bad MPEG picture count"))?;
        let input=read_bound(fm_r03_draft::MAX_CODED_VIDEO_BYTES)?;
        return fm_r03_draft::mpeg_sequence20::fixture_decode(&args[1],w,h,count,&input);
    }
    if args.len()==5&&args[0]=="mpeg-sequence-decode" {
        use fm_r03_draft::video::VideoShape;
        use fm_core::layout::PixelId;
        let width=args[2].parse::<u32>().map_err(|_|invalid("bad MPEG width"))?;
        let height=args[3].parse::<u32>().map_err(|_|invalid("bad MPEG height"))?;
        let count=args[4].parse::<usize>().map_err(|_|invalid("bad MPEG picture count"))?;
        let input=read_bound(fm_r03_draft::MAX_CODED_VIDEO_BYTES)?;
        return fm_r03_draft::mpeg_intra_decode13::decode_sequence(&args[1],&input,VideoShape{width,height,format:PixelId::Yuv420p8},count);
    }
    if args.len()==1&&matches!(args[0].as_str(),"vp8-parse"|"vp9-parse"){
        use fm_r03_draft::parser::ParserCatalog;use fm_core::cancellation::CancellationSource;
        let input=read_bound(16*1024*1024)?;let mut pos=0;let mut out=Vec::new();let mut count=0usize;
        let token=CancellationSource::new(None).token();let c=ParserCatalog::new()?;
        let p=if args[0]=="vp8-parse"{c.open_vp8("vp8",StreamId(0),Epoch(0))?}else{c.open_vp9("vp9",StreamId(0),Epoch(0))?};
        let budget=MemoryBudget::new(4*1024*1024);
        while pos<input.len(){
            let header=input.get(pos..pos+12).ok_or_else(||invalid("VP caller extent header"))?;
            let off=u64::from_be_bytes(header[..8].try_into().unwrap());let n=u32::from_be_bytes(header[8..].try_into().unwrap())as usize;pos+=12;
            let data=input.get(pos..pos.checked_add(n).ok_or_else(||invalid("VP caller extent overflow"))?).ok_or_else(||invalid("VP caller extent truncated"))?;pos+=n;
            count+=1;if count>8192{return Err(invalid("VP packet count cap"))}
            let q=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,data)?,PacketHeader{position:Some(off),..Default::default()},Default::default())?;
            let a=p.parse(&q,&token)?;if a.packet.position()!=Some(off)||a.packet.pts().is_some()||a.packet.dts().is_some()||a.packet.duration().is_some()||a.packet.payload().as_slice()!=data{return Err(state("VP parser altered caller packet"))}
            out.extend_from_slice(&off.to_be_bytes());out.extend_from_slice(&(n as u32).to_be_bytes());out.push(u8::from(a.key));out.extend_from_slice(a.packet.payload().as_slice());
        }
        return Ok(out);
    }
    if (args.len()==1||args.len()==2)&&args[0]=="av1-parse"{
        use fm_r03_draft::av1_parser25::AccessUnit;use fm_r03_draft::parser::ParserCatalog;use fm_core::cancellation::CancellationSource;
        let chunk=if args.len()==2{args[1].parse::<usize>().map_err(|_|invalid("bad AV1 chunk"))?}else{17};
        if !(1..=65536).contains(&chunk){return Err(invalid("AV1 chunk outside 1..65536"))}
        let input=read_bound(16*1024*1024)?;let mut pos=0;let mut out=Vec::new();let mut count=0usize;
        let token=CancellationSource::new(None).token();let mut p=ParserCatalog::new()?.open_av1("av1",StreamId(0),Epoch(0),MemoryBudget::new(2*1024*1024))?;
        let mut record=|a:AccessUnit|->Result<()>{
            count+=1;if count>8192{return Err(invalid("AV1 output count cap"))}
            let q=a.packet;if q.pts().is_some()||q.dts().is_some()||q.duration().is_some()||q.position()!=Some(a.epoch_byte_offset){return Err(state("AV1 parser invented timing"))}
            out.extend_from_slice(&a.epoch_byte_offset.to_be_bytes());out.extend_from_slice(&(q.payload().len() as u32).to_be_bytes());out.push(u8::from(q.flags().key));out.extend_from_slice(q.payload().as_slice());Ok(())
        };
        while pos<input.len(){let end=(pos+chunk).min(input.len());let fed=p.feed(&input[pos..end],&token)?;pos+=fed.consumed;
            match p.pull(&token)?{PullOutcome::Item(a)=>record(a)?,PullOutcome::NeedInput if fed.consumed>0=>{},_=>return Err(state("AV1 parser failed to progress"))}
        }
        p.finish(&token)?;loop{match p.pull(&token)?{PullOutcome::Item(a)=>record(a)?,PullOutcome::Eof=>break,PullOutcome::NeedInput=>return Err(state("AV1 parser input after finish"))}}
        return Ok(out);
    }
    if (args.len()==1||args.len()==2)&&args[0]=="hevc-parse"{
        use fm_r03_draft::hevc_parser14::AccessUnit;use fm_core::cancellation::CancellationSource;
        let chunk=if args.len()==2{args[1].parse::<usize>().map_err(|_|invalid("bad HEVC chunk"))?}else{17};
        if !(1..=65536).contains(&chunk){return Err(invalid("HEVC chunk outside 1..65536"))}
        let input=read_bound(16*1024*1024)?;let mut pos=0;let mut out=Vec::new();let mut count=0usize;
        let token=CancellationSource::new(None).token();let mut p=fm_r03_draft::parser::ParserCatalog::new()?.open_hevc("hevc",StreamId(0),Epoch(0),MemoryBudget::new(2*1024*1024))?;
        let mut record=|a:AccessUnit|->Result<()>{
            count+=1;if count>8192{return Err(invalid("HEVC output count cap"))}
            let q=a.packet;if q.pts().is_some()||q.dts().is_some()||q.duration().is_some(){return Err(state("HEVC parser invented timing"))}
            out.extend_from_slice(&a.epoch_byte_offset.to_be_bytes());out.extend_from_slice(&(q.payload().len() as u32).to_be_bytes());out.push(u8::from(q.flags().key));out.extend_from_slice(q.payload().as_slice());Ok(())
        };
        while pos<input.len(){let end=(pos+chunk).min(input.len());let fed=p.feed(&input[pos..end],&token)?;pos+=fed.consumed;
            match p.pull(&token)?{PullOutcome::Item(a)=>record(a)?,PullOutcome::NeedInput if fed.consumed>0=>{},_=>return Err(state("HEVC parser failed to progress"))}
        }
        p.finish(&token)?;loop{match p.pull(&token)?{PullOutcome::Item(a)=>record(a)?,PullOutcome::Eof=>break,PullOutcome::NeedInput=>return Err(state("HEVC parser input after finish"))}}
        return Ok(out);
    }
    if args.len()==4&&args[0]=="av1-sequence-decode-high"{
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad AV1 width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad AV1 height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad frame count"))?;
        let input=read_bound(32*(512*1024+4))?;
        return fm_r03_draft::av1_sequence_decode13::fixture_decode_high(w,h,n,&input);
    }

    if args.len()==4&&matches!(args[0].as_str(),"hevc-sequence-decode"|"hevc-main10-sequence-decode"|"hevc-gop-sequence-decode"|"hevc-main10-gop-sequence-decode"|"av1-sequence-decode"|"av1-sequence-decode-444"|"av1-sequence-decode-gray"|"av1-sequence-decode-gray10"|"av1-sequence-decode-gray12"|"av1-sequence-decode-42210"|"av1-sequence-decode-42012"|"av1-sequence-decode-44412"|"vp8-sequence-decode"){
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad frame count"))?;
        let input=read_bound(32*(512*1024+4))?;
        return match args[0].as_str(){
            "hevc-sequence-decode"=>fm_r03_draft::hevc_sequence13::fixture_decode(w,h,n,&input),
            "hevc-main10-sequence-decode"=>fm_r03_draft::hevc_sequence13::fixture_decode_format(w,h,n,fm_core::layout::PixelId::Yuv420p10Le,&input),
            "hevc-gop-sequence-decode"=>fm_r03_draft::hevc_sequence13::fixture_decode_gop(w,h,n,fm_core::layout::PixelId::Yuv420p8,&input),
            "hevc-main10-gop-sequence-decode"=>fm_r03_draft::hevc_sequence13::fixture_decode_gop(w,h,n,fm_core::layout::PixelId::Yuv420p10Le,&input),
            "av1-sequence-decode"=>fm_r03_draft::av1_sequence_decode13::fixture_decode(w,h,n,&input),
            "av1-sequence-decode-444"=>fm_r03_draft::av1_sequence_decode13::fixture_decode_444(w,h,n,&input),
            "av1-sequence-decode-gray"=>fm_r03_draft::av1_sequence_decode13::fixture_decode_gray(w,h,n,&input),
            "av1-sequence-decode-gray10"=>fm_r03_draft::av1_sequence_decode13::fixture_decode_gray_high(w,h,n,&input,fm_core::layout::PixelId::Gray10Le),
            "av1-sequence-decode-gray12"=>fm_r03_draft::av1_sequence_decode13::fixture_decode_gray_high(w,h,n,&input,fm_core::layout::PixelId::Gray12Le),
            "av1-sequence-decode-44412"=>fm_r03_draft::av1_sequence_decode13::fixture_decode_professional(w,h,n,&input,fm_core::layout::PixelId::Yuv444p12Le),
            "av1-sequence-decode-42012"=>fm_r03_draft::av1_sequence_decode13::fixture_decode_professional(w,h,n,&input,fm_core::layout::PixelId::Yuv420p12Le),
            "av1-sequence-decode-42210"=>fm_r03_draft::av1_sequence_decode13::fixture_decode_professional(w,h,n,&input,fm_core::layout::PixelId::Yuv422p10Le),
            _=>fm_r03_draft::vp8_sequence13::fixture_decode(w,h,n,&input)
        };
    }

    if (args.len()==1||args.len()==2)&&args[0]=="eac3-parse"{
        use fm_r03_draft::eac3_parser13::AccessUnit;
        use fm_core::cancellation::CancellationSource;
        let chunk=if args.len()==2{args[1].parse::<usize>().map_err(|_|invalid("bad EAC3 chunk"))?}else{17};
        if !(1..=65536).contains(&chunk){return Err(invalid("EAC3 chunk outside 1..65536"))}
        let input=read_bound(16*1024*1024)?;let mut pos=0;let mut out=Vec::new();let mut count=0usize;
        let token=CancellationSource::new(None).token();let mut p=fm_r03_draft::parser::ParserCatalog::new()?.open_eac3("eac3",StreamId(0),Epoch(0),Some(0),MemoryBudget::new(8192))?;
        let mut record=|a:AccessUnit|->Result<()>{
            count+=1;if count>8192{return Err(invalid("EAC3 record cap"))}
            let q=a.packet;let h=a.header;let pts=q.pts().ok_or_else(||state("missing EAC3 PTS"))?;
            if q.dts()!=Some(pts)||q.duration()!=Some(Timestamp::new(i64::from(h.samples_per_frame),pts.base())){return Err(state("EAC3 clock mismatch"))}
            out.extend_from_slice(&a.epoch_byte_offset.to_be_bytes());
            out.extend_from_slice(&(h.frame_bytes as u32).to_be_bytes());out.extend_from_slice(&h.sample_rate.to_be_bytes());
            out.extend_from_slice(&h.channels.to_be_bytes());out.extend_from_slice(&h.samples_per_frame.to_be_bytes());
            out.extend_from_slice(&pts.ticks().to_be_bytes());out.extend_from_slice(q.payload().as_slice());Ok(())
        };
        while pos<input.len(){let end=(pos+chunk).min(input.len());let fed=p.feed(&input[pos..end],&token)?;pos+=fed.consumed;
            match p.pull(&token)?{PullOutcome::Item(a)=>record(a)?,PullOutcome::NeedInput if fed.consumed>0=>{},_=>return Err(state("EAC3 parser failed to progress"))}
        }
        p.finish(&token)?;loop{match p.pull(&token)?{PullOutcome::Item(a)=>record(a)?,PullOutcome::Eof=>break,PullOutcome::NeedInput=>return Err(state("EAC3 parser input after finish"))}}
        return Ok(out);
    }

    if args.len()==4&&args[0]=="theora-sequence-encode"{
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad count"))?;
        let input=read_bound(16*1024*1024)?;
        return fm_r03_draft::theora_sequence29::fixture_encode(w,h,n,&input);
    }
    if args.len()==2&&args[0]=="opus-gain"{
        let gain=args[1].parse::<i16>().map_err(|_|invalid("bad Opus gain"))?;
        return fm_r03_draft::metadata_bsf29::fixture_opus(gain,&read_bound(1024*1024)?);
    }
    if args.len()==3&&args[0]=="vp9-color"{
        let color=args[1].parse::<u8>().map_err(|_|invalid("bad VP9 color"))?;
        let full=match args[2].as_str(){"0"=>false,"1"=>true,_=>return Err(invalid("bad VP9 range"))};
        return fm_r03_draft::metadata_bsf29::fixture_vp9(color,full,&read_bound(16*1024*1024)?);
    }
    if args.len()==4&&matches!(args[0].as_str(),"theora-encode"|"theora-decode"){
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad count"))?;
        let input=read_bound(16*1024*1024)?;
        return if args[0]=="theora-encode"{fm_r03_draft::theora28::fixture_encode(w,h,n,&input)}else{fm_r03_draft::theora28::fixture_decode(w,h,n,&input)};
    }
    if args.len()==4&&args[0]=="hevc-sequence-encode"{
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad count"))?;
        let input=read_bound(16*1024*1024)?;
        return fm_r03_draft::hevc_sequence_encode28::fixture_encode(w,h,n,&input);
    }
    if args.len()==4&&args[0]=="hevc-pyramid-encode51"{
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad count"))?;
        let input=read_bound(16*1024*1024)?;
        return fm_r03_draft::hevc_pyramid_encode51::fixture(w,h,n,&input);
    }
    if args.len()==4&&args[0]=="hevc-pyramid-encode50"{
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad count"))?;
        let input=read_bound(16*1024*1024)?;
        return fm_r03_draft::hevc_pyramid_encode50::fixture(w,h,n,&input);
    }
    if args.len()==4&&args[0]=="vp8-sequence-encode"{
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad count"))?;
        let input=read_bound(16*1024*1024)?;
        return fm_r03_draft::vp8_sequence_encode27::fixture_encode(w,h,n,&input);
    }
    if args.len()==4&&args[0]=="vp9-sequence-encode"{
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad VP9 width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad VP9 height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad frame count"))?;
        let input=read_bound(16*1024*1024)?;
        return fm_r03_draft::vp9_sequence12::fixture_encode(w,h,n,&input);
    }

    if args.len()==4&&matches!(args[0].as_str(),"h264-sequence-decode"|"vp9-sequence-decode"|"vp9-sequence-decode-high"|"vp9-sequence-decode-12"|"vp9-sequence-decode-422"|"vp9-sequence-decode-444"|"vp9-sequence-decode-44412"|"vp9-sequence-decode-42210"){
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad frame count"))?;
        let input=read_bound(16*1024*1024)?;
        return if args[0]=="h264-sequence-decode"{fm_r03_draft::h264_sequence_decode12::fixture_decode(w,h,n,&input)}
          else if args[0]=="vp9-sequence-decode-high"{fm_r03_draft::vp9_sequence12::fixture_decode_high(w,h,n,&input)}else if args[0]=="vp9-sequence-decode-12"{fm_r03_draft::vp9_sequence12::fixture_decode_12(w,h,n,&input)}else if args[0]=="vp9-sequence-decode-422"{fm_r03_draft::vp9_sequence12::fixture_decode_chroma(w,h,n,&input,fm_core::layout::PixelId::Yuv422p8)}
          else if args[0]=="vp9-sequence-decode-444"{fm_r03_draft::vp9_sequence12::fixture_decode_chroma(w,h,n,&input,fm_core::layout::PixelId::Yuv444p8)}
          else if args[0]=="vp9-sequence-decode-42210"{fm_r03_draft::vp9_sequence12::fixture_decode_chroma(w,h,n,&input,fm_core::layout::PixelId::Yuv422p10Le)}
          else if args[0]=="vp9-sequence-decode-44412"{fm_r03_draft::vp9_sequence12::fixture_decode_chroma(w,h,n,&input,fm_core::layout::PixelId::Yuv444p12Le)}
          else{fm_r03_draft::vp9_sequence12::fixture_decode(w,h,n,&input)};
    }
    if args.len()==5&&matches!(args[0].as_str(),"dolby-encode"|"dolby-surround-encode"){
        let rate=args[2].parse::<u32>().map_err(|_|invalid("bad rate"))?;
        let channels=args[3].parse::<u16>().map_err(|_|invalid("bad channels"))?;
        let pts=args[4].parse::<i64>().map_err(|_|invalid("bad PTS"))?;
        let input=read_bound(16*1024*1024)?;
        return if args[0]=="dolby-surround-encode"{fm_r03_draft::dolby12::fixture_surround(&args[1],rate,channels,pts,&input)}else{fm_r03_draft::dolby12::fixture_encode(&args[1],rate,channels,pts,&input)};
    }
    if (args.len()==1||args.len()==2)&&args[0]=="h264-parse"{
        use fm_r03_draft::h264_parser12::AccessUnit;
        use fm_core::cancellation::CancellationSource;
        let chunk=if args.len()==2{args[1].parse::<usize>().map_err(|_|invalid("bad AVC chunk"))?}else{17};
        if !(1..=65536).contains(&chunk){return Err(invalid("AVC chunk outside 1..65536"))}
        let input=read_bound(16*1024*1024)?;let mut pos=0;let mut out=Vec::new();let mut count=0usize;
        let token=CancellationSource::new(None).token();
        let mut p=fm_r03_draft::parser::ParserCatalog::new()?.open_h264("h264",StreamId(0),Epoch(0),MemoryBudget::new(2*1024*1024))?;
        let mut record=|a:AccessUnit|->Result<()>{
            count+=1;if count>8192{return Err(invalid("AVC output count cap"))}
            let q=a.packet;if q.pts().is_some()||q.dts().is_some()||q.duration().is_some(){return Err(state("AVC parser invented timing"))}
            out.extend_from_slice(&a.epoch_byte_offset.to_be_bytes());
            out.extend_from_slice(&(q.payload().len() as u32).to_be_bytes());out.push(u8::from(q.flags().key));out.extend_from_slice(q.payload().as_slice());Ok(())
        };
        while pos<input.len(){let end=(pos+chunk).min(input.len());let fed=p.feed(&input[pos..end],&token)?;pos+=fed.consumed;
            match p.pull(&token)?{PullOutcome::Item(a)=>record(a)?,PullOutcome::NeedInput if fed.consumed>0=>{},_=>return Err(state("AVC parser failed to progress"))}
        }
        p.finish(&token)?;loop{match p.pull(&token)?{PullOutcome::Item(a)=>record(a)?,PullOutcome::Eof=>break,PullOutcome::NeedInput=>return Err(state("AVC parser input after finish"))}}
        return Ok(out);
    }

    if args.len()==4&&matches!(args[0].as_str(),"h264-main-bpyramid-reconstruct71"|"h264-high-bpyramid-reconstruct72"){
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad H264 width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad H264 height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad H264 count"))?;
        let input=read_bound(16*1024*1024)?;
        return fm_r03_draft::h264_main_bpyramid71::fixture_reconstruct_flavor(w,h,n,&input,args[0]=="h264-high-bpyramid-reconstruct72");
    }
    if args.len()==4&&matches!(args[0].as_str(),"h264-main-bpyramid-encode71"|"h264-high-bpyramid-encode72"){
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad H264 width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad H264 height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad H264 count"))?;
        let input=read_bound(16*1024*1024)?;
        return fm_r03_draft::h264_main_bpyramid71::fixture_flavor(w,h,n,&input,args[0]=="h264-high-bpyramid-encode72");
    }

    if args.len()==4&&args[0]=="h264-main-b2-gop-reconstruct59"{
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad H264 width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad H264 height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad H264 count"))?;
        let input=read_bound(16*1024*1024)?;
        return fm_r03_draft::h264_main_b2_gop59::fixture_reconstruct(w,h,n,&input);
    }
    if args.len()==4&&args[0]=="h264-main-b2-gop-encode59"{
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad H264 width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad H264 height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad H264 count"))?;
        let input=read_bound(16*1024*1024)?;
        return fm_r03_draft::h264_main_b2_gop59::fixture(w,h,n,&input);
    }

    if args.len()==4&&args[0]=="h264-high-b2-gop-reconstruct58"{
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad H264 width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad H264 height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad H264 count"))?;
        let input=read_bound(16*1024*1024)?;
        return fm_r03_draft::h264_high_b2_gop58::fixture_reconstruct(w,h,n,&input);
    }
    if args.len()==4&&args[0]=="h264-high-b2-gop-encode58"{
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad H264 width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad H264 height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad H264 count"))?;
        let input=read_bound(16*1024*1024)?;
        return fm_r03_draft::h264_high_b2_gop58::fixture(w,h,n,&input);
    }

    if args.len()==4&&args[0]=="h264-main-b2-reconstruct57"{
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad H264 width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad H264 height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad H264 count"))?;
        let input=read_bound(16*1024*1024)?;
        return fm_r03_draft::h264_main_b2_encode57::fixture_reconstruct(w,h,n,&input);
    }
    if args.len()==4&&args[0]=="h264-main-b2-encode57"{
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad H264 width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad H264 height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad H264 count"))?;
        let input=read_bound(16*1024*1024)?;
        return fm_r03_draft::h264_main_b2_encode57::fixture(w,h,n,&input);
    }
    if args.len()==4&&args[0]=="h264-b-reconstruct56"{
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad H264 width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad H264 height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad H264 count"))?;
        let input=read_bound(16*1024*1024)?;
        return fm_r03_draft::h264_b_encode56::fixture_reconstruct(w,h,n,&input);
    }
    if args.len()==4&&args[0]=="h264-b-encode56"{
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad H264 width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad H264 height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad H264 count"))?;
        let input=read_bound(16*1024*1024)?;
        return fm_r03_draft::h264_b_encode56::fixture(w,h,n,&input);
    }
    if args.len()==4&&args[0]=="h264-high-encode55"{
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad H264 width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad H264 height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad H264 count"))?;
        let input=read_bound(16*1024*1024)?;
        return fm_r03_draft::h264_high_encode55::fixture_encode(w,h,n,&input);
    }
    if args.len()==4&&args[0]=="h264-sequence-encode"{
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad H264 width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad H264 height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad H264 count"))?;
        let input=read_bound(16*1024*1024)?;
        return fm_r03_draft::h264_sequence11::fixture_encode(w,h,n,&input);
    }
    if args.len()==4&&args[0]=="xa-decode"{
        let rate=args[1].parse().map_err(|_|invalid("bad rate"))?;
        let channels=args[2].parse().map_err(|_|invalid("bad channels"))?;
        let pts=args[3].parse().map_err(|_|invalid("bad PTS"))?;
        return fm_r03_draft::xa35::fixture(rate,channels,pts,&read_bound(2359296)?);
    }
    if args.len()==4&&args[0]=="psx-encode"{
        let rate=args[1].parse().map_err(|_|invalid("bad rate"))?;
        let channels=args[2].parse().map_err(|_|invalid("bad channels"))?;
        let pts=args[3].parse().map_err(|_|invalid("bad PTS"))?;
        return fm_r03_draft::psx_encode35::fixture(rate,channels,pts,&read_bound(114688)?);
    }
    if args.len()==4&&args[0]=="roq-dpcm-encode53"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad RoQ rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad RoQ channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad RoQ PTS"))?;
        return fm_r03_draft::roq_encode53::fixture(rate,channels,pts,&read_bound(fm_r03_draft::roq_encode53::MAX_FIXTURE_BYTES)?);
    }
    if args.len()==4&&args[0]=="interplay-dpcm-decode59"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad Interplay rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad Interplay channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad Interplay PTS"))?;
        return fm_r03_draft::interplay_dpcm59::fixture(rate,channels,pts,&read_bound(fm_r03_draft::interplay_dpcm59::MAX_FIXTURE_BYTES)?);
    }
    if args.len()==4&&args[0]=="roq-dpcm-decode52"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad RoQ rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad RoQ channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad RoQ PTS"))?;
        return fm_r03_draft::roq_dpcm52::fixture(rate,channels,pts,&read_bound(fm_r03_draft::roq_dpcm52::MAX_FIXTURE_BYTES)?);
    }
    if args.len()==4&&args[0]=="shorten-decode88"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad Shorten rate"))?;
        let ch=args[2].parse::<u16>().map_err(|_|invalid("bad Shorten channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad Shorten PTS"))?;
        return fm_r03_draft::shorten88::fixture(rate,ch,pts,&read_bound(fm_r03_draft::shorten88::MAX_FIXTURE_BYTES)?);
    }
    if args.len()==4&&args[0]=="vima-decode87"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad VIMA rate"))?;
        let ch=args[2].parse::<u16>().map_err(|_|invalid("bad VIMA channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad VIMA PTS"))?;
        return fm_r03_draft::adpcm_vima87::fixture(rate,ch,pts,&read_bound(fm_r03_draft::adpcm_vima87::MAX_FIXTURE_BYTES)?);
    }
    if args.len()==5&&args[0]=="smackaud-decode86"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad Smacker rate"))?;
        let ch=args[2].parse::<u16>().map_err(|_|invalid("bad Smacker channels"))?;
        let bits=args[3].parse::<u8>().map_err(|_|invalid("bad Smacker sample width"))?;
        let pts=args[4].parse::<i64>().map_err(|_|invalid("bad Smacker PTS"))?;
        return fm_r03_draft::smackaud86::fixture(rate,ch,bits,pts,&read_bound(fm_r03_draft::smackaud86::MAX_FIXTURE_BYTES)?);
    }
    if args.len()==4&&args[0]=="hcom-decode85"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad HCOM rate"))?;
        let ch=args[2].parse::<u16>().map_err(|_|invalid("bad HCOM channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad HCOM PTS"))?;
        return fm_r03_draft::hcom85::fixture(rate,ch,pts,&read_bound(fm_r03_draft::hcom85::MAX_FIXTURE_BYTES)?);
    }
    if args.len()==5&&args[0]=="dsd-decode84"{
        let rate=args[2].parse::<u32>().map_err(|_|invalid("bad DSD rate"))?;
        let ch=args[3].parse::<u16>().map_err(|_|invalid("bad DSD channels"))?;
        let pts=args[4].parse::<i64>().map_err(|_|invalid("bad DSD PTS"))?;
        return fm_r03_draft::dsd84::fixture(&args[1],rate,ch,pts,&read_bound(fm_r03_draft::dsd84::MAX_FIXTURE_BYTES)?);
    }
    if args.len()==3&&args[0]=="dvaudio-decode83"{
        let pts=args[2].parse::<i64>().map_err(|_|invalid("bad DV audio PTS"))?;
        return fm_r03_draft::dvaudio83::fixture(&args[1],pts,&read_bound(fm_r03_draft::dvaudio83::MAX_FIXTURE_BYTES)?);
    }
    if args.len()==5&&args[0]=="dvda-pcm-decode79"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad DVD-Audio rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad DVD-Audio channels"))?;
        let bits=args[3].parse::<u8>().map_err(|_|invalid("bad DVD-Audio bits"))?;
        let pts=args[4].parse::<i64>().map_err(|_|invalid("bad DVD-Audio PTS"))?;
        return fm_r03_draft::dvda_pcm79::fixture(rate,channels,bits,pts,&read_bound(fm_r03_draft::dvda_pcm79::MAX_FIXTURE_BYTES)?);
    }
    if args.len()==6&&matches!(args[0].as_str(),"dvd-pcm-decode63"|"dvd-pcm-encode63"){
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad DVD LPCM rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad DVD LPCM channels"))?;
        let bits=args[3].parse::<u8>().map_err(|_|invalid("bad DVD LPCM bits"))?;
        let pts=args[4].parse::<i64>().map_err(|_|invalid("bad DVD LPCM PTS"))?;
        let frames=args[5].parse::<usize>().map_err(|_|invalid("bad DVD LPCM frames"))?;
        return fm_r03_draft::dvd_pcm63::fixture(rate,channels,bits,pts,frames,&read_bound(fm_r03_draft::dvd_pcm63::MAX_FIXTURE_BYTES)?,args[0]=="dvd-pcm-encode63");
    }
    if args.len()==5&&matches!(args[0].as_str(),"bluray-pcm-decode62"|"bluray-pcm-encode62"){
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad LPCM rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad LPCM channels"))?;
        let bits=args[3].parse::<u8>().map_err(|_|invalid("bad LPCM bits"))?;
        let pts=args[4].parse::<i64>().map_err(|_|invalid("bad LPCM PTS"))?;
        return fm_r03_draft::bluray_pcm62::fixture(rate,channels,bits,pts,&read_bound(fm_r03_draft::bluray_pcm62::MAX_FIXTURE_BYTES)?,args[0]=="bluray-pcm-encode62");
    }
    if args.len()==5&&args[0]=="s302m-hires-decode56"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad S302M rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad S302M channels"))?;
        let bits=args[3].parse::<u8>().map_err(|_|invalid("bad S302M bits"))?;
        let pts=args[4].parse::<i64>().map_err(|_|invalid("bad S302M PTS"))?;
        return fm_r03_draft::s302m_hires56::decode_fixture(rate,channels,bits,pts,&read_bound(fm_r03_draft::s302m_hires56::MAX_FIXTURE_BYTES)?);
    }
    if args.len()==6&&args[0]=="s302m-hires-encode56"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad S302M rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad S302M channels"))?;
        let bits=args[3].parse::<u8>().map_err(|_|invalid("bad S302M bits"))?;
        let pts=args[4].parse::<i64>().map_err(|_|invalid("bad S302M PTS"))?;
        let packet=args[5].parse::<usize>().map_err(|_|invalid("bad S302M packet frames"))?;
        return fm_r03_draft::s302m_hires56::encode_fixture(rate,channels,bits,pts,packet,&read_bound(fm_r03_draft::s302m_hires56::MAX_FIXTURE_BYTES)?);
    }
    if args.len()==4&&args[0]=="s302m-decode55"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad S302M rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad S302M channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad S302M PTS"))?;
        return fm_r03_draft::s302m55::decode_fixture(rate,channels,pts,&read_bound(fm_r03_draft::s302m55::MAX_FIXTURE_BYTES)?);
    }
    if args.len()==5&&args[0]=="s302m-encode55"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad S302M rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad S302M channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad S302M PTS"))?;
        let packet=args[4].parse::<usize>().map_err(|_|invalid("bad S302M packet frames"))?;
        return fm_r03_draft::s302m55::encode_fixture(rate,channels,pts,packet,&read_bound(fm_r03_draft::s302m55::MAX_FIXTURE_BYTES)?);
    }
    if args.len()==5&&matches!(args[0].as_str(),"dfpwm-decode54"|"dfpwm-encode54"){
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad DFPWM rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad DFPWM channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad DFPWM PTS"))?;
        let packet=args[4].parse::<usize>().map_err(|_|invalid("bad DFPWM packet size"))?;
        let input=read_bound(fm_r03_draft::dfpwm54::MAX_FIXTURE_BYTES)?;
        return if args[0]=="dfpwm-decode54"{fm_r03_draft::dfpwm54::decode_fixture(rate,channels,pts,packet,&input)}else{fm_r03_draft::dfpwm54::encode_fixture(rate,channels,pts,packet,&input)};
    }
    if args.len()==5&&args[0]=="wady-decode60"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad WADY rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad WADY channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad WADY PTS"))?;
        let packet=args[4].parse::<usize>().map_err(|_|invalid("bad WADY packet size"))?;
        return fm_r03_draft::wady_60::fixture(rate,channels,pts,packet,&read_bound(fm_r03_draft::wady_60::MAX_FIXTURE_BYTES)?);
    }
    if args.len()==6&&args[0]=="sol-decode61"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad SOL rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad SOL channels"))?;
        let tag=args[3].parse::<u32>().map_err(|_|invalid("bad SOL tag"))?;
        let pts=args[4].parse::<i64>().map_err(|_|invalid("bad SOL PTS"))?;
        let packet=args[5].parse::<usize>().map_err(|_|invalid("bad SOL packet size"))?;
        return fm_r03_draft::sol_61::fixture(rate,channels,tag,pts,packet,&read_bound(fm_r03_draft::sol_61::MAX_FIXTURE_BYTES)?);
    }
    if args.len()==4&&args[0]=="ws-snd1-decode71"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad SND1 rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad SND1 channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad SND1 PTS"))?;
        return fm_r03_draft::ws_snd1_71::fixture(rate,channels,pts,&read_bound(fm_r03_draft::ws_snd1_71::MAX_FIXTURE_BYTES)?);
    }
    if args.len()==4&&args[0]=="xmd-decode74"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad XMD rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad XMD channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad XMD PTS"))?;
        return fm_r03_draft::adpcm_xmd74::fixture(rate,channels,pts,&read_bound(fm_r03_draft::adpcm_xmd74::MAX_FIXTURE_BYTES)?);
    }
    if args.len()==4&&args[0]=="dsicin-audio-decode76"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad DSI CIN rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad DSI CIN channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad DSI CIN PTS"))?;
        return fm_r03_draft::dsicinaudio76::fixture(rate,channels,pts,&read_bound(fm_r03_draft::dsicinaudio76::MAX_FIXTURE_BYTES)?);
    }
    if args.len()==4&&args[0]=="vmd-audio-decode78"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad VMD rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad VMD channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad VMD PTS"))?;
        return fm_r03_draft::vmd_audio78::fixture(rate,channels,pts,&read_bound(fm_r03_draft::vmd_audio78::MAX_FIXTURE_BYTES)?);
    }
    if args.len()==4&&args[0]=="mtaf-decode80"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad MTAF rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad MTAF channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad MTAF PTS"))?;
        return fm_r03_draft::adpcm_mtaf80::fixture(rate,channels,pts,&read_bound(fm_r03_draft::adpcm_mtaf80::MAX_FIXTURE_BYTES)?);
    }
    if args.len()==4&&args[0]=="bmv-audio-decode76"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad BMV rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad BMV channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad BMV PTS"))?;
        return fm_r03_draft::bmv_audio76::fixture(rate,channels,pts,&read_bound(fm_r03_draft::bmv_audio76::MAX_FIXTURE_BYTES)?);
    }
    if args.len()==4&&args[0]=="agm-decode75"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad AGM rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad AGM channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad AGM PTS"))?;
        return fm_r03_draft::adpcm_agm75::fixture(rate,channels,pts,&read_bound(fm_r03_draft::adpcm_agm75::MAX_FIXTURE_BYTES)?);
    }
    if args.len()==4&&args[0]=="moflex-decode75"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad MOFLEX rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad MOFLEX channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad MOFLEX PTS"))?;
        return fm_r03_draft::adpcm_ima_moflex75::fixture(rate,channels,pts,&read_bound(fm_r03_draft::adpcm_ima_moflex75::MAX_FIXTURE_BYTES)?);
    }
    if args.len()==4&&args[0]=="xbox-ima-decode77"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad Xbox IMA rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad Xbox IMA channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad Xbox IMA PTS"))?;
        return fm_r03_draft::adpcm_ima_xbox77::fixture(rate,channels,pts,&read_bound(fm_r03_draft::adpcm_ima_xbox77::MAX_FIXTURE_BYTES)?);
    }
    if args.len()==4&&args[0]=="radp-decode74"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad RADP rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad RADP channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad RADP PTS"))?;
        return fm_r03_draft::adpcm_ima_rad74::fixture(rate,channels,pts,&read_bound(fm_r03_draft::adpcm_ima_rad74::MAX_FIXTURE_BYTES)?);
    }
    if args.len()==4&&args[0]=="xan-dpcm-decode70"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad Xan rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad Xan channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad Xan PTS"))?;
        return fm_r03_draft::xan_dpcm70::fixture(rate,channels,pts,&read_bound(fm_r03_draft::xan_dpcm70::MAX_FIXTURE_BYTES)?);
    }
    if args.len()==4&&args[0]=="msbc-decode83"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad mSBC rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad mSBC channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad mSBC PTS"))?;
        return fm_r03_draft::sbc81::msbc_fixture83(rate,channels,pts,&read_bound(fm_r03_draft::sbc81::MAX_FIXTURE_BYTES)?);
    }
    if args.len()==5&&matches!(args[0].as_str(),"sbc-decode82"|"sbc-encode82"){
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad SBC rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad SBC channels"))?;
        let name=&args[3];let pts=args[4].parse::<i64>().map_err(|_|invalid("bad SBC PTS"))?;
        return if args[0]=="sbc-decode82"{fm_r03_draft::sbc81::fixture82(rate,channels,name,pts,&read_bound(fm_r03_draft::sbc81::MAX_FIXTURE_BYTES)?)}else{fm_r03_draft::sbc81::encode_fixture82(rate,channels,name,pts,&read_bound(fm_r03_draft::sbc81::MAX_PCM_BYTES)?)};
    }
    if args.len()==4&&matches!(args[0].as_str(),"sbc-decode81"|"sbc-encode81"){
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad SBC rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad SBC channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad SBC PTS"))?;
        return if args[0]=="sbc-decode81"{fm_r03_draft::sbc81::fixture(rate,channels,pts,&read_bound(fm_r03_draft::sbc81::MAX_FIXTURE_BYTES)?)}else{fm_r03_draft::sbc81::encode_fixture(rate,channels,pts,&read_bound(fm_r03_draft::sbc81::MAX_PCM_BYTES)?)};
    }
    if args.len()==4&&args[0]=="qoa-encode69"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad QOA encode rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad QOA encode channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad QOA encode PTS"))?;
        return fm_r03_draft::qoa68::encode_fixture(rate,channels,pts,&read_bound(fm_r03_draft::qoa68::MAX_PCM_BYTES)?);
    }
    if args.len()==4&&args[0]=="qoa-decode68"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad QOA rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad QOA channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad QOA PTS"))?;
        return fm_r03_draft::qoa68::fixture(rate,channels,pts,&read_bound(fm_r03_draft::qoa68::MAX_FIXTURE_BYTES)?);
    }
    if args.len()==5&&args[0]=="gremlin-decode66"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad Gremlin DPCM rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad Gremlin DPCM channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad Gremlin DPCM PTS"))?;
        let packet=args[4].parse::<usize>().map_err(|_|invalid("bad Gremlin DPCM packet size"))?;
        return fm_r03_draft::gremlin_66::fixture(rate,channels,pts,packet,&read_bound(fm_r03_draft::gremlin_66::MAX_FIXTURE_BYTES)?);
    }
    if args.len()==5&&args[0]=="derf-decode58"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad DERF rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad DERF channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad DERF PTS"))?;
        let packet=args[4].parse::<usize>().map_err(|_|invalid("bad DERF packet size"))?;
        return fm_r03_draft::derf_58::fixture(rate,channels,pts,packet,&read_bound(fm_r03_draft::derf_58::MAX_FIXTURE_BYTES)?);
    }
    if args.len()==5&&args[0]=="cbd2-decode57"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad CBD2 rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad CBD2 channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad CBD2 PTS"))?;
        let packet=args[4].parse::<usize>().map_err(|_|invalid("bad CBD2 packet size"))?;
        return fm_r03_draft::cbd2_57::fixture(rate,channels,pts,packet,&read_bound(fm_r03_draft::cbd2_57::MAX_FIXTURE_BYTES)?);
    }
    if args.len()==5&&args[0]=="sdx2-decode51"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad SDX2 rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad SDX2 channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad SDX2 PTS"))?;
        let packet=args[4].parse::<usize>().map_err(|_|invalid("bad SDX2 packet size"))?;
        return fm_r03_draft::sdx2_51::fixture(rate,channels,pts,packet,&read_bound(fm_r03_draft::sdx2_51::MAX_FIXTURE_BYTES)?);
    }
    if args.len()==5&&args[0]=="zork-decode50"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad Zork rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad Zork channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad Zork PTS"))?;
        let packet=args[4].parse::<usize>().map_err(|_|invalid("bad Zork packet size"))?;
        return fm_r03_draft::adpcm_zork50::fixture(rate,channels,pts,packet,&read_bound(fm_r03_draft::adpcm_zork50::MAX_FIXTURE_BYTES)?);
    }
    if args.len()==5&&args[0]=="ea-decode49"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad EA rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad EA channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad EA PTS"))?;
        let packet=args[4].parse::<usize>().map_err(|_|invalid("bad EA packet size"))?;
        return fm_r03_draft::adpcm_ea49::fixture(rate,channels,pts,packet,&read_bound(fm_r03_draft::adpcm_ea49::MAX_FIXTURE_BYTES)?);
    }
    if args.len()==6&&args[0]=="ea-r-decode48"{
        let mode=args[1].parse::<u8>().map_err(|_|invalid("bad EA R mode"))?;
        let rate=args[2].parse::<u32>().map_err(|_|invalid("bad EA R rate"))?;
        let channels=args[3].parse::<u16>().map_err(|_|invalid("bad EA R channels"))?;
        let pts=args[4].parse::<i64>().map_err(|_|invalid("bad EA R PTS"))?;
        let packet=args[5].parse::<usize>().map_err(|_|invalid("bad EA R packet size"))?;
        return fm_r03_draft::adpcm_ea_r48::fixture(mode,rate,channels,pts,packet,&read_bound(fm_r03_draft::adpcm_ea_r48::MAX_FIXTURE_BYTES)?);
    }
    if args.len()==6&&args[0]=="sbpro-decode47"{
        let mode=args[1].parse::<u8>().map_err(|_|invalid("bad SBPro mode"))?;
        let rate=args[2].parse::<u32>().map_err(|_|invalid("bad SBPro rate"))?;
        let channels=args[3].parse::<u16>().map_err(|_|invalid("bad SBPro channels"))?;
        let pts=args[4].parse::<i64>().map_err(|_|invalid("bad SBPro PTS"))?;
        let packet=args[5].parse::<usize>().map_err(|_|invalid("bad SBPro packet size"))?;
        return fm_r03_draft::adpcm_sbpro47::fixture(mode,rate,channels,pts,packet,&read_bound(fm_r03_draft::adpcm_sbpro47::MAX_FIXTURE_BYTES)?);
    }
    if args.len()==5&&args[0]=="cunning-decode46"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad CUNNING rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad CUNNING channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad CUNNING PTS"))?;
        let packet=args[4].parse::<usize>().map_err(|_|invalid("bad CUNNING packet size"))?;
        return fm_r03_draft::adpcm_cunning46::fixture(rate,channels,pts,packet,&read_bound(fm_r03_draft::adpcm_cunning46::MAX_FIXTURE_BYTES)?);
    }
    if args.len()==5&&args[0]=="dat4-decode45"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad DAT4 rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad DAT4 channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad DAT4 PTS"))?;
        let packet=args[4].parse::<usize>().map_err(|_|invalid("bad DAT4 packet size"))?;
        return fm_r03_draft::adpcm_dat445::fixture(rate,channels,pts,packet,&read_bound(fm_r03_draft::adpcm_dat445::MAX_FIXTURE_BYTES)?);
    }
    if args.len()==5&&args[0]=="xas-decode44"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad XAS rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad XAS channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad XAS PTS"))?;
        let groups=args[4].parse::<usize>().map_err(|_|invalid("bad XAS packet groups"))?;
        return fm_r03_draft::adpcm_xas44::fixture(rate,channels,pts,groups,&read_bound(fm_r03_draft::adpcm_xas44::MAX_FIXTURE_BYTES)?);
    }
    if args.len()==5&&args[0]=="maxis-xa-decode43"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad MAXIS XA rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad MAXIS XA channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad MAXIS XA PTS"))?;
        let packet=args[4].parse::<usize>().map_err(|_|invalid("bad MAXIS XA packet size"))?;
        return fm_r03_draft::adpcm_maxis43::fixture(rate,channels,pts,packet,&read_bound(fm_r03_draft::adpcm_maxis43::MAX_FIXTURE_BYTES)?);
    }
    if args.len()==5&&args[0]=="dtk-decode42"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad DTK rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad DTK channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad DTK PTS"))?;
        let groups=args[4].parse::<usize>().map_err(|_|invalid("bad DTK packet groups"))?;
        return fm_r03_draft::adpcm_dtk42::fixture(rate,channels,pts,groups,&read_bound(fm_r03_draft::adpcm_dtk42::MAX_FIXTURE_BYTES)?);
    }
    if args.len()==5&&args[0]=="mtf-decode72"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad MTF rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad MTF channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad MTF PTS"))?;
        let lane=args[4].parse::<usize>().map_err(|_|invalid("bad MTF packet lane bytes"))?;
        return fm_r03_draft::adpcm_ima_mtf72::fixture(rate,channels,pts,lane,&read_bound(fm_r03_draft::adpcm_ima_mtf72::MAX_FIXTURE_BYTES)?);
    }
    if args.len()==5&&args[0]=="aica-decode41"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad AICA rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad AICA channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad AICA PTS"))?;
        let plane=args[4].parse::<usize>().map_err(|_|invalid("bad AICA packet plane"))?;
        return fm_r03_draft::adpcm_aica41::fixture(rate,channels,pts,plane,&read_bound(fm_r03_draft::adpcm_aica41::MAX_FIXTURE_BYTES)?);
    }
    if args.len()==6&&args[0]=="afc-decode40"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad AFC rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad AFC channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad AFC PTS"))?;
        let groups=args[4].parse::<usize>().map_err(|_|invalid("bad AFC packet groups"))?;
        let extra=args[5].parse::<u8>().map_err(|_|invalid("bad AFC extradata"))?;
        return fm_r03_draft::adpcm_afc40::fixture(rate,channels,pts,groups,extra,&read_bound(fm_r03_draft::adpcm_afc40::MAX_FIXTURE_BYTES)?);
    }
    if args.len()==4&&args[0]=="psx-decode"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad PSX rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad PSX channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad PSX PTS"))?;
        return fm_r03_draft::psx34::fixture(rate,channels,pts,&read_bound(32768)?);
    }
    if args.len()==5&&args[0]=="vp9-temporal-profile35"{
        let w=args[2].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[3].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let n=args[4].parse::<usize>().map_err(|_|invalid("bad count"))?;
        return fm_r03_draft::vp9_temporal_decode32::fixture_profile35(&args[1],w,h,n,&read_bound(16*1024*1024)?);
    }
    if args.len()==4&&args[0]=="vp9-temporal10-decode34"{
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad count"))?;
        return fm_r03_draft::vp9_temporal_decode32::fixture_decode10(w,h,n,&read_bound(16*1024*1024)?);
    }
    if args.len()==4&&args[0]=="gsm-libgsm-decode"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad GSM rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad GSM channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad GSM PTS"))?;
        return fm_r03_draft::gsm_decode34::fixture(rate,channels,pts,&read_bound(67584)?);
    }
    if args.len()==3&&args[0]=="h261-ip-decode35"{
        let w=args[1].parse::<u16>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u16>().map_err(|_|invalid("bad video height"))?;
        return fm_r03_draft::h261_ip_decode35::fixture(w,h,&read_bound(16*1024*1024)?);
    }
    if args.len()==4&&matches!(args[0].as_str(),"hevc-multiref-decode"|"hevc-main10-multiref-decode"){
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad count"))?;
        let format=if args[0]=="hevc-multiref-decode"{fm_core::layout::PixelId::Yuv420p8}else{fm_core::layout::PixelId::Yuv420p10Le};
        return fm_r03_draft::hevc_multiref35::fixture_decode_format(w,h,n,format,&read_bound(16*1024*1024)?);
    }
    if args.len()==4&&args[0]=="h261-ip-encode34"{
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad count"))?;
        return fm_r03_draft::h261_ip_encode34::fixture_encode(w,h,n,&read_bound(16*1024*1024)?);
    }
    if args.len()==5&&args[0]=="hevc-main-weighted-lowdelay87"{
        let w=args[2].parse().map_err(|_|fm_core::MediaError::new(fm_core::ErrorKind::InvalidData,"width"))?;
        let h=args[3].parse().map_err(|_|fm_core::MediaError::new(fm_core::ErrorKind::InvalidData,"height"))?;
        let n=args[4].parse().map_err(|_|fm_core::MediaError::new(fm_core::ErrorKind::InvalidData,"count"))?;
        return fm_r03_draft::hevc_rext_pyramid81::fixture_decode_main_lowdelay(&args[1],w,h,n,&read_bound(16*1024*1024)?);
    }
    if args.len()==5&&args[0]=="hevc-rext-weighted-lowdelay86"{
        let w=args[2].parse().map_err(|_|fm_core::MediaError::new(fm_core::ErrorKind::InvalidData,"width"))?;
        let h=args[3].parse().map_err(|_|fm_core::MediaError::new(fm_core::ErrorKind::InvalidData,"height"))?;
        let n=args[4].parse().map_err(|_|fm_core::MediaError::new(fm_core::ErrorKind::InvalidData,"count"))?;
        return fm_r03_draft::hevc_rext_pyramid81::fixture_decode_lowdelay(&args[1],w,h,n,&read_bound(16*1024*1024)?);
    }
    if args.len()==5&&matches!(args[0].as_str(),"hevc-rext-pyramid4-weighted81"|"hevc-rext-pyramid8-weighted82"){
        let w=args[2].parse().map_err(|_|fm_core::MediaError::new(fm_core::ErrorKind::InvalidData,"width"))?;
        let h=args[3].parse().map_err(|_|fm_core::MediaError::new(fm_core::ErrorKind::InvalidData,"height"))?;
        let n=args[4].parse().map_err(|_|fm_core::MediaError::new(fm_core::ErrorKind::InvalidData,"count"))?;
        return fm_r03_draft::hevc_rext_pyramid81::fixture_decode_mode(&args[1],w,h,n,&read_bound(16*1024*1024)?,args[0]=="hevc-rext-pyramid8-weighted82");
    }
    if args.len()==4&&args[0]=="hevc-pyramid8-dyadic-decode"{
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad count"))?;
        let input=read_bound(16*1024*1024)?;
        return fm_r03_draft::hevc_b_pyramid54::fixture_decode(w,h,n,&input);
    }
    if args.len()==4&&matches!(args[0].as_str(),"hevc-main-pyramid8-weighted78"|"hevc-main10-pyramid8-weighted78"){
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad count"))?;
        let input=read_bound(16*1024*1024)?;
        return fm_r03_draft::hevc_b_pyramid53::fixture_decode_weighted(w,h,n,&input,args[0]=="hevc-main10-pyramid8-weighted78");
    }

    if args.len()==4&&matches!(args[0].as_str(),"hevc-pyramid8-single-mid-decode"|"hevc-main10-pyramid8-single-mid-decode"){
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad count"))?;
        let input=read_bound(16*1024*1024)?;
        return if args[0]=="hevc-pyramid8-single-mid-decode"{fm_r03_draft::hevc_b_pyramid53::fixture_decode(w,h,n,&input)}else{fm_r03_draft::hevc_b_pyramid53::fixture_decode_main10(w,h,n,&input)};
    }
    if args.len()==4&&matches!(args[0].as_str(),"hevc-pyramid4-decode"|"hevc-main10-pyramid4-decode"){
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad count"))?;
        let input=read_bound(16*1024*1024)?;
        return if args[0]=="hevc-pyramid4-decode"{fm_r03_draft::hevc_b_pyramid52::fixture_decode(w,h,n,&input)}else{fm_r03_draft::hevc_b_pyramid52::fixture_decode_main10(w,h,n,&input)};
    }
    if args.len()==4&&matches!(args[0].as_str(),"hevc-main-pyramid-weighted77"|"hevc-main10-pyramid-weighted77"){
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad count"))?;
        let input=read_bound(16*1024*1024)?;
        return fm_r03_draft::hevc_b_pyramid34::fixture_decode_weighted(w,h,n,&input,args[0]=="hevc-main10-pyramid-weighted77");
    }

    if args.len()==4&&matches!(args[0].as_str(),"hevc-pyramid-decode"|"hevc-main10-pyramid-decode"){
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad count"))?;
        let input=read_bound(16*1024*1024)?;
        return if args[0]=="hevc-pyramid-decode"{fm_r03_draft::hevc_b_pyramid34::fixture_decode(w,h,n,&input)}else{fm_r03_draft::hevc_b_pyramid34::fixture_decode_main10(w,h,n,&input)};
    }
    if args.len()==2&&args[0]=="dvbsub-parse42"{
        let chunk=args[1].parse::<usize>().map_err(|_|invalid("bad parser chunk"))?;
        return fm_r03_draft::dvbsub_parser42::fixture_parser(chunk,&read_bound(16*1024*1024)?);
    }
    if args.len()==2&&args[0]=="dvdsub-parse41"{
        let chunk=args[1].parse::<usize>().map_err(|_|invalid("bad parser chunk"))?;
        return fm_r03_draft::dvdsub_parser41::fixture_parser(chunk,&read_bound(16*1024*1024)?);
    }
    if args.len()==2&&args[0]=="xbm-parse85"{
        let chunk=args[1].parse::<usize>().map_err(|_|invalid("bad parser chunk"))?;
        return fm_r03_draft::xbm_parser85::fixture(chunk,&read_bound(32<<20)?);
    }
    if args.len()==4&&args[0]=="xma-parse86"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad rate"))?;
        let ch=args[2].parse::<u16>().map_err(|_|invalid("bad channels"))?;
        let chunk=args[3].parse::<usize>().map_err(|_|invalid("bad parser chunk"))?;
        return fm_r03_draft::xma_parser86::fixture(rate,ch,chunk,&read_bound(16<<20)?);
    }
    if args.len()==3&&args[0]=="audio-parse84"{
        let chunk=args[2].parse::<usize>().map_err(|_|invalid("bad parser chunk"))?;
        return fm_r03_draft::audio_parser84::fixture(&args[1],chunk,&read_bound(16<<20)?);
    }
    if args.len()==2&&args[0]=="sbc-parse36"{
        let chunk=args[1].parse::<usize>().map_err(|_|invalid("bad parser chunk"))?;
        return fm_r03_draft::sbc_parser36::fixture_parser(chunk,&read_bound(16*1024*1024)?);
    }
    if args.len()==2&&args[0]=="gsm-parse34"{
        let chunk=args[1].parse::<usize>().map_err(|_|invalid("bad parser chunk"))?;
        return fm_r03_draft::gsm_parser34::fixture_parser(chunk,&read_bound(16*1024*1024)?);
    }
    if args==["ffv1-v3-single-42010-config44"]{
        if read_bound(1)?!=[0]{return Err(invalid("unexpected FFV1 configuration fixture input"))}
        return fm_r03_draft::ffv1_configured42010_44::encoding_configuration();
    }
    if args.len()==3&&args[0]=="ffv1-v3-single-42010-encode44"{
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        return fm_r03_draft::ffv1_configured42010_44::fixture_encode(w,h,&read_bound(4*1024*1024+1028)?);
    }
    if args.len()==3&&args[0]=="ffv1-v3-single-42010-decode44"{
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        return fm_r03_draft::ffv1_configured42010_44::fixture(w,h,&read_bound(4*1024*1024+1028)?);
    }
    if args==["ffv1-v3-single-44416-config44"]{
        if read_bound(1)?!=[0]{return Err(invalid("unexpected FFV1 configuration fixture input"))}
        return fm_r03_draft::ffv1_configured44416_44::encoding_configuration();
    }
    if args.len()==3&&args[0]=="ffv1-v3-single-44416-encode44"{
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        return fm_r03_draft::ffv1_configured44416_44::fixture_encode(w,h,&read_bound(4*1024*1024+1028)?);
    }
    if args.len()==3&&args[0]=="ffv1-v3-single-44416-decode44"{
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        return fm_r03_draft::ffv1_configured44416_44::fixture(w,h,&read_bound(4*1024*1024+1028)?);
    }
    if args==["ffv1-v3-single-42210-config43"]{
        if read_bound(1)?!=[0]{return Err(invalid("unexpected FFV1 configuration fixture input"))}
        return fm_r03_draft::ffv1_configured42210_43::encoding_configuration();
    }
    if args.len()==3&&args[0]=="ffv1-v3-single-42210-encode43"{
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        return fm_r03_draft::ffv1_configured42210_43::fixture_encode(w,h,&read_bound(4*1024*1024+1028)?);
    }
    if args.len()==3&&args[0]=="ffv1-v3-single-42210-decode43"{
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        return fm_r03_draft::ffv1_configured42210_43::fixture(w,h,&read_bound(4*1024*1024+1028)?);
    }
    if args.len()==2&&args[0]=="ffv1-v3-grid2-config47"{
        if read_bound(1)?!=[0]{return Err(invalid("unexpected FFV1 configuration fixture input"))}
        return fm_r03_draft::ffv1_grid2_rgb47::encoding_configuration(fm_r03_draft::ffv1_grid2_rgb47::fixture_format(&args[1])?);
    }
    if args.len()==4&&matches!(args[0].as_str(),"ffv1-v3-grid2-encode47"|"ffv1-v3-grid2-decode47"){
        let fmt=fm_r03_draft::ffv1_grid2_rgb47::fixture_format(&args[1])?;
        let w=args[2].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[3].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let input=read_bound(4*1024*1024+1028)?;
        return if args[0]=="ffv1-v3-grid2-encode47"{fm_r03_draft::ffv1_grid2_rgb47::fixture_encode(fmt,w,h,&input)}else{fm_r03_draft::ffv1_grid2_rgb47::fixture(fmt,w,h,&input)};
    }
    if args.len()==2&&args[0]=="ffv1-v3-grid2-config46"{
        if read_bound(1)?!=[0]{return Err(invalid("unexpected FFV1 configuration fixture input"))}
        return fm_r03_draft::ffv1_grid2_high46::encoding_configuration(fm_r03_draft::ffv1_grid2_high46::fixture_format(&args[1])?);
    }
    if args.len()==4&&matches!(args[0].as_str(),"ffv1-v3-grid2-encode46"|"ffv1-v3-grid2-decode46"){
        let fmt=fm_r03_draft::ffv1_grid2_high46::fixture_format(&args[1])?;
        let w=args[2].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[3].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let input=read_bound(4*1024*1024+1028)?;
        return if args[0]=="ffv1-v3-grid2-encode46"{fm_r03_draft::ffv1_grid2_high46::fixture_encode(fmt,w,h,&input)}else{fm_r03_draft::ffv1_grid2_high46::fixture(fmt,w,h,&input)};
    }
    if args==["ffv1-v3-grid2-config45"]{
        if read_bound(1)?!=[0]{return Err(invalid("unexpected FFV1 configuration fixture input"))}
        return fm_r03_draft::ffv1_grid2_45::encoding_configuration();
    }
    if args.len()==3&&args[0]=="ffv1-v3-grid2-encode45"{
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        return fm_r03_draft::ffv1_grid2_45::fixture_encode(w,h,&read_bound(4*1024*1024+1028)?);
    }
    if args.len()==3&&args[0]=="ffv1-v3-grid2-decode45"{
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        return fm_r03_draft::ffv1_grid2_45::fixture(w,h,&read_bound(4*1024*1024+1028)?);
    }
    if args==["ffv1-v3-single-config42"]{
        if read_bound(1)?!=[0]{return Err(invalid("unexpected FFV1 configuration fixture input"))}
        return fm_r03_draft::ffv1_configured41::encoding_configuration();
    }
    if args.len()==3&&args[0]=="ffv1-v3-single-encode42"{
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        return fm_r03_draft::ffv1_configured41::fixture_encode(w,h,&read_bound(4*1024*1024+1028)?);
    }
    if args.len()==3&&args[0]=="ffv1-v3-single-decode41"{
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        return fm_r03_draft::ffv1_configured41::fixture(w,h,&read_bound(4*1024*1024+1028)?);
    }
    if args.len()==4&&matches!(args[0].as_str(),"av1-hierarchicalgray8-encode40"|"av1-hierarchicalgray8-decode40"){
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad count"))?;
        let input=read_bound(16*1024*1024)?;
        return if args[0]=="av1-hierarchicalgray8-encode40"{fm_r03_draft::av1_hierarchical30::fixture_encodegray8(w,h,n,&input)}else{fm_r03_draft::av1_hierarchical_decode31::fixture_decodegray8(w,h,n,&input)};
    }
    if args.len()==4&&matches!(args[0].as_str(),"av1-hierarchicalgray10-encode40"|"av1-hierarchicalgray10-decode40"){
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad count"))?;
        let input=read_bound(16*1024*1024)?;
        return if args[0]=="av1-hierarchicalgray10-encode40"{fm_r03_draft::av1_hierarchical30::fixture_encodegray10(w,h,n,&input)}else{fm_r03_draft::av1_hierarchical_decode31::fixture_decodegray10(w,h,n,&input)};
    }
    if args.len()==4&&matches!(args[0].as_str(),"av1-hierarchicalgray12-encode40"|"av1-hierarchicalgray12-decode40"){
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad count"))?;
        let input=read_bound(16*1024*1024)?;
        return if args[0]=="av1-hierarchicalgray12-encode40"{fm_r03_draft::av1_hierarchical30::fixture_encodegray12(w,h,n,&input)}else{fm_r03_draft::av1_hierarchical_decode31::fixture_decodegray12(w,h,n,&input)};
    }
    if args.len()==5&&matches!(args[0].as_str(),"av1-hierarchical-gop32-encode85"|"av1-hierarchical-gop32-decode85"){
        let fmt=match args[1].as_str(){"42010"=>fm_core::layout::PixelId::Yuv420p10Le,"42012"=>fm_core::layout::PixelId::Yuv420p12Le,"4208"=>fm_core::layout::PixelId::Yuv420p8,"42210"=>fm_core::layout::PixelId::Yuv422p10Le,"4448"=>fm_core::layout::PixelId::Yuv444p8,"44412"=>fm_core::layout::PixelId::Yuv444p12Le,"gray8"=>fm_core::layout::PixelId::Gray8,"gray10"=>fm_core::layout::PixelId::Gray10Le,"gray12"=>fm_core::layout::PixelId::Gray12Le,_=>return Err(invalid("AV1 GOP32 profile"))};
        let w=args[2].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[3].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let n=args[4].parse::<usize>().map_err(|_|invalid("bad count"))?;
        let input=read_bound(16*1024*1024)?;
        return if args[0]=="av1-hierarchical-gop32-encode85"{fm_r03_draft::av1_hierarchical30::fixture_encode_gop32(w,h,n,&input,fmt)}else{fm_r03_draft::av1_hierarchical_decode31::fixture_decode_gop32(w,h,n,&input,fmt)};
    }
    if args.len()==5&&matches!(args[0].as_str(),"av1-hierarchical-gop16-encode83"|"av1-hierarchical-gop16-decode83"){
        let fmt=match args[1].as_str(){"42010"=>fm_core::layout::PixelId::Yuv420p10Le,"42012"=>fm_core::layout::PixelId::Yuv420p12Le,"44412"=>fm_core::layout::PixelId::Yuv444p12Le,"4208"=>fm_core::layout::PixelId::Yuv420p8,"4448"=>fm_core::layout::PixelId::Yuv444p8,"42210"=>fm_core::layout::PixelId::Yuv422p10Le,"gray8"=>fm_core::layout::PixelId::Gray8,"gray10"=>fm_core::layout::PixelId::Gray10Le,"gray12"=>fm_core::layout::PixelId::Gray12Le,_=>return Err(invalid("AV1 GOP16 profile"))};
        let w=args[2].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[3].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let n=args[4].parse::<usize>().map_err(|_|invalid("bad count"))?;
        let input=read_bound(16*1024*1024)?;
        return if args[0]=="av1-hierarchical-gop16-encode83"{fm_r03_draft::av1_hierarchical30::fixture_encode_gop16(w,h,n,&input,fmt)}else{fm_r03_draft::av1_hierarchical_decode31::fixture_decode_gop16(w,h,n,&input,fmt)};
    }
    if args.len()==4&&matches!(args[0].as_str(),"av1-hierarchical42012-encode39"|"av1-hierarchical42012-decode39"){
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad count"))?;
        let input=read_bound(16*1024*1024)?;
        return if args[0]=="av1-hierarchical42012-encode39"{fm_r03_draft::av1_hierarchical30::fixture_encode42012(w,h,n,&input)}else{fm_r03_draft::av1_hierarchical_decode31::fixture_decode42012(w,h,n,&input)};
    }
    if args.len()==4&&matches!(args[0].as_str(),"av1-hierarchical44412-encode39"|"av1-hierarchical44412-decode39"){
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad count"))?;
        let input=read_bound(16*1024*1024)?;
        return if args[0]=="av1-hierarchical44412-encode39"{fm_r03_draft::av1_hierarchical30::fixture_encode44412(w,h,n,&input)}else{fm_r03_draft::av1_hierarchical_decode31::fixture_decode44412(w,h,n,&input)};
    }
    if args.len()==4&&matches!(args[0].as_str(),"av1-hierarchical42210-encode38"|"av1-hierarchical42210-decode38"){
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad count"))?;
        let input=read_bound(16*1024*1024)?;
        return if args[0]=="av1-hierarchical42210-encode38"{fm_r03_draft::av1_hierarchical30::fixture_encode42210(w,h,n,&input)}else{fm_r03_draft::av1_hierarchical_decode31::fixture_decode42210(w,h,n,&input)};
    }
    if args.len()==4&&matches!(args[0].as_str(),"av1-hierarchical444-encode37"|"av1-hierarchical444-decode37"){
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad count"))?;
        let input=read_bound(16*1024*1024)?;
        return if args[0]=="av1-hierarchical444-encode37"{fm_r03_draft::av1_hierarchical30::fixture_encode444(w,h,n,&input)}else{fm_r03_draft::av1_hierarchical_decode31::fixture_decode444(w,h,n,&input)};
    }
    if args.len()==4&&args[0]=="av1-hierarchical10-decode34"{
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad count"))?;
        return fm_r03_draft::av1_hierarchical_decode31::fixture_decode10(w,h,n,&read_bound(16*1024*1024)?);
    }
    if args.len()==4&&args[0]=="gsm-encode"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad GSM rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad GSM channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad PTS"))?;
        return fm_r03_draft::gsm_encode33::fixture(rate,channels,pts,&read_bound(655360)?);
    }
    if args.len()==4&&args[0]=="opus-sequence-encode"{
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad PTS"))?;
        let input=read_bound(16*1024*1024)?;
        return fm_r03_draft::opus_encode11::fixture_encode(rate,channels,pts,&input);
    }
    if args.len()==4&&args[0]=="hevc-main10-b-weighted76"{
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad count"))?;
        return fm_r03_draft::hevc_b32::fixture_decode_main10_weighted(w,h,n,&read_bound(16*1024*1024)?);
    }
    if args.len()==4&&args[0]=="hevc-main10-b-decode"{
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad count"))?;
        return fm_r03_draft::hevc_b32::fixture_decode_main10(w,h,n,&read_bound(16*1024*1024)?);
    }
    if args.len()==4&&args[0]=="hevc-b-decode"{
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad count"))?;
        return fm_r03_draft::hevc_b32::fixture_decode(w,h,n,&read_bound(16*1024*1024)?);
    }
    if args.len()==4&&args[0]=="hevc-rext-intra64"{
        let w=args[2].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[3].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        return fm_r03_draft::hevc_rext64::fixture(&args[1],w,h,&read_bound(16*1024*1024)?);
    }
    if args.len()==4&&args[0]=="hevc-rext-decode65"{
        let w=args[2].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[3].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        return fm_r03_draft::hevc_rext_decode65::fixture(&args[1],w,h,&read_bound(16*1024*1024)?);
    }

    if args.len()==4&&args[0]=="hevc-rext-reconstruct64"{
        let w=args[2].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[3].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        return fm_r03_draft::hevc_rext64::fixture_reconstruct(&args[1],w,h,&read_bound(16*1024*1024)?);
    }
    if args.len()==4&&args[0]=="vp8-altref-decode63"{
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad count"))?;
        return fm_r03_draft::vp8_altref_decode63::fixture(w,h,n,&read_bound(16*1024*1024)?);
    }

    if args.len()==4&&args[0]=="vp8-altref-reconstruct62"{
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad count"))?;
        return fm_r03_draft::vp8_altref_encode62::fixture_reconstruct(w,h,n,&read_bound(16*1024*1024)?);
    }

    if args.len()==4&&args[0]=="vp8-altref-encode62"{
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad count"))?;
        return fm_r03_draft::vp8_altref_encode62::fixture(w,h,n,&read_bound(16*1024*1024)?);
    }

    if args.len()==4&&matches!(args[0].as_str(),"vp9-altref-encode61"|"vp9-altref-group8-encode79"|"vp9-adaptive-altref-encode80"){
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad count"))?;
        if args[0]=="vp9-adaptive-altref-encode80"{return fm_r03_draft::vp9_altref_encode61::fixture_adaptive(w,h,n,&read_bound(16*1024*1024)?);}
        return fm_r03_draft::vp9_altref_encode61::fixture_mode(w,h,n,&read_bound(16*1024*1024)?,args[0]=="vp9-altref-group8-encode79");
    }

    if args.len()==4&&args[0]=="vp9-temporal-decode"{
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad count"))?;
        return fm_r03_draft::vp9_temporal_decode32::fixture_decode(w,h,n,&read_bound(16*1024*1024)?);
    }
    if args==["pgs-frame-merge48"]{return fm_r03_draft::pgs_merge48::fixture(&read_bound(16*1024*1024)?);}
    if args==["av1-frame-split46"]{return fm_r03_draft::av1_split46::fixture(&read_bound(16*1024*1024)?);}
    if args==["av1-frame-merge45"]{return fm_r03_draft::av1_merge45::fixture(&read_bound(16*1024*1024)?);}
    if args==["vp9-superframe-merge"]{
        return fm_r03_draft::vp9_merge30::fixture(&read_bound(16*1024*1024)?);
    }
    if args.len()==2&&args[0]=="adx-parse70"{
        let chunk=args[1].parse().map_err(|_|invalid("bad ADX parser chunk"))?;
        return fm_r03_draft::adx_parser70::fixture(chunk,&read_bound(16<<20)?);
    }
    if args.len()==3&&args[0]=="g729-parse74"{
        let rate=args[1].parse().map_err(|_|invalid("bad G.729 bitrate"))?;
        let chunk=args[2].parse().map_err(|_|invalid("bad G.729 parser chunk"))?;
        return fm_r03_draft::g729_parser74::fixture(rate,chunk,&read_bound(16<<20)?);
    }
    if args.len()==3&&args[0]=="ffv1-parse74"{
        let cfg=fm_r03_draft::ffv1_parser74::Config{slices:args[1].parse().map_err(|_|invalid("bad FFV1 slice count"))?,ec:match args[2].as_str(){"0"=>false,"1"=>true,_=>return Err(invalid("bad FFV1 EC"))}};
        return fm_r03_draft::ffv1_parser74::fixture(cfg,&read_bound(16<<20)?);
    }
    if args.len()==2&&args[0]=="g723-parse70"{
        let chunk=args[1].parse().map_err(|_|invalid("bad G.723.1 parser chunk"))?;
        return fm_r03_draft::g723_parser70::fixture(chunk,&read_bound(16<<20)?);
    }
    if args.len()==3&&args[0]=="amr-parse63"{
        let band=match args[1].as_str(){"nb"=>fm_r03_draft::amr_parser63::Band::Narrow,"wb"=>fm_r03_draft::amr_parser63::Band::Wide,_=>return Err(invalid("bad AMR band"))};
        let chunk=args[2].parse::<usize>().map_err(|_|invalid("bad AMR parser chunk"))?;
        return fm_r03_draft::amr_parser63::fixture(band,chunk,&read_bound(16*1024*1024)?);
    }
    if args.len()==2&&args[0]=="dirac-parse64"{
        let chunk=args[1].parse::<usize>().map_err(|_|invalid("bad VC-2 parser chunk"))?;
        return fm_r03_draft::dirac_parser64::fixture(chunk,&read_bound(16*1024*1024)?);
    }
    if args.len()==2&&args[0]=="gif-parse66"{
        let chunk=args[1].parse::<usize>().map_err(|_|invalid("bad GIF parser chunk"))?;
        return fm_r03_draft::gif_parser66::fixture(chunk,&read_bound(16*1024*1024)?);
    }
    if args.len()==2&&args[0]=="ipu-parse88"{
        let chunk=args[1].parse::<usize>().map_err(|_|invalid("bad parser chunk"))?;
        return fm_r03_draft::ipu_parser88::fixture(chunk,&read_bound(16<<20)?);
    }
    if args.len()==2&&args[0]=="avs3-parse87"{
        let chunk=args[1].parse::<usize>().map_err(|_|invalid("bad parser chunk"))?;
        return fm_r03_draft::avs3_parser87::fixture(chunk,&read_bound(16<<20)?);
    }
    if args.len()==3&&args[0]=="avs-parse79"{
        let kind=match args[1].as_str(){"cavsvideo"=>fm_r03_draft::avs_parser79::Kind::Cavs,"avs2"=>fm_r03_draft::avs_parser79::Kind::Avs2,_=>return Err(invalid("bad AVS parser kind"))};
        let chunk=args[2].parse().map_err(|_|invalid("bad AVS parser chunk"))?;
        return fm_r03_draft::avs_parser79::fixture(kind,chunk,&read_bound(16<<20)?);
    }
    if args.len()==2&&args[0]=="vc1-parse78"{
        let chunk=args[1].parse().map_err(|_|invalid("bad VC-1 parser chunk"))?;
        return fm_r03_draft::vc1_parser78::fixture(chunk,&read_bound(16<<20)?);
    }
    if args.len()==2&&args[0]=="jpegxs-parse80"{
        let chunk=args[1].parse().map_err(|_|invalid("bad JPEG XS parser chunk"))?;
        return fm_r03_draft::jpegxs_parser80::fixture(chunk,&read_bound(32<<20)?);
    }
    if args.len()==3&&args[0]=="hdr-jxl-parse77"{
        let kind=match args[1].as_str(){"hdr"=>fm_r03_draft::hdr_jxl_parser77::Kind::Hdr,"jpegxl"=>fm_r03_draft::hdr_jxl_parser77::Kind::Jxl,_=>return Err(invalid("bad HDR/JXL parser kind"))};
        let chunk=args[2].parse().map_err(|_|invalid("bad HDR/JXL parser chunk"))?;
        return fm_r03_draft::hdr_jxl_parser77::fixture(kind,chunk,&read_bound(32<<20)?);
    }
    if args.len()==3&&args[0]=="raster-parse72"{
        let kind=match args[1].as_str(){"dpx"=>fm_r03_draft::dpx_xwd_parser72::Kind::Dpx,"xwd"=>fm_r03_draft::dpx_xwd_parser72::Kind::Xwd,_=>return Err(invalid("bad raster parser kind"))};
        let chunk=args[2].parse().map_err(|_|invalid("bad raster parser chunk"))?;
        return fm_r03_draft::dpx_xwd_parser72::fixture(kind,chunk,&read_bound(32<<20)?);
    }
    if args.len()==3&&args[0]=="image-parse71"{
        let kind=match args[1].as_str(){"qoi"=>fm_r03_draft::image_parser71::Kind::Qoi,"pnm"=>fm_r03_draft::image_parser71::Kind::Pnm,_=>return Err(invalid("bad image parser kind"))};
        let chunk=args[2].parse().map_err(|_|invalid("bad image parser chunk"))?;
        return fm_r03_draft::image_parser71::fixture(kind,chunk,&read_bound(32<<20)?);
    }
    if args.len()==2&&args[0]=="bmp-parse69"{
        let chunk=args[1].parse().map_err(|_|invalid("bad BMP parser chunk"))?;
        return fm_r03_draft::bmp_parser69::fixture(chunk,&read_bound(32<<20)?);
    }
    if args.len()==2&&args[0]=="webp-parse62"{
        let chunk=args[1].parse::<usize>().map_err(|_|invalid("bad WebP parser chunk"))?;
        return fm_r03_draft::webp_parser62::fixture(chunk,&read_bound(16*1024*1024)?);
    }
    if args.len()==2&&args[0]=="dnxhd-parse61"{
        let chunk=args[1].parse::<usize>().map_err(|_|invalid("bad DNxHD parser chunk"))?;
        return fm_r03_draft::dnxhd_parser61::fixture(chunk,&read_bound(16*1024*1024)?);
    }
    if args.len()==2&&args[0]=="latm-parse60"{
        let chunk=args[1].parse::<usize>().map_err(|_|invalid("bad LATM parser chunk"))?;
        return fm_r03_draft::aac_latm60::fixture(chunk,&read_bound(16*1024*1024)?);
    }
    if args.len()==2&&args[0]=="png-parse59"{
        let chunk=args[1].parse::<usize>().map_err(|_|invalid("bad PNG parser chunk"))?;
        return fm_r03_draft::png_parser59::fixture(chunk,&read_bound(16*1024*1024)?);
    }
    if args.len()==2&&args[0]=="mjpeg-parse35"{
        let chunk=args[1].parse::<usize>().map_err(|_|invalid("bad MJPEG parser chunk"))?;
        return fm_r03_draft::mjpeg_parser35::fixture_parser(chunk,&read_bound(16*1024*1024)?);
    }
    if args==["imxdump47"]{return fm_r03_draft::imxdump47::fixture(&read_bound(16*1024*1024)?);}
    if args==["mjpegadump37"]{return fm_r03_draft::mjpegadump37::fixture(&read_bound(16*1024*1024)?);}
    if args==["mjpeg2jpeg35"]{
        return fm_r03_draft::mjpeg2jpeg35::fixture(&read_bound(16*1024*1024)?);
    }
    if args.len()==2&&args[0]=="jpegapp34"{
        return fm_r03_draft::jpegapp34::fixture_hex(&args[1],&read_bound(16*1024*1024)?);
    }
    if args.len()==4&&args[0]=="prores-metadata"{
        let p=args[1].parse::<u8>().map_err(|_|invalid("bad ProRes primaries"))?;
        let t=args[2].parse::<u8>().map_err(|_|invalid("bad ProRes transfer"))?;
        let m=args[3].parse::<u8>().map_err(|_|invalid("bad ProRes matrix"))?;
        return fm_r03_draft::prores_bsf32::fixture_metadata(p,t,m,&read_bound(8*1024*1024)?);
    }
    if args.len()==2&&args[0]=="h261-parse33"{
        let chunk=args[1].parse::<usize>().map_err(|_|invalid("bad parser chunk"))?;
        return fm_r03_draft::h261_parser33::fixture_parser(chunk,&read_bound(16*1024*1024)?);
    }
    if args.len()==2&&args[0]=="jpeg2000-parse33"{
        let chunk=args[1].parse::<usize>().map_err(|_|invalid("bad parser chunk"))?;
        return fm_r03_draft::j2k_parser33::fixture_parser(chunk,&read_bound(16*1024*1024)?);
    }
    if args.len()==2&&args[0]=="prores-parse"{
        let chunk=args[1].parse::<usize>().map_err(|_|invalid("bad parser chunk"))?;
        return fm_r03_draft::prores_bsf32::fixture_parser(chunk,&read_bound(16*1024*1024)?);
    }
    if args.len()==3&&matches!(args[0].as_str(),"prores-encode"|"prores-decode"){
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad ProRes width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad ProRes height"))?;
        let encode=args[0]=="prores-encode";
        let input=read_bound(if encode{fm_r03_draft::prores31::MAX_RAW}else{fm_r03_draft::prores31::MAX_PACKET})?;
        return fm_r03_draft::prores31::fixture(encode,w,h,&input);
    }
    if args.len()==3&&matches!(args[0].as_str(),"prores444-encode48"|"prores444-decode48"){
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad ProRes width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad ProRes height"))?;
        let encode=args[0]=="prores444-encode48";
        let input=read_bound(if encode{fm_r03_draft::prores444_48::MAX_RAW}else{fm_r03_draft::prores444_48::MAX_PACKET})?;
        return fm_r03_draft::prores444_48::fixture(encode,w,h,&input);
    }
    if args.len()==3&&matches!(args[0].as_str(),"prores-alpha-encode49"|"prores-alpha-decode49"){
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad ProRes width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad ProRes height"))?;
        let encode=args[0]=="prores-alpha-encode49";
        let input=read_bound(if encode{fm_r03_draft::prores_alpha49::MAX_RAW}else{fm_r03_draft::prores_alpha49::MAX_PACKET})?;
        return fm_r03_draft::prores_alpha49::fixture(encode,w,h,&input);
    }
    if args.len()==5&&args[0]=="flac-parse"{
        let rate=args[1].parse().map_err(|_|invalid("bad FLAC rate"))?;
        let channels=args[2].parse().map_err(|_|invalid("bad FLAC channels"))?;
        let width=args[3].parse().map_err(|_|invalid("bad FLAC width"))?;
        let chunk=args[4].parse::<usize>().map_err(|_|invalid("bad parser chunk"))?;
        let format=fm_r03_draft::flac_parser31::Format{rate,channels,width};
        return fm_r03_draft::flac_parser31::fixture(format,&read_bound(16*1024*1024)?,chunk);
    }
    if args==["vorbis-parse"]{
        return fm_r03_draft::vorbis_parser31::fixture(&read_bound(16*1024*1024)?);
    }
    if args.len()==3&&matches!(args[0].as_str(),"vvc-extended-encode"|"vvc-extended-decode"){
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        return fm_r03_draft::vvc_geometry31::fixture(&args[0],w,h,&read_bound(64*1024)?);
    }
    if args==["mpeg4-unpack-b"]{
        return fm_r03_draft::mpeg4_unpack31::fixture(&read_bound(16*1024*1024)?);
    }
    if args.len()==4&&args[0]=="av1-hierarchical-decode"{
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad count"))?;
        let input=read_bound(16*1024*1024)?;
        return fm_r03_draft::av1_hierarchical_decode31::fixture_decode(w,h,n,&input);
    }
    if args.len()==4&&args[0]=="av1-hierarchical10-encode33"{
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad count"))?;
        return fm_r03_draft::av1_hierarchical30::fixture_encode10(w,h,n,&read_bound(16*1024*1024)?);
    }
    if args.len()==4&&args[0]=="av1-hierarchical-encode"{
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad count"))?;
        let input=read_bound(16*1024*1024)?;
        return fm_r03_draft::av1_hierarchical30::fixture_encode(w,h,n,&input);
    }
    if args==["vp9-superframe-split"]{
        use fm_core::packet::PacketFlags;
        let input=read_bound(fm_r03_draft::MAX_CODED_VIDEO_BYTES)?;
        let budget=MemoryBudget::new(fm_r03_draft::MAX_CODED_VIDEO_BYTES);
        let tb=TimeBase::new(1,25)?;
        let p=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,&input)?,
            PacketHeader{pts:Some(Timestamp::new(7,tb)),dts:Some(Timestamp::new(6,tb)),duration:Some(Timestamp::new(1,tb)),position:Some(32),flags:PacketFlags{key:true,..Default::default()}},Default::default())?;
        let mut f=fm_r03_draft::bsf::BsfCatalog::new()?.open_vp9_split("vp9_superframe_split",StreamId(0),Epoch(0))?;
        let parts=f.transform(&p)?;f.finish()?;
        let mut out=Vec::new();
        out.extend_from_slice(&(parts.len() as u32).to_be_bytes());
        for q in parts {
            if q.dts()!=p.dts()||q.duration()!=p.duration()||q.position()!=p.position()||q.flags()!=p.flags(){return Err(state("VP9 split timing/flags mismatch"));}
            out.extend_from_slice(&q.pts().map(|t|t.ticks()).unwrap_or(i64::MIN).to_be_bytes());
            out.extend_from_slice(&(q.payload().len() as u32).to_be_bytes());
            out.extend_from_slice(q.payload().as_slice());
        }
        return Ok(out);
    }

    if args.len()==4 && matches!(args[0].as_str(),"aac-sequence-encode"|"aac-surround-sequence-encode"|"aac-lfe-sequence-encode"|"aac-surround-indexed-encode"|"aac-lfe-indexed-encode"|"mp3-sequence-encode"){
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad PTS"))?;
        let input=read_bound(16*1024*1024)?;
        return if args[0]=="aac-sequence-encode"{fm_r03_draft::aac_encode10::fixture_encode(rate,channels,pts,&input)}
            else if matches!(args[0].as_str(),"aac-surround-indexed-encode"|"aac-lfe-indexed-encode"){fm_r03_draft::aac_encode10::fixture_indexed(rate,channels,pts,&input,args[0]=="aac-lfe-indexed-encode")}
            else if args[0]=="aac-lfe-sequence-encode"{fm_r03_draft::aac_encode10::fixture_lfe(rate,channels,pts,&input)}
            else if args[0]=="aac-surround-sequence-encode"{fm_r03_draft::aac_encode10::fixture_surround(rate,channels,pts,&input)}
            else{fm_r03_draft::mp3_encode10::fixture_encode(rate,channels,pts,&input)};
    }
    if args.len()==4&&matches!(args[0].as_str(),"av1-sequence-encode"|"av1-sequence-encode-high"|"av1-sequence-encode-444"|"av1-sequence-encode-gray"|"av1-sequence-encode-gray10"|"av1-sequence-encode-gray12"|"av1-sequence-encode-42210"|"av1-sequence-encode-42012"|"av1-sequence-encode-44412") {
        use fm_core::params::{VideoParams,CodedSize,FrameRate};
        use fm_core::layout::PixelId;
        use fm_r03_draft::video::{self,VideoShape};
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad AV1 width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad AV1 height"))?;
        let count=args[3].parse::<usize>().map_err(|_|invalid("bad AV1 frame count"))?;
        if !(1..=fm_r03_draft::av1_sequence09::MAX_FRAMES).contains(&count){return Err(invalid("AV1 sequence frame-count cap"));}
        let shape=VideoShape{width:w,height:h,format:if args[0]=="av1-sequence-encode-high"{PixelId::Yuv420p10Le}else if args[0]=="av1-sequence-encode-444"{PixelId::Yuv444p8}else if args[0]=="av1-sequence-encode-gray"{PixelId::Gray8}else if args[0]=="av1-sequence-encode-gray10"{PixelId::Gray10Le}else if args[0]=="av1-sequence-encode-gray12"{PixelId::Gray12Le}else if args[0]=="av1-sequence-encode-42210"{PixelId::Yuv422p10Le}else if args[0]=="av1-sequence-encode-42012"{PixelId::Yuv420p12Le}else if args[0]=="av1-sequence-encode-44412"{PixelId::Yuv444p12Le}else{PixelId::Yuv420p8}};
        let extent=shape.bytes()?;
        let total=extent.checked_mul(count).filter(|n|*n<=4*1024*1024).ok_or_else(||invalid("AV1 sequence extent cap"))?;
        let tb=TimeBase::new(1,25)?;
        let stream=StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Video,"av1",StreamOptions{
            time_base:Some(tb),params:Some(CodecParams{media:MediaParams::Video(VideoParams{coded:Some(CodedSize{width:w,height:h}),
            pixel_id:Some(shape.format),nominal_fps:Some(FrameRate::new(25,1)?)}),coding:Default::default()}),..Default::default()})?;
        let budget=MemoryBudget::new(64*1024*1024);let cat=catalog(&budget)?;
        let cfg=OpenConfig::new(stream,Direction::Encode,BackendPolicy::Exact(Provider::NativeRust),1)?;
        let Instance::Encode(mut enc)=cat.select(&cfg)?.open()?.instance else{return Err(state("no sequence encoder"));};
        let bytes=read_bound(total)?;
        if bytes.len()!=total{return Err(invalid("AV1 sequence raw extent mismatch"));}
        let mut out=Vec::new();let mut emitted=0usize;
        let mut record=|p:Packet|->Result<()>{
            if emitted>=count||p.pts()!=Some(Timestamp::new(emitted as i64,tb))||p.pts()!=p.dts()||p.duration()!=Some(Timestamp::new(1,tb))||(emitted==0&&!p.flags().key){return Err(state("AV1 sequence packet order/timing mismatch"));}
            let n=p.payload().len();if out.len().checked_add(n).map_or(true,|v|v>64*1024*1024){return Err(invalid("AV1 sequence coded extent cap"));}
            out.try_reserve(n).map_err(|_|invalid("AV1 sequence output allocation"))?;
            out.extend_from_slice(p.payload().as_slice());emitted+=1;Ok(())
        };
        for (i,raw) in bytes.chunks_exact(extent).enumerate(){
            let f=video::canonical_frame(shape,"av1",StreamId(0),Epoch(0),Some(Timestamp::new(i as i64,tb)),Some(Timestamp::new(1,tb)),SharedBytes::copy_from_slice(&budget,raw)?)?;
            accepted(enc.push(f))?;
            loop{match enc.pull()?{PullOutcome::Item(p)=>record(p)?,PullOutcome::NeedInput=>break,PullOutcome::Eof=>return Err(state("AV1 sequence premature EOF"))}}
        }
        enc.finish()?;
        loop{match enc.pull()?{PullOutcome::Item(p)=>record(p)?,PullOutcome::Eof=>break,PullOutcome::NeedInput=>return Err(state("AV1 sequence input requested after finish"))}}
        if emitted!=count{return Err(state("AV1 sequence output frame count mismatch"));}
        return Ok(out)
    }
    if args.len()==4&&args[0]=="audio-sequence-decode" {
        return run_audio_sequence(&args[1],args[2].parse().map_err(|_|invalid("bad rate"))?,args[3].parse().map_err(|_|invalid("bad channels"))?)
    }
    if (args.len()==1||args.len()==2)&&args[0]=="h263-parse" {
        use fm_r03_draft::h263_parser25::AccessUnit;use fm_core::cancellation::CancellationSource;
        let chunk=if args.len()==2{args[1].parse::<usize>().map_err(|_|invalid("bad H263 chunk"))?}else{17};
        if !(1..=65536).contains(&chunk){return Err(invalid("H263 chunk outside 1..65536"));}
        let input=read_bound(16*1024*1024)?;let token=CancellationSource::new(None).token();
        let mut p=fm_r03_draft::parser::ParserCatalog::new()?.open_h263("h263",StreamId(0),Epoch(0),MemoryBudget::new(2*1024*1024))?;let mut pos=0;let mut out=Vec::new();let mut count=0usize;
        let mut record=|a:AccessUnit|->Result<()>{
            count+=1;if count>8192{return Err(invalid("H263 AU count cap"));}
            let q=a.packet;if q.pts().is_some()||q.dts().is_some()||q.duration().is_some(){return Err(state("H263 parser invented timing"));}
            out.extend_from_slice(&a.epoch_byte_offset.to_be_bytes());
            out.extend_from_slice(&(q.payload().len() as u32).to_be_bytes());
            out.push(u8::from(a.intra));out.push(u8::from(q.flags().key));out.push(a.temporal_reference);out.push(a.quantizer);
            for v in [a.width,a.height]{out.extend_from_slice(&v.to_be_bytes());}
            out.extend_from_slice(q.payload().as_slice());Ok(())
        };
        while pos<input.len(){let end=(pos+chunk).min(input.len());let fed=p.feed(&input[pos..end],&token)?;pos+=fed.consumed;
            match p.pull(&token)?{PullOutcome::Item(a)=>record(a)?,PullOutcome::NeedInput if fed.consumed>0=>{},_=>return Err(state("H263 parser failed to progress"))}
        }
        p.finish(&token)?;loop{match p.pull(&token)?{PullOutcome::Item(a)=>record(a)?,PullOutcome::Eof=>break,PullOutcome::NeedInput=>return Err(state("H263 parser requested input after finish"))}}
        return Ok(out);
    }
    if (args.len()==1||args.len()==2)&&args[0]=="mpeg4-parse" {
        use fm_r03_draft::mpeg4_parser25::AccessUnit;use fm_core::cancellation::CancellationSource;
        let chunk=if args.len()==2{args[1].parse::<usize>().map_err(|_|invalid("bad MPEG4 chunk"))?}else{17};
        if !(1..=65536).contains(&chunk){return Err(invalid("MPEG4 chunk outside 1..65536"));}
        let input=read_bound(16*1024*1024)?;let token=CancellationSource::new(None).token();
        let mut p=fm_r03_draft::parser::ParserCatalog::new()?.open_mpeg4("mpeg4",StreamId(0),Epoch(0),MemoryBudget::new(2*1024*1024))?;let mut pos=0;let mut out=Vec::new();let mut count=0usize;
        let mut record=|a:AccessUnit|->Result<()>{
            count+=1;if count>8192{return Err(invalid("MPEG4 AU count cap"));}
            let q=a.packet;if q.pts().is_some()||q.dts().is_some()||q.duration().is_some(){return Err(state("MPEG4 parser invented timing"));}
            out.extend_from_slice(&a.epoch_byte_offset.to_be_bytes());
            out.extend_from_slice(&(q.payload().len() as u32).to_be_bytes());
            out.push(a.picture_type);out.push(u8::from(q.flags().key));out.push(u8::from(a.vop_coded));
            for v in [a.width,a.height,a.time_increment_resolution,a.modulo_time_base,a.vop_time_increment]{out.extend_from_slice(&v.to_be_bytes());}
            out.extend_from_slice(q.payload().as_slice());Ok(())
        };
        while pos<input.len(){let end=(pos+chunk).min(input.len());let fed=p.feed(&input[pos..end],&token)?;pos+=fed.consumed;
            match p.pull(&token)?{PullOutcome::Item(a)=>record(a)?,PullOutcome::NeedInput if fed.consumed>0=>{},_=>return Err(state("MPEG4 parser failed to progress"))}
        }
        p.finish(&token)?;loop{match p.pull(&token)?{PullOutcome::Item(a)=>record(a)?,PullOutcome::Eof=>break,PullOutcome::NeedInput=>return Err(state("MPEG4 parser requested input after finish"))}}
        return Ok(out);
    }
    if (args.len()==1||args.len()==2)&&args[0]=="mpeg2-parse" {
        use fm_r03_draft::mpeg_video_parser08::Mpeg2AccessUnit;
        use fm_core::cancellation::CancellationSource;
        let chunk=if args.len()==2 {args[1].parse::<usize>().map_err(|_|invalid("bad MPEG-2 fixture chunk"))?}else{17};
        if !(1..=65536).contains(&chunk){return Err(invalid("MPEG-2 fixture chunk outside 1..65536"));}
        let input=read_bound(16*1024*1024)?;
        let token=CancellationSource::new(None).token();
        let mut parser=fm_r03_draft::parser::ParserCatalog::new()?.open_mpegvideo("mpegvideo",StreamId(0),Epoch(0),MemoryBudget::new(2*1024*1024))?;
        let mut pos=0;let mut output=Vec::new();let mut count=0usize;
        let mut record=|au:Mpeg2AccessUnit|->Result<()>{
            count+=1;if count>8192{return Err(invalid("MPEG-2 fixture access-unit count limit"));}
            let pkt=au.packet;
            if pkt.pts().is_some()||pkt.dts().is_some(){return Err(state("MPEG-2 parser synthesized timestamps"));}
            let d=pkt.duration().ok_or_else(||state("missing MPEG-2 duration"))?;
            if d.ticks()!=1{return Err(state("unexpected MPEG-2 duration"));}
            let len=u32::try_from(pkt.payload().len()).map_err(|_|state("MPEG-2 fixture payload length"))?;
            output.extend_from_slice(&au.epoch_byte_offset.to_be_bytes());
            output.extend_from_slice(&len.to_be_bytes());
            output.push(au.picture_type);output.push(u8::from(pkt.flags().key));
            output.extend_from_slice(&au.temporal_reference.to_be_bytes());
            output.extend_from_slice(&au.width.to_be_bytes());output.extend_from_slice(&au.height.to_be_bytes());
            output.extend_from_slice(&d.base().num().to_be_bytes());output.extend_from_slice(&d.base().den().to_be_bytes());
            output.extend_from_slice(pkt.payload().as_slice());Ok(())
        };
        while pos<input.len(){
            let end=(pos+chunk).min(input.len());
            let fed=parser.feed(&input[pos..end],&token)?;pos+=fed.consumed;
            match parser.pull(&token)? {
                PullOutcome::Item(au)=>record(au)?,
                PullOutcome::NeedInput if fed.consumed>0=>{},
                _=>return Err(state("MPEG-2 parser failed to progress")),
            }
        }
        parser.finish(&token)?;
        loop { match parser.pull(&token)? {
            PullOutcome::Item(au)=>record(au)?,
            PullOutcome::Eof=>break,
            PullOutcome::NeedInput=>return Err(state("MPEG-2 parser requested input after finish")),
        }}
        return Ok(output)
    }
    if args==["ac3-parse"] {
        use fm_core::cancellation::CancellationSource;
        let input=read_bound(16*1024*1024)?;
        let token=CancellationSource::new(None).token();
        let mut parser=fm_r03_draft::parser::ParserCatalog::new()?.open_ac3("ac3",StreamId(0),Epoch(0),Some(0),MemoryBudget::new(8192))?;
        let mut p=0;let mut output=String::new();
        while p<input.len(){
            let end=(p+17).min(input.len());
            let fed=parser.feed(&input[p..end],&token)?;p+=fed.consumed;
            match parser.pull(&token)? {
                PullOutcome::Item(frame)=>{use std::fmt::Write;let h=frame.header;let pkt=frame.packet;writeln!(&mut output,"{} {} {} {} {} {}",h.frame_bytes,h.sample_rate,h.channels,h.samples_per_frame,pkt.pts().ok_or_else(||state("unknown AC3 PTS"))?.ticks(),pkt.duration().ok_or_else(||state("unknown AC3 duration"))?.ticks()).map_err(|_|state("format AC3 record"))?;},
                PullOutcome::NeedInput if fed.consumed>0=>{},
                _=>return Err(state("AC3 parser failed to progress")),
            }
        }
        parser.finish(&token)?;
        if !matches!(parser.pull(&token)?,PullOutcome::Eof){return Err(state("AC3 parser missing EOF"));}
        return Ok(output.into_bytes())
    }
    if args==["catalog"] {
        let c=catalog(&MemoryBudget::new(128*1024))?;
        let mut out=String::new();
        for row in c.descriptors(){out.push_str(row.name());out.push('\t');out.push_str(&format!("{:?}",row.operation()));out.push('\n');}
        return Ok(out.into_bytes())
    }
    if args.len()==3 && args[0]=="extract-extradata" {
        use fm_r03_draft::extract_extra25::{Codec,Mode};
        let codec=match args[1].as_str(){"h264"=>Codec::Avc,"hevc"=>Codec::Hevc,_=>return Err(invalid("extract codec"))};
        let mode=match args[2].as_str(){"keep"=>Mode::Keep,"remove"=>Mode::Remove,_=>return Err(invalid("extract mode"))};
        let input=read_bound(fm_r03_draft::MAX_CODED_VIDEO_BYTES)?;
        let budget=MemoryBudget::new(64*1024*1024);
        let p=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,&input)?,Default::default(),Default::default())?;
        let mut f=fm_r03_draft::bsf::BsfCatalog::new()?.open_extract_extra("extract_extradata",codec,mode,budget,StreamId(0),Epoch(0))?;
        let out=f.transform(&p)?;f.finish()?;
        let extra=out.side_data().first().map_or(&[] as &[u8],|s|s.data.as_slice());
        let mut record=(extra.len() as u32).to_be_bytes().to_vec();
        record.extend_from_slice(extra);record.extend_from_slice(out.payload().as_slice());return Ok(record)
    }
    if args==["hevc-bsf"] {
        let input=read_bound(fm_r03_draft::MAX_CODED_VIDEO_BYTES)?;
        let len=input.get(..4).ok_or_else(||invalid("missing fixture HVCC length"))?;
        let n=u32::from_be_bytes(len.try_into().map_err(|_|invalid("HVCC length"))?) as usize;
        let end=4usize.checked_add(n).ok_or_else(||invalid("HVCC length overflow"))?;
        let config=input.get(4..end).ok_or_else(||invalid("truncated fixture HVCC"))?;
        let sample=input.get(end..).ok_or_else(||invalid("missing sample"))?;
        let budget=MemoryBudget::new(64*1024*1024);
        let source=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,sample)?,Default::default(),Default::default())?;
        let mut b=fm_r03_draft::bsf::BsfCatalog::new()?.open_hevc("hevc_mp4toannexb",config,budget,StreamId(0),Epoch(0))?;
        let packet=b.transform(&source)?;b.finish()?;return Ok(packet.payload().as_slice().to_vec())
    }
    if args==["h264-bsf"] {
        let input=read_bound(fm_r03_draft::MAX_CODED_VIDEO_BYTES)?;
        let len=input.get(..4).ok_or_else(||invalid("missing fixture AVCC length"))?;
        let n=u32::from_be_bytes(len.try_into().map_err(|_|invalid("AVCC length"))?) as usize;
        let end=4usize.checked_add(n).ok_or_else(||invalid("AVCC length overflow"))?;
        let avcc=input.get(4..end).ok_or_else(||invalid("truncated fixture AVCC"))?;
        let sample=input.get(end..).ok_or_else(||invalid("missing sample"))?;
        let budget=MemoryBudget::new(64*1024*1024);
        let source=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,sample)?,Default::default(),Default::default())?;
        let mut b=fm_r03_draft::bsf::BsfCatalog::new()?.open_h264("h264_mp4toannexb",avcc,budget,StreamId(0),Epoch(0))?;
        let packet=b.transform(&source)?;b.finish()?;return Ok(packet.payload().as_slice().to_vec())
    }
    if args.len()==3 && matches!(args[0].as_str(),"smc-decode42"|"smc-encode42"){
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        return fm_r03_draft::smc42::fixture(args[0]=="smc-encode42",w,h,&read_bound(1024+256*256*3)?)
    }
    if args.len()==4 && matches!(args[0].as_str(),"utvideo-decode50"|"utvideo-encode50"){
        let format=match args[1].as_str(){"420"=>fm_core::layout::PixelId::Yuv420p8,"422"=>fm_core::layout::PixelId::Yuv422p8,"444"=>fm_core::layout::PixelId::Yuv444p8,"rgb"=>fm_core::layout::PixelId::Rgb24,"rgba"=>fm_core::layout::PixelId::Rgba8,_=>return Err(invalid("bad UtVideo format"))};
        let w=args[2].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[3].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        return fm_r03_draft::utvideo_multi50::fixture(args[0]=="utvideo-encode50",format,w,h,&read_bound(20+1156+16*512*288)?)
    }
    if args.len()==4 && matches!(args[0].as_str(),"utvideo-decode49"|"utvideo-encode49"){
        let format=match args[1].as_str(){"420"=>fm_core::layout::PixelId::Yuv420p8,"422"=>fm_core::layout::PixelId::Yuv422p8,"444"=>fm_core::layout::PixelId::Yuv444p8,_=>return Err(invalid("bad UtVideo format"))};
        let w=args[2].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[3].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        return fm_r03_draft::utvideo49::fixture(args[0]=="utvideo-encode49",format,w,h,&read_bound(20+784+12*512*288)?)
    }
    if args.len()==4 && matches!(args[0].as_str(),"ffvhuff-decode48"|"ffvhuff-encode48"){
        let format=match args[1].as_str(){"420"=>fm_core::layout::PixelId::Yuv420p10Le,"422"=>fm_core::layout::PixelId::Yuv422p10Le,"444"=>fm_core::layout::PixelId::Yuv444p8,_=>return Err(invalid("bad FFVHuff planar format"))};
        let w=args[2].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[3].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        return fm_r03_draft::ffvhuff_pred48::fixture(args[0]=="ffvhuff-encode48",format,w,h,&read_bound(6152+4+6*512*288)?)
    }
    if args.len()==4 && matches!(args[0].as_str(),"ffvhuff-decode45"|"ffvhuff-encode45"){
        let format=match args[1].as_str(){"420"=>fm_core::layout::PixelId::Yuv420p10Le,"422"=>fm_core::layout::PixelId::Yuv422p10Le,_=>return Err(invalid("bad FFVHuff10 format"))};
        let w=args[2].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[3].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        return fm_r03_draft::ffvhuff10_45::fixture(args[0]=="ffvhuff-encode45",format,w,h,&read_bound(6152+4+6*512*288)?)
    }
    if args.len()==4 && matches!(args[0].as_str(),"ffvhuff-decode44"|"ffvhuff-encode44"){
        let format=match args[1].as_str(){"420"=>fm_core::layout::PixelId::Yuv420p8,"422"=>fm_core::layout::PixelId::Yuv422p8,"444"=>fm_core::layout::PixelId::Yuv444p8,_=>return Err(invalid("bad FFVHuff format"))};
        let w=args[2].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[3].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        return fm_r03_draft::ffvhuff44::fixture(args[0]=="ffvhuff-encode44",format,w,h,&read_bound(1544+4+6*512*288)?)
    }
    if args.len()==5 && args[0]=="vmnc-decode85"{
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let fps=args[3].parse::<u32>().map_err(|_|invalid("bad video rate"))?;
        let n=args[4].parse::<usize>().map_err(|_|invalid("bad video count"))?;
        return fm_r03_draft::vmnc85::fixture(w,h,fps,n,&read_bound(64*1024*1024)?)
    }
    if args.len()==6 && matches!(args[0].as_str(),"tscc-decode87"|"tscc-encode87"){
        let w=args[2].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[3].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let fps=args[4].parse::<u32>().map_err(|_|invalid("bad video rate"))?;
        let n=args[5].parse::<usize>().map_err(|_|invalid("bad video count"))?;
        return fm_r03_draft::tscc87::fixture(args[0]=="tscc-encode87",&args[1],w,h,fps,n,&read_bound(64*1024*1024)?)
    }
    if args.len()==5 && args[0]=="bfi-decode86"{
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let fps=args[3].parse::<u32>().map_err(|_|invalid("bad video rate"))?;
        let n=args[4].parse::<usize>().map_err(|_|invalid("bad video count"))?;
        return fm_r03_draft::bfi86::fixture(w,h,fps,n,&read_bound(16*1024*1024)?)
    }
    if args.len()==5 && args[0]=="qpeg-decode84"{
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let fps=args[3].parse::<u32>().map_err(|_|invalid("bad video rate"))?;
        let n=args[4].parse::<usize>().map_err(|_|invalid("bad video count"))?;
        return fm_r03_draft::qpeg84::fixture(w,h,fps,n,&read_bound(16*1024*1024)?)
    }
    if args.len()==5 && args[0]=="anm-decode83"{
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let fps=args[3].parse::<u32>().map_err(|_|invalid("bad video rate"))?;
        let n=args[4].parse::<usize>().map_err(|_|invalid("bad video count"))?;
        return fm_r03_draft::anm83::fixture(w,h,fps,n,&read_bound(16*1024*1024)?)
    }
    if args.len()==3 && args[0]=="imx-decode82"{
        let fps=args[1].parse::<u32>().map_err(|_|invalid("bad video rate"))?;
        let n=args[2].parse::<usize>().map_err(|_|invalid("bad video count"))?;
        return fm_r03_draft::imx82::fixture(fps,n,&read_bound(16*1024*1024)?)
    }
    if args.len()==4 && matches!(args[0].as_str(),"roq-temporal-decode81"|"roq-temporal-encode81"){
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad video count"))?;
        return fm_r03_draft::roq_temporal81::fixture(args[0]=="roq-temporal-encode81",w,h,n,&read_bound(16*1024*1024)?)
    }
    if args.len()==4 && matches!(args[0].as_str(),"zmbv-temporal-decode47"|"zmbv-temporal-encode47"){
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        let n=args[3].parse::<usize>().map_err(|_|invalid("bad video count"))?;
        return fm_r03_draft::zmbv_temporal47::fixture(args[0]=="zmbv-temporal-encode47",w,h,n,&read_bound(16*1024*1024)?)
    }
    if args.len()==3 && matches!(args[0].as_str(),"huffyuv-decode43"|"huffyuv-encode43"){
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        return fm_r03_draft::huffyuv43::fixture(args[0]=="huffyuv-encode43",w,h,&read_bound(1544+4+4*512*288)?)
    }
    if args.len()==3 && matches!(args[0].as_str(),"msrle-decode40"|"msrle-encode40"){
        let w=args[1].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[2].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        return fm_r03_draft::msrle40::fixture(args[0]=="msrle-encode40",w,h,&read_bound(1024+512*512*3)?)
    }
    if args.len()==5 && args[0]=="mszh-decode51" {
        let w=args[2].parse().map_err(|_|invalid("MSZH width"))?;
        let h=args[3].parse().map_err(|_|invalid("MSZH height"))?;
        let hex=args[4].as_bytes();if hex.len()!=16{return Err(invalid("MSZH codec private hex"))}
        let mut extra=[0u8;8];
        for(i,x)in hex.chunks_exact(2).enumerate(){extra[i]=u8::from_str_radix(std::str::from_utf8(x).map_err(|_|invalid("MSZH hex"))?,16).map_err(|_|invalid("MSZH hex"))?}
        return run_video_extra("video-decode","mszh",&args[1],w,h,false,Some(&extra));
    }
    if args.len()==5 && args[0]=="m101-decode77"{
        let w=args[2].parse().map_err(|_|invalid("bad M101 width"))?;
        let h=args[3].parse().map_err(|_|invalid("bad M101 height"))?;
        let hex=args[4].as_bytes();if hex.len()!=48{return Err(invalid("M101 descriptor hex"))}
        let mut extra=[0u8;24];
        for(i,x)in hex.chunks_exact(2).enumerate(){extra[i]=u8::from_str_radix(std::str::from_utf8(x).map_err(|_|invalid("M101 descriptor hex"))?,16).map_err(|_|invalid("M101 descriptor hex"))?}
        return run_video_extra("video-decode","m101",&args[1],w,h,false,Some(&extra));
    }
    if args.len()==4 && args[0]=="flic-decode75" {
        let w=args[1].parse().map_err(|_|invalid("bad FLIC width"))?;
        let h=args[2].parse().map_err(|_|invalid("bad FLIC height"))?;
        let hex=args[3].as_bytes();if hex.len()!=256{return Err(invalid("FLIC header hex"))}
        let mut extra=[0u8;128];
        for(i,x)in hex.chunks_exact(2).enumerate(){extra[i]=u8::from_str_radix(std::str::from_utf8(x).map_err(|_|invalid("FLIC header hex"))?,16).map_err(|_|invalid("FLIC header hex"))?}
        return run_video_extra("video-decode","flic","bgr24",w,h,false,Some(&extra));
    }
    if args.len()==5 && args[0]=="hap-profile-encode71"{
        let w=args[3].parse().map_err(|_|invalid("bad Hap width"))?;
        let h=args[4].parse().map_err(|_|invalid("bad Hap height"))?;
        return run_video_profile("video-encode","hap",&args[2],w,h,false,None,Some(&args[1]));
    }
    if args.len()==5 && matches!(args[0].as_str(),"video-decode"|"video-encode"){
        let w=args[3].parse::<u32>().map_err(|_|invalid("bad video width"))?;
        let h=args[4].parse::<u32>().map_err(|_|invalid("bad video height"))?;
        return run_video(&args[0],&args[1],&args[2],w,h,false)
    }
    if args==["adts-strip"] {
        let input=read_bound(8191)?;
        let budget=MemoryBudget::new(8191);
        let source=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,&input)?,Default::default(),Default::default())?;
        let mut session=fm_r03_draft::bsf::BsfCatalog::new()?.open("aac_adtstoasc",StreamId(0),Epoch(0))?;
        let transformed=session.transform(&source)?;
        let asc=transformed.new_config.ok_or_else(||state("missing initial ASC"))?;
        let mut out=asc.to_vec();out.extend_from_slice(transformed.packet.payload().as_slice());session.finish()?;return Ok(out)
    }
    if (args.len()==5 && args[0]=="alac-decode") || (args.len()==4 && args[0]=="alac-encode") {
        use fm_r03_draft::alac;
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad channels"))?;
        let direction=if args[0]=="alac-encode"{Direction::Encode}else{Direction::Decode};
        let pts=args.last().ok_or_else(||invalid("missing PTS"))?.parse::<i64>().map_err(|_|invalid("bad PTS"))?;
        alac::channel_layout(channels)?;
        let input=read_bound(alac::MAX_CODED_BYTES+40)?;
        let prefix=input.get(..4).ok_or_else(||invalid("missing ALAC cookie length"))?;
        let n=u32::from_be_bytes(prefix.try_into().map_err(|_|invalid("ALAC cookie length"))?) as usize;
        if !matches!(n,24|36){return Err(invalid("wrong ALAC cookie size"));}
        let extra=input.get(4..4+n).ok_or_else(||invalid("truncated ALAC cookie"))?;
        let data=input.get(4+n..).ok_or_else(||invalid("missing ALAC packet"))?;
        let (sample_id,lane_bytes)=match extra[if n==24{5}else{17}]{16=>(SampleId::S16Le,2),24=>(SampleId::S24Le,3),32=>(SampleId::S32Le,4),_=>return Err(unsupported("unsupported ALAC cookie sample depth"))};
        let frames=if direction==Direction::Decode{args[3].parse::<usize>().map_err(|_|invalid("bad frames"))?}else{
            if data.len()%(usize::from(channels)*lane_bytes)!=0{return Err(invalid("incomplete ALAC PCM"));}data.len()/(usize::from(channels)*lane_bytes)
        };
        if frames==0||frames>alac::MAX_FRAMES{return Err(invalid("ALAC fixture frame count limit"));}
        let budget=MemoryBudget::new(2*1024*1024);
        let base=TimeBase::new(1,rate)?;
        let stream=StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Audio,"alac",StreamOptions{
            time_base:Some(base),extradata:Some(SharedBytes::copy_from_slice(&budget,extra)?),params:Some(CodecParams{
                media:MediaParams::Audio(AudioParams{sample_rate_hz:Some(rate),channels:Some(channels),
                sample_id:Some(sample_id),packing:Some(SamplePacking::Interleaved)}),coding:Default::default()}),..Default::default()})?;
        let cfg=OpenConfig::new(stream,direction,BackendPolicy::Exact(Provider::NativeRust),1)?;
        let cat=catalog(&budget)?;
        let pts=Some(Timestamp::new(pts,base));let duration=Some(Timestamp::new(frames as i64,base));
        match cat.select(&cfg)?.open()?.instance {
            Instance::Decode(mut dec)=>{
                let p=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,data)?,PacketHeader{pts,duration,..Default::default()},Default::default())?;
                accepted(dec.push(p))?;dec.finish()?;
                let PullOutcome::Item(frame)=dec.pull()? else{return Err(state("missing ALAC frame"));};
                fm_core::stream_contract::validate_frame_against_stream(cfg.stream(),&frame)?;
                if frame.pts()!=pts||frame.duration()!=duration{return Err(state("ALAC timing mismatch"));}
                let Frame::Audio(a)=frame else{return Err(state("ALAC not audio"));};
                if a.desc().samples_per_channel!=frames||!matches!(dec.pull()?,PullOutcome::Eof){return Err(state("ALAC frame count or drain mismatch"));}
                return Ok(a.bytes().to_vec())
            }
            Instance::Encode(mut enc)=>{
                let f=Frame::Audio(AudioFrame::with_typed_annotations(StreamId(0),Epoch(0),pts,
                    AudioDesc{rate,channels:alac::channel_layout(channels)?,samples_per_channel:frames,packing:PcmLayout::Interleaved},
                    sample_id,SharedBytes::copy_from_slice(&budget,data)?,FrameAnnotations::new(duration,Default::default())?)?);
                accepted(enc.push(f))?;enc.finish()?;
                let PullOutcome::Item(packet)=enc.pull()? else{return Err(state("missing encoded ALAC packet"));};
                if packet.pts()!=pts||packet.duration()!=duration||!matches!(enc.pull()?,PullOutcome::Eof){return Err(state("ALAC encode timing/drain mismatch"));}
                return Ok(packet.payload().as_slice().to_vec())
            }
        }
    }
    if args.len()==3 && args[0]=="pgs-color-decode50" {
        let pts=args[1].parse::<i64>().map_err(|_|invalid("bad PGS PTS"))?;
        let duration=args[2].parse::<i64>().map_err(|_|invalid("bad PGS duration"))?;
        return fm_r03_draft::pgs_decode49::fixture_color(pts,duration,&read_bound(512<<10)?);
    }
    if args.len()==3 && args[0]=="pgs-decode49" {
        let pts=args[1].parse::<i64>().map_err(|_|invalid("bad PGS PTS"))?;
        let duration=args[2].parse::<i64>().map_err(|_|invalid("bad PGS duration"))?;
        return fm_r03_draft::pgs_decode49::fixture(pts,duration,&read_bound(512<<10)?);
    }
    if args.len()==4 && matches!(args[0].as_str(),"subtitle-encode"|"subtitle-decode") {
        let pts=args[2].parse::<i64>().map_err(|_|invalid("bad subtitle PTS"))?;
        let duration=args[3].parse::<i64>().map_err(|_|invalid("bad subtitle duration"))?;
        let direction=if args[0]=="subtitle-encode"{Direction::Encode}else{Direction::Decode};
        let data=read_bound(fm_core::subtitle::MAX_TEXT_BYTES)?;
        return fm_r03_draft::text_subtitle::fixture(&args[1],direction,pts,duration,&data)
    }
    if args.len()==5 && args[0]=="tta-decode" {
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad channels"))?;
        let frames=args[3].parse::<usize>().map_err(|_|invalid("bad frames"))?;
        let pts=args[4].parse::<i64>().map_err(|_|invalid("bad PTS"))?;
        if frames==0||frames>65536{return Err(invalid("TTA fixture frame count limit"));}
        return run_codec("decode","tta",rate,channels,pts,Some(frames))
    }
    if args.len()==4 && args[0]=="tta-encode" {
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad PTS"))?;
        return run_codec("encode","tta",rate,channels,pts,None)
    }
    if args.len()==3 && matches!(args[0].as_str(),"mpeg2-dump-extra"|"mpeg2-remove-extra") {
        use fm_r03_draft::mpeg2_extra::Frequency;
        let frequency=match args[1].as_str(){"key"=>Frequency::Keyframes,"all"=>Frequency::All,_=>return Err(invalid("bad dump_extra frequency"))};
        let key=match args[2].as_str(){"0"=>false,"1"=>true,_=>return Err(invalid("bad key flag"))};
        let input=read_bound(fm_r03_draft::MAX_CODED_VIDEO_BYTES)?;
        let len=input.get(..4).ok_or_else(||invalid("missing config length"))?;
        let n=u32::from_be_bytes(len.try_into().map_err(|_|invalid("config length"))?) as usize;
        let end=4usize.checked_add(n).ok_or_else(||invalid("config length overflow"))?;
        let config=input.get(4..end).ok_or_else(||invalid("truncated config"))?;
        let sample=input.get(end..).ok_or_else(||invalid("missing sample"))?;
        let budget=MemoryBudget::new(64*1024*1024);
        let source=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,sample)?,PacketHeader{flags:fm_core::packet::PacketFlags{key,..Default::default()},..Default::default()},Default::default())?;
        if args[0]=="mpeg2-remove-extra" {
            let mut b=fm_r03_draft::bsf::BsfCatalog::new()?.open_remove_extra("remove_extra",config,frequency,budget,StreamId(0),Epoch(0))?;
            let packet=b.transform(&source)?;b.finish()?;return Ok(packet.payload().as_slice().to_vec())
        }
        let mut b=fm_r03_draft::bsf::BsfCatalog::new()?.open_dump_extra("dump_extra",config,frequency,budget,StreamId(0),Epoch(0))?;
        let packet=b.transform(&source)?;b.finish()?;return Ok(packet.payload().as_slice().to_vec())
    }
    if (args.len()==1||args.len()==2) && matches!(args[0].as_str(),"mp1-parse"|"mp2-parse"|"mp3-parse") {
        use fm_r03_draft::mpeg_audio::MpegLayer;
        use fm_core::cancellation::CancellationSource;
        let input=read_bound(16*1024*1024)?;
        let token=CancellationSource::new(None).token();
        let layer=match args[0].as_str(){"mp1-parse"=>MpegLayer::I,"mp2-parse"=>MpegLayer::II,_=>MpegLayer::III};
        let chunk=if args.len()==2{args[1].parse::<usize>().map_err(|_|invalid("bad MPEG audio chunk"))?}else{17};
        if !(1..=65536).contains(&chunk){return Err(invalid("MPEG audio chunk outside 1..65536"));}
        let mut parser=fm_r03_draft::parser::ParserCatalog::new()?.open_mpegaudio("mpegaudio",StreamId(0),Epoch(0),Some(0),MemoryBudget::new(4096),layer)?;
        let mut p=0;let mut output=String::new();
        while p<input.len(){
            let end=(p+chunk).min(input.len());
            let fed=parser.feed(&input[p..end],&token)?;
            p+=fed.consumed;
            match parser.pull(&token)? {
                PullOutcome::Item(frame)=>{use std::fmt::Write;let h=frame.header;let pkt=frame.packet;writeln!(&mut output,"{} {} {} {} {} {}",h.frame_bytes,h.sample_rate,h.channels,h.samples_per_frame,pkt.pts().ok_or_else(||state("unknown MPEG audio PTS"))?.ticks(),pkt.duration().ok_or_else(||state("unknown MPEG audio duration"))?.ticks()).map_err(|_|state("format MPEG audio record"))?;},
                PullOutcome::NeedInput if fed.consumed>0=>{},
                _=>return Err(state("MPEG audio parser failed to progress")),
            }
        }
        parser.finish(&token)?;
        if !matches!(parser.pull(&token)?,PullOutcome::Eof){return Err(state("MPEG audio parser missing EOF"));}
        return Ok(output.into_bytes())
    }
    if args.len()==5 && matches!(args[0].as_str(),"flac24-decode"|"flac32-decode") {
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad channels"))?;
        let frames=args[3].parse::<usize>().map_err(|_|invalid("bad frame count"))?;
        let pts=args[4].parse::<i64>().map_err(|_|invalid("bad PTS"))?;
        if frames==0||frames>fm_r03_draft::MAX_FLAC_BLOCK_FRAMES{return Err(invalid("FLAC high-depth fixture frame count limit"));}
        let (sample,lane)=if args[0]=="flac32-decode"{(SampleId::S32Le,4)}else{(SampleId::S24Le,3)};
        return run_codec_typed("decode","flac",rate,channels,pts,Some(frames),sample,lane)
    }
    if args.len()==4 && matches!(args[0].as_str(),"flac24-encode"|"flac32-encode") {
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad PTS"))?;
        let (sample,lane)=if args[0]=="flac32-encode"{(SampleId::S32Le,4)}else{(SampleId::S24Le,3)};
        return run_codec_typed("encode","flac",rate,channels,pts,None,sample,lane)
    }
    if args.len()==5 && args[0]=="flac-decode" {
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad channels"))?;
        let frames=args[3].parse::<usize>().map_err(|_|invalid("bad frames"))?;
        let pts=args[4].parse::<i64>().map_err(|_|invalid("bad PTS"))?;
        if frames==0||frames>fm_r03_draft::MAX_FLAC_BLOCK_FRAMES{return Err(invalid("FLAC fixture frame count limit"));}
        return run_codec("decode","flac",rate,channels,pts,Some(frames))
    }
    if args.len()==4 && args[0]=="flac-encode" {
        let rate=args[1].parse::<u32>().map_err(|_|invalid("bad rate"))?;
        let channels=args[2].parse::<u16>().map_err(|_|invalid("bad channels"))?;
        let pts=args[3].parse::<i64>().map_err(|_|invalid("bad PTS"))?;
        return run_codec("encode","flac",rate,channels,pts,None)
    }
    if args.len()==5&&matches!(args[1].as_str(),"adpcm_adx"|"adpcm_argo")&&matches!(args[0].as_str(),"encode"|"decode"){
        let rate=args[2].parse::<u32>().map_err(|_|invalid("bad ADX rate"))?;
        let channels=args[3].parse::<u16>().map_err(|_|invalid("bad ADX channels"))?;
        let pts=args[4].parse::<i64>().map_err(|_|invalid("bad ADX PTS"))?;
        return run_codec(&args[0],&args[1],rate,channels,pts,None)
    }
    if args.len()!=4{return Err(invalid("usage: fm-codec-fixture catalog | adts-strip | encode/decode CODEC RATE CHANNELS"));}
    let rate=args[2].parse::<u32>().map_err(|_|invalid("bad rate"))?;
    let channels=args[3].parse::<u16>().map_err(|_|invalid("bad channels"))?;
    run_codec(&args[0],&args[1],rate,channels,0,None)
}
fn main(){
    match run(&std::env::args().skip(1).collect::<Vec<_>>()){
        Ok(b)=>{let mut out=io::stdout().lock();if out.write_all(&b).and_then(|_|out.flush()).is_err(){std::process::exit(1)}},
        Err(e)=>{eprintln!("{e}");std::process::exit(1)}
    }
}
