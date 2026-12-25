//! VC-2 HQ independent progressive 25fps pictures, native Rust backend
//! oxideav-dirac 0.0.9. Fixed reversible Haar0 depth-2 default quant
//! matrix, qindex 0, limited-range 8/10/12-bit YUV. Independent sequence
//! header + auxiliary user bytes + HQ picture + EOS; no rate control,
//! sequence continuation, inter-picture syntax, metadata or window claim.
use crate::video::VideoShape;use fm_core::{ErrorKind,MediaError,Result};#[cfg(test)]use fm_core::layout::PixelId;
use oxideav_dirac::{encoder::{EncoderParams,make_minimal_sequence_with_signal_range,encode_sequence_header,encode_hq_intra_picture,encode_hq_intra_picture_u16,write_parse_info},video_format::{ChromaFormat,SignalRange},wavelet::WaveletFilter};
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"VC-2 HQ encoder frame/shape")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"VC-2 HQ encoder bounds")}
fn spec(s:VideoShape)->Option<(ChromaFormat,u32)>{
 if s.width>1280||s.height>720{return None}
 crate::vc2_hq65::spec(s)
}
pub fn supported(s:VideoShape)->bool{spec(s).is_some()}
pub fn encode(s:VideoShape,raw:&[u8])->Result<Vec<u8>>{
 let(chroma,depth)=spec(s).ok_or_else(bad)?;if raw.len()!=s.bytes()?{return Err(bad())}
 let range=match depth{8=>SignalRange::PRESET_8BIT_VIDEO,10=>SignalRange::PRESET_10BIT_VIDEO,12=>SignalRange::PRESET_12BIT_VIDEO,_=>return Err(bad())};
 let mut seq=make_minimal_sequence_with_signal_range(s.width,s.height,chroma,range);
 // Level 3 mirrors the qualified FFmpeg custom-format envelope; no
 // normative level-compliance claim is made for arbitrary dimensions.
 seq.parse_parameters.level=3;
 let mut params=EncoderParams::default_hq(WaveletFilter::Haar0,2);
 params.slices_x=s.width.div_ceil(32);params.slices_y=s.height.div_ceil(32);
 params.slice_size_scaler=32;
 if params.slices_x*params.slices_y>1024{return Err(cap())}
 let n=(seq.luma_width*seq.luma_height)as usize;let c=(seq.chroma_width*seq.chroma_height)as usize;
 let pic=if depth==8{
  if raw.len()!=n+2*c{return Err(bad())}
  std::panic::catch_unwind(||encode_hq_intra_picture(&seq,&params,0,&raw[..n],&raw[n..n+c],&raw[n+c..])).map_err(|_|bad())?
 }else{
  let mut vals=Vec::new();vals.try_reserve_exact(n+2*c).map_err(|_|cap())?;
  for b in raw.chunks_exact(2){let v=u16::from_le_bytes([b[0],b[1]]);if u32::from(v)>=(1<<depth){return Err(bad())}vals.push(v)}
  if vals.len()!=n+2*c{return Err(bad())}
  std::panic::catch_unwind(||encode_hq_intra_picture_u16(&seq,&params,0,&vals[..n],&vals[n..n+c],&vals[n+c..])).map_err(|_|bad())?
 };
 let sh=encode_sequence_header(&seq);let aux=b"\x01Ferrum Media";
 let mut out=Vec::new();let total=52+sh.len()+aux.len()+pic.len();if total>8*1024*1024{return Err(cap())}out.try_reserve_exact(total).map_err(|_|cap())?;
 let sn=(13+sh.len())as u32;let an=(13+aux.len())as u32;let pn=(13+pic.len())as u32;
 write_parse_info(&mut out,0,sn,0);out.extend_from_slice(&sh);
 write_parse_info(&mut out,0x20,an,sn);out.extend_from_slice(aux);
 write_parse_info(&mut out,0xe8,pn,an);out.extend_from_slice(&pic);
 write_parse_info(&mut out,0x10,13,pn);
 // Verify encoder output passes existing strict decode admission including
 // component/slice extents, coefficient limits and exact q0 reconstruction.
 if crate::vc2_hq65::decode(s,&out)?!=raw{return Err(bad())}Ok(out)
}
#[cfg(test)]mod tests{use super::*;#[test]fn qzero_full_values(){let s=VideoShape{width:32,height:24,format:PixelId::Yuv420p8};let b:Vec<_>=(0..s.bytes().unwrap()).map(|i|(i*73+17)as u8).collect();let p=encode(s,&b).unwrap();assert_eq!(crate::vc2_hq65::decode(s,&p).unwrap(),b);}}
#[cfg(test)]#[test]fn catalog_rejects_other_clocks_and_durations(){
 use fm_core::{Epoch,StreamId,StreamDesc,MemoryBudget,TimeBase,Timestamp,SharedBytes};
 use fm_core::params::{CodecParams,CodedSize,VideoParams,MediaParams,FrameRate};
 use fm_core::stream::StreamOptions;
 use fm_core::provider::{Direction,OpenConfig,BackendPolicy,Instance};
 use fm_core::registry::{MediaKind,Provider};
 use fm_core::codec::Encoder;
 let s=VideoShape{width:16,height:16,format:PixelId::Yuv420p8};let b=MemoryBudget::new(1024*1024);let cat=crate::catalog(&b).unwrap();
 let cfg=|rate:u32,nominal:u32|OpenConfig::new(StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Video,"dirac",StreamOptions{time_base:Some(TimeBase::new(1,rate).unwrap()),params:Some(CodecParams{media:MediaParams::Video(VideoParams{coded:Some(CodedSize{width:s.width,height:s.height}),pixel_id:Some(s.format),nominal_fps:FrameRate::new(nominal,1).ok()}),coding:Default::default()}),..Default::default()}).unwrap(),Direction::Encode,BackendPolicy::Exact(Provider::NativeRust),1).unwrap();
 assert!(cat.select(&cfg(30,25)).is_err());assert!(cat.select(&cfg(25,30)).is_err());
 let valid=cfg(25,25);let slot=cat.select(&valid).unwrap();assert_eq!(slot.capability().id(),"native.dirac.encode");
 let Instance::Encode(mut e)=slot.open().unwrap().instance else{panic!()};let clock=TimeBase::new(1,25).unwrap();let raw=vec![0;s.bytes().unwrap()];
 let f=crate::video::canonical_frame(s,"dirac",StreamId(0),Epoch(0),Some(Timestamp::new(0,clock)),Some(Timestamp::new(2,clock)),SharedBytes::copy_from_slice(&b,&raw).unwrap()).unwrap();assert!(e.push(f).is_err());
}

#[cfg(test)]
#[test]
fn hq12_preserves_low_bits_and_rejects_noncanonical_words() {
    for format in [PixelId::Yuv420p12Le, PixelId::Yuv444p12Le] {
        let s = VideoShape { width: 32, height: 24, format };
        let mut raw = vec![0; s.bytes().unwrap()];
        for (i,word) in raw.chunks_exact_mut(2).enumerate() {
            word.copy_from_slice(&((i as u16).wrapping_mul(47) & 4095).to_le_bytes());
        }
        let packet = encode(s, &raw).unwrap();
        assert_eq!(crate::vc2_hq65::decode(s, &packet).unwrap(), raw);
        let wrong = VideoShape { format: PixelId::Yuv420p10Le, ..s };
        assert!(crate::vc2_hq65::decode(wrong, &packet).is_err());
        raw[..2].copy_from_slice(&4096u16.to_le_bytes());
        assert!(encode(s,&raw).is_err());
    }
}
