//! CamStudio CSCD LZO1X keyframe, 24-bit BGR bottom-up DWORD-aligned rows.
//! Independent LZO token parser, exact size and terminator, no prior frame.
//! Rejects unsupported compression, delta pictures and noncanonical headers.
use crate::video::VideoShape;use fm_core::{ErrorKind,MediaError,Result};use fm_core::layout::PixelId;
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"CSCD extent/allocation")}
fn take<'a>(p:&mut &'a[u8],n:usize)->Result<&'a[u8]>{let(a,b)=p.split_at_checked(n).ok_or_else(||bad("LZO truncated token"))?;*p=b;Ok(a)}
fn byte(p:&mut &[u8])->Result<usize>{Ok(take(p,1)?[0]as usize)}
fn word(p:&mut &[u8])->Result<usize>{Ok(u16::from_le_bytes(take(p,2)?.try_into().unwrap())as usize)}
fn ext(p:&mut &[u8],base:usize,max:usize)->Result<usize>{let mut n=base;loop{let b=byte(p)?;if b==0{n+=255;if n>max{return Err(cap())}}else{return n.checked_add(b).filter(|x|*x<=max).ok_or_else(cap)}}}
fn literal(p:&mut &[u8],out:&mut Vec<u8>,n:usize,limit:usize)->Result<()>{if n>limit-out.len(){return Err(bad("LZO literal exceeds frame"))}out.extend_from_slice(take(p,n)?);Ok(())}
fn copy(out:&mut Vec<u8>,dist:usize,len:usize,limit:usize)->Result<()>{if dist==0||dist>out.len()||len>limit-out.len(){return Err(bad("LZO match extent"))}let start=out.len()-dist;let mut left=len;while left>0{let n=left.min(out.len()-start);out.extend_from_within(start..start+n);left-=n}Ok(())}
fn inflate(mut p:&[u8],expected:usize)->Result<Vec<u8>>{
 let mut out=Vec::new();out.try_reserve_exact(expected).map_err(|_|cap())?;
 let mut state=0;let mut t=byte(&mut p)?;
 if t>17{let n=t-17;literal(&mut p,&mut out,n,expected)?;state=n.min(4);t=byte(&mut p)?}
 loop{
  if t<16&&state==0{let n=if t==0{ext(&mut p,15,expected)?}else{t};literal(&mut p,&mut out,n+3,expected)?;state=4;t=byte(&mut p)?;continue}
  let (len,dist,trail)=if t>=64{((t>>5)+1,1+((t>>2)&7)+(byte(&mut p)?<<3),t&3)}
  else if t>=32{let n=if t&31==0{ext(&mut p,31,expected)?}else{t&31};let x=word(&mut p)?;(n+2,1+(x>>2),x&3)}
  else if t>=16{let n=if t&7==0{ext(&mut p,7,expected)?}else{t&7};let x=word(&mut p)?;let d=((t&8)<<11)+(x>>2);
   if d==0{if t!=17||x!=0||!p.is_empty()||out.len()!=expected{return Err(bad("LZO end marker/extent"))}return Ok(out)}
   (n+2,0x4000+d,x&3)
  }else if state==4{(3,2049+(t>>2)+(byte(&mut p)?<<2),t&3)}
  else{(2,1+(t>>2)+(byte(&mut p)?<<2),t&3)};
  copy(&mut out,dist,len,expected)?;literal(&mut p,&mut out,trail,expected)?;state=trail;t=byte(&mut p)?;
 }
}
fn shape(s:VideoShape)->Result<(usize,usize,usize)>{
 if s.format!=PixelId::Bgr24{return Err(bad("CSCD expects BGR24"))}let n=s.bytes()?;let row=s.width as usize*3;let stride=row.div_ceil(4)*4;let padded=stride*s.height as usize;
 if padded>crate::MAX_VIDEO_BYTES+4096{return Err(cap())}Ok((n,row,stride))
}
pub fn supported(s:VideoShape)->bool{shape(s).is_ok()}
pub fn decode(s:VideoShape,b:&[u8])->Result<Vec<u8>>{
 if b.get(..2)!=Some(&[1,0]){return Err(bad("CSCD requires LZO intra header 01 00"))}decode_residual(s,b)
}
pub(crate) fn decode_residual(s:VideoShape,b:&[u8])->Result<Vec<u8>>{
 let(n,row,stride)=shape(s)?;if b.len()>crate::MAX_CODED_VIDEO_BYTES{return Err(cap())}
 if !matches!(b.get(..2),Some([0,0]|[1,0])){return Err(bad("CSCD bounded LZO header"))}
 let data=inflate(&b[2..],stride*s.height as usize)?;
 let mut out=Vec::new();out.try_reserve_exact(n).map_err(|_|cap())?;
 for line in data.chunks_exact(stride).rev(){out.extend_from_slice(&line[..row])}Ok(out)
}
#[cfg(test)]mod tests{use super::*;#[test]fn lzo_match_overlap(){let b=[21,1,2,3,4,0x20,1,12,0,17,0,0];let out=inflate(&b,38).unwrap();assert_eq!(out,(0..38).map(|i|[1,2,3,4][i%4]).collect::<Vec<_>>());assert!(inflate(&b,37).is_err());}}
