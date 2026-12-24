//! Strict, canonical self-contained VVC IDR_N_LP decoder.
//! Only Wave29's emitted 64x64 10-bit 4:2:0 configuration is admitted:
//! exact VPS/SPS/PPS/PH and one layer-0, temporal-id-0 IDR NAL.
//! This is an actual entropy/pixel decoder using the pinned stream API,
//! not the upstream crate's placeholder registry decoder. No inter,
//! parameter changes, metadata, generic VVC profile/level or external-source
//! interoperability is claimed. Fixed parameter prefix is syntax, not pixels.
use crate::video::VideoShape;
use fm_core::{layout::PixelId,ErrorKind,MediaError,Result};
use oxideav_h266::{nal::find_start_code,reconstruct::PicturePlane,stream::StreamDecoder};
fn err(kind:ErrorKind,msg:&'static str)->MediaError{MediaError::new(kind,msg)}
const MAX_AU:usize=16*1024;
const PREFIX:&[u8]=&[
    0,0,0,1,0,0x71,0x10,0,0,3,2,0x5a,0x80,0,0x40,
    0,0,0,1,0,0x79,0,0x0c,0,0x82,4,0x11,0x88,0x0b,0x70,0xf4,0xc0,0xc0,0x41,0,0,0x80,
    0,0,0,1,0,0x81,0,0,0x41,2,8,0x98,0x60,0x80,
    0,0,0,1,0,0x99,0x88,0,0xb8,
    0,0,0,1,0,0x41,
];
pub fn supported(s:VideoShape)->bool{s.format==PixelId::Yuv420p10Le&&s.width==64&&s.height==64}
pub fn decode(input:&[u8],s:VideoShape)->Result<Vec<u8>>{
    if !supported(s){return Err(err(ErrorKind::Unsupported,"VVC canonical decoder geometry"))}
    if input.len()>MAX_AU{return Err(err(ErrorKind::ResourceLimit,"VVC canonical packet cap"))}
    if input.len()<PREFIX.len()+4||!input.starts_with(PREFIX)||
        find_start_code(input,PREFIX.len()).is_some(){
        return Err(err(ErrorKind::InvalidData,"VVC canonical one-IDR syntax"))
    }
    let out=std::panic::catch_unwind(||->Result<Vec<u8>>{
        let mut d=StreamDecoder::new();
        let mut picture=None;
        let mut multiple=false;
        d.decode_annex_b(input,&mut|p|{
            if picture.is_some(){multiple=true;}else{picture=Some(p);}
        }).map_err(|_|err(ErrorKind::InvalidData,"VVC IDR entropy decode failed"))?;
        let p=picture.ok_or_else(||err(ErrorKind::InvalidData,"VVC IDR missing reconstruction"))?;
        if multiple||!p.output_flag||p.crop!=(0,0,64,64)||p.chroma_format_idc!=1||p.bit_depth!=10||p.poc!=0{
            return Err(err(ErrorKind::InvalidData,"VVC IDR unexpected reconstruction"))
        }
        let mut bytes=Vec::with_capacity(s.bytes()?);
        for (plane,w,h) in [(p.frame.luma,64usize,64usize),(p.frame.cb,32,32),(p.frame.cr,32,32)]{
            append_plane(&mut bytes,&plane,w,h)?;
        }
        if bytes.len()!=s.bytes()?{return Err(err(ErrorKind::InvalidData,"VVC decoded extent"))}
        Ok(bytes)
    }).map_err(|_|err(ErrorKind::InvalidData,"VVC decode backend panic"))??;
    Ok(out)
}
fn append_plane(out:&mut Vec<u8>,p:&PicturePlane,w:usize,h:usize)->Result<()>{
    if (p.width,p.height,p.bit_depth)!=(w,h,10)||p.stride<w||p.stride.checked_mul(h)!=Some(p.samples.len()){
        return Err(err(ErrorKind::InvalidData,"VVC decoded plane geometry"))
    }
    for y in 0..h{
        for &v in &p.samples[y*p.stride..y*p.stride+w]{
            if v>1023{return Err(err(ErrorKind::InvalidData,"VVC decoded sample precision"))}
            out.extend_from_slice(&v.to_le_bytes());
        }
    }
    Ok(())
}
#[cfg(test)]mod tests{
    use super::*;
    #[test]fn canonical_decode_and_reject(){
        let s=VideoShape{width:64,height:64,format:PixelId::Yuv420p10Le};
        let raw=[0,2].repeat(s.bytes().unwrap()/2);
        let pkt=crate::vvc_encode29::encode(s,&raw).unwrap();
        assert!(pkt.starts_with(PREFIX));
        assert_eq!(decode(&pkt,s).unwrap(),raw);
        assert!(decode(&pkt[..PREFIX.len()+1],s).is_err());
        let mut wrong=pkt.clone();wrong[6]^=1;assert!(decode(&wrong,s).is_err());
        wrong=pkt.clone();wrong.extend_from_slice(&pkt);assert!(decode(&wrong,s).is_err());
        assert!(!supported(VideoShape{width:128,..s}));
    }
}
