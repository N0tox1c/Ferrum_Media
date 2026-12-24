//! Strict independent whole-intra H.261 QCIF/CIF, no inter, skips,
//! missing macroblocks, still-image Annex D or rate-control claims.
use crate::video::VideoShape;
use fm_core::{layout::PixelId,ErrorKind,MediaError,Result};
use oxideav_core::bits::BitReader;
use oxideav_h261::{picture::{SourceFormat,parse_picture_header},gob::{parse_gob_header,qcif_gob_origin_luma,cif_gob_origin_luma},mb::{Picture,MbContext,decode_mba_diff,decode_macroblock},encoder::encode_intra_picture};
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"H261 complete independent intra picture")}
pub fn supported(s:VideoShape)->bool{s.format==PixelId::Yuv420p8&&matches!((s.width,s.height),(176,144)|(352,288))}
fn guard<T>(f:impl FnOnce()->oxideav_core::Result<T>)->Result<T>{std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).map_err(|_|bad())?.map_err(|_|bad())}
pub fn encode(s:VideoShape,b:&[u8])->Result<Vec<u8>>{
 if !supported(s)||b.len()!=s.bytes()?{return Err(bad());}let(w,h)=(s.width as usize,s.height as usize);let n=w*h;
 let fmt=if w==176{SourceFormat::Qcif}else{SourceFormat::Cif};let v=guard(||encode_intra_picture(fmt,&b[..n],w,&b[n..n+n/4],w/2,&b[n+n/4..],w/2,3,0))?;
 if v.len()>512*1024{return Err(bad());}Ok(v)
}
pub fn decode(b:&[u8],s:VideoShape)->Result<Vec<u8>>{
 if !supported(s)||b.len()<8||b.len()>512*1024{return Err(bad());}
 guard(||{
  use oxideav_core::Error;
  let invalid=||Error::invalid("H261 strict intra profile");
  let mut br=BitReader::new(b);let h=parse_picture_header(&mut br)?;
  if (h.width,h.height)!=(s.width,s.height)||!h.hi_res_off||h.split_screen||h.document_camera{return Err(invalid());}
  let mut pic=Picture::new(h.width as usize,h.height as usize);
  for &g in h.source_format.gob_numbers(){
   let mut pad=0;while br.bits_remaining()>=16&&br.peek_u32(16)?!=1&&pad<7{if br.read_u1()?!=0{return Err(invalid());}pad+=1;}
   let gh=parse_gob_header(&mut br)?;if gh.gn!=g{return Err(invalid());}
   let(x,y)=match h.source_format{SourceFormat::Qcif=>qcif_gob_origin_luma(g),SourceFormat::Cif=>cif_gob_origin_luma(g)};
   let mut q=gh.gquant as u32;let mut c=MbContext::reset();
   for mba in 1..=33{
    if decode_mba_diff(&mut br)?!=Some(1){return Err(invalid());}
    if br.peek_u32(4)?!=1&&br.peek_u32(7)?!=1{return Err(invalid());}
    decode_macroblock(&mut br,mba,x,y,&mut q,&mut c,&mut pic,None)?;
   }
  }
  if br.bits_remaining()>7{return Err(invalid());}
  while br.bits_remaining()>0{if br.read_u1()?!=0{return Err(invalid());}}
  let mut out=pic.y;out.extend(pic.cb);out.extend(pic.cr);Ok(out)
 })
}
#[cfg(test)]mod tests{use super::*;#[test]fn shape_and_extent(){let s=VideoShape{width:176,height:144,format:PixelId::Yuv420p8};let b=vec![128;s.bytes().unwrap()];let p=encode(s,&b).unwrap();assert_eq!(decode(&p,s).unwrap().len(),b.len());assert!(decode(&p[..p.len()/2],s).is_err());assert!(encode(s,&b[..b.len()-1]).is_err());}}
