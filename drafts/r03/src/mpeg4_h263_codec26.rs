//! Independent, bounded, intra-picture MPEG-4 Part 2 / H.263 software
//! codec adapters. Codec implementation from independently authored MIT
//! Rust dependencies oxideav-mpeg4video 0.1.8 and oxideav-h263 0.0.10.
//! No FFmpeg linkage or foreign decoder. Each packet/frame is independent;
//! no inter prediction, B-frame reorder, container/extradata or rate control.
use crate::video::VideoShape;
use fm_core::{layout::PixelId,ErrorKind,MediaError,Result};
use oxideav_mpeg4video::{decoder::Mpeg4VideoDecoder,compat::DecodeOptions,vol::AspectRatio};
use oxideav_mpeg4video::ivop_encode::{EncoderConfig,write_configuration_headers,FrameView,encode_i_vop};
use oxideav_h263::YuvFrame;
const CAP:usize=512*1024;
const QP:u8=5;
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn uns(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
fn limit(s:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,s)}

pub fn supported(codec:&str,s:VideoShape)->bool{
    s.format==PixelId::Yuv420p8&&match codec{
        "mpeg4"=>(16..=256).contains(&s.width)&&(16..=256).contains(&s.height)&&s.width%16==0&&s.height%16==0,
        "h263"=>matches!((s.width,s.height),(128,96)|(176,144)|(352,288)),
        _=>false,
    }
}
fn preflight(codec:&str,data:&[u8],s:VideoShape)->Result<()>{
    if !supported(codec,s){return Err(uns("MPEG4/H263 intra geometry"));}
    if data.is_empty()||data.len()>CAP{return Err(limit("MPEG4/H263 coded packet cap"));}
    let (w,h)=match codec{
        "mpeg4"=>crate::mpeg4_parser25::single_intra_geometry(data)?,
        "h263"=>crate::h263_parser25::single_intra_geometry(data)?,
        _=>return Err(uns("MPEG4/H263 codec")),
    };
    if (u32::from(w),u32::from(h))!=(s.width,s.height){return Err(bad("MPEG4/H263 in-band dimensions differ"));}
    Ok(())
}
pub fn decode(codec:&str,input:&[u8],s:VideoShape)->Result<Vec<u8>>{
    preflight(codec,input,s)?;
    // The dependency can panic on a malformed entropy stream. Do not let
    // an unwind escape the safe adapter/session API.
    std::panic::catch_unwind(||decode_inner(codec,input,s))
        .map_err(|_|bad("MPEG4/H263 codec rejected malformed picture"))?
}
fn decode_inner(codec:&str,input:&[u8],s:VideoShape)->Result<Vec<u8>>{
    let (w,h)=(s.width as usize,s.height as usize);
    let output=if codec=="h263"{
        let f=oxideav_h263::decode_picture_no_gob0_header(input,None,Default::default())
            .map_err(|_|bad("H263 intra reconstruction failed"))?;
        if (f.luma_width,f.luma_height)!=(w,h)||f.y.len()!=w*h||f.cb.len()!=w*h/4||f.cr.len()!=w*h/4{
            return Err(bad("H263 reconstructed geometry"));
        }
        [f.y,f.cb,f.cr].concat()
    }else{
        let mut d=Mpeg4VideoDecoder::with_options(DecodeOptions::ecosystem());
        // Parse and validate the full configuration before permitting the
        // dependency to allocate a reconstructed picture.
        let at=input.windows(4).position(|x|x==[0,0,1,0xb6]).ok_or_else(||bad("MPEG4 missing VOP"))?;
        if !d.decode(&input[..at]).map_err(|_|bad("MPEG4 VOL decode failed"))?.is_empty(){
            return Err(bad("MPEG4 pictures in configuration"));
        }
        let v=d.vol().ok_or_else(||bad("MPEG4 missing VOL"))?;
        if (usize::from(v.width),usize::from(v.height))!=(w,h)||v.aspect_ratio!=AspectRatio::Square||
            v.not_8_bit||v.bits_per_pixel!=8||v.quant_precision!=5||v.quant_type||
            v.interlaced||!v.obmc_disable||v.quarter_sample||v.data_partitioned||v.reversible_vlc||
            !v.complexity_estimation_disable||v.newpred_enable||v.reduced_resolution_vop_enable||v.scalability{
            return Err(uns("MPEG4 baseline progressive intra tools"));
        }
        let mut frames=d.decode(&input[at..]).map_err(|_|bad("MPEG4 intra reconstruction failed"))?;
        frames.extend(d.flush());
        if frames.len()!=1{return Err(bad("MPEG4 requires one reconstructed picture"));}
        let f=frames.pop().unwrap();
        if (f.width(),f.height())!=(w,h)||f.coding_type()!=oxideav_mpeg4video::VopCodingType::I||
            f.luma_samples().len()!=w*h||f.cb_samples().len()!=w*h/4||f.cr_samples().len()!=w*h/4{
            return Err(bad("MPEG4 reconstructed geometry"));
        }
        [f.luma_samples(),f.cb_samples(),f.cr_samples()].concat()
    };
    if output.len()!=s.bytes()?{return Err(bad("MPEG4/H263 reconstructed extent"));}
    Ok(output)
}
pub fn encode(codec:&str,s:VideoShape,input:&[u8])->Result<Vec<u8>>{
    if !supported(codec,s){return Err(uns("MPEG4/H263 intra geometry"));}
    if input.len()!=s.bytes()?{return Err(bad("MPEG4/H263 source extent"));}
    std::panic::catch_unwind(||encode_inner(codec,s,input))
        .map_err(|_|bad("MPEG4/H263 codec encode failure"))?
}
fn encode_inner(codec:&str,s:VideoShape,input:&[u8])->Result<Vec<u8>>{
    let (w,h)=(s.width as usize,s.height as usize);let n=w*h;
    let output=if codec=="h263"{
        let f=YuvFrame{y:input[..n].to_vec(),cb:input[n..n+n/4].to_vec(),cr:input[n+n/4..].to_vec(),luma_width:w,luma_height:h};
        oxideav_h263::encode_intra_picture(&f,QP,0).map_err(|_|bad("H263 intra encode failed"))?
    }else{
        let cfg=EncoderConfig{width:w as u16,height:h as u16,time_increment_resolution:25,..Default::default()};
        let mut bytes=write_configuration_headers(&cfg);
        let mut d=Mpeg4VideoDecoder::new();
        if !d.decode(&bytes).map_err(|_|bad("MPEG4 encoder config failed"))?.is_empty(){return Err(bad("MPEG4 config produced picture"));}
        let v=d.vol().ok_or_else(||bad("MPEG4 encoder missing VOL"))?;
        let view=FrameView{y:&input[..n],cb:&input[n..n+n/4],cr:&input[n+n/4..],width:w,height:h};
        let (unit,_)=encode_i_vop(v,&cfg,&view,0,0,u32::from(QP));
        bytes.extend(unit);bytes
    };
    preflight(codec,&output,s)?;
    Ok(output)
}
#[cfg(test)]
mod tests{
    use super::*;
    fn shape(c:&str)->VideoShape{let(w,h)=if c=="h263"{(128,96)}else{(64,48)};VideoShape{width:w,height:h,format:PixelId::Yuv420p8}}
    #[test]fn bounded_roundtrip_and_rejection(){
        for c in ["mpeg4","h263"]{
            let s=shape(c);let n=s.bytes().unwrap();let source=vec![112;n];
            let encoded=encode(c,s,&source).unwrap();
            let decoded=decode(c,&encoded,s).unwrap();
            assert_eq!(decoded.len(),source.len());
            assert!(decoded.iter().zip(&source).all(|(a,b)|a.abs_diff(*b)<=1),"lossy flat roundtrip exceeded one level");
            let mut merged=encoded.clone();merged.extend_from_slice(&encoded);
            assert!(decode(c,&merged,s).is_err());
            assert!(decode(c,&encoded[..encoded.len()/4],s).is_err());
            assert!(decode(c,&encoded,VideoShape{width:s.width+16,..s}).is_err());
            assert!(encode(c,s,&source[..n-1]).is_err());
            assert!(encode(c,VideoShape{width:7,..s},&source).is_err());
            assert!(decode(c,&vec![0;CAP+1],s).is_err());
        }
    }
}
