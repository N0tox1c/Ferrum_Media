//! QuickTime 8BPS 24/32-bit planar PackBits. Independent frame, one
//! big-endian u16 row byte count per scanline in each R/G/B[/A] plane.
//! Output tight RGB24 or RGBA8; no palette mode, row padding, no-op
//! opcodes, or trailing bytes. Each encoded row must produce exactly width.
use crate::video::VideoShape;
use fm_core::{ErrorKind,MediaError,Result,layout::PixelId};
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"8BPS frame or row extent")}
fn limit()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"8BPS frame allocation")}
fn channels(s:VideoShape)->Option<usize>{s.bytes().ok()?;Some(match s.format{PixelId::Rgb24=>3,PixelId::Rgba8=>4,_=>return None})}
pub fn supported(s:VideoShape)->bool{channels(s).is_some()}
pub fn decode(s:VideoShape,wire:&[u8])->Result<Vec<u8>>{
 let planes=channels(s).ok_or_else(bad)?;let(w,h)=(s.width as usize,s.height as usize);
 if wire.len()>crate::MAX_CODED_VIDEO_BYTES{return Err(limit())}
 let nrows=planes*h;let mut pos=2*nrows;
 let table=wire.get(..pos).ok_or_else(bad)?;
 let mut out=Vec::new();let total=s.bytes()?;out.try_reserve_exact(total).map_err(|_|limit())?;out.resize(total,0);
 for (i,pair) in table.chunks_exact(2).enumerate(){
  let count=u16::from_be_bytes([pair[0],pair[1]])as usize;
  if count==0||count>w*2{return Err(bad())}
  let end=pos.checked_add(count).ok_or_else(bad)?;let row=wire.get(pos..end).ok_or_else(bad)?;pos=end;
  let plane=i/h;let y=i%h;let mut x=0usize;let mut k=0;
  while k<row.len(){
   let op=row[k];k+=1;
   let n=match op{0..=127=>usize::from(op)+1,129..=255=>257-usize::from(op),_=>return Err(bad())};
   if n>w-x{return Err(bad())}
   if op<128{
    let b=row.get(k..k+n).ok_or_else(bad)?;k+=n;
    for (j,&v) in b.iter().enumerate(){out[(y*w+x+j)*planes+plane]=v}
   }else{
    let v=*row.get(k).ok_or_else(bad)?;k+=1;
    for j in 0..n{out[(y*w+x+j)*planes+plane]=v}
   }
   x+=n;
  }
  if x!=w{return Err(bad())}
 }
 if pos!=wire.len(){return Err(bad())}Ok(out)
}
#[test]fn rows_planes_and_strict_extent(){
 let s=VideoShape{width:3,height:1,format:PixelId::Rgb24};
 let wire=[0,2,0,4,0,2,254,5,2,6,7,8,254,9];
 assert_eq!(decode(s,&wire).unwrap(),[5,6,9,5,7,9,5,8,9]);
 assert!(decode(s,&wire[..13]).is_err());let mut b=wire.to_vec();b[6]=128;assert!(decode(s,&b).is_err());b=wire.to_vec();b.push(0);assert!(decode(s,&b).is_err());
}
