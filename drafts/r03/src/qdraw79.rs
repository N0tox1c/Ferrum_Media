//! Apple QuickDraw PICT v2 DirectBitsRect packType 4 only.
//! Zero-origin rectangle, one 32-bit PixMap with 3 RGB or 4 ARGB
//! eight-bit components, no scaling, region, clipping or other opcodes.
//! Each scanline contains a BE16 compressed size and planar PackBits
//! samples. RGB24 or RGBA8 output; exact row lengths and picture end.
//! Width 63..4095 (rowBytes > 250 in FFmpeg9.1; 14-bit rowBytes).
//! Format constants checked against Apple QuickDraw documentation and
//! the public codec field descriptions:
//! https://ffmpeg.org/doxygen/trunk/qdrw_8c.html
use crate::video::VideoShape;
use fm_core::{ErrorKind,MediaError,Result,layout::PixelId};
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"QuickDraw DirectBitsRect packet extent or profile")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"QuickDraw allocation or packet limit")}
fn be16(b:&[u8])->u16{u16::from_be_bytes([b[0],b[1]])}
fn be32(b:&[u8])->u32{u32::from_be_bytes(b[..4].try_into().unwrap())}
fn take<'a>(p:&mut &'a[u8],n:usize)->Result<&'a[u8]>{let b=p.get(..n).ok_or_else(bad)?;*p=&p[n..];Ok(b)}
pub fn supported(s:VideoShape)->bool{matches!(s.format,PixelId::Rgb24|PixelId::Rgba8)&&(63..=4095).contains(&s.width)&&s.bytes().is_ok()}
fn rect(b:&[u8],s:VideoShape)->bool{b[..4]==[0;4]&&u32::from(be16(&b[4..]))==s.height&&u32::from(be16(&b[6..]))==s.width}
fn unpack(mut p:&[u8],dst:&mut[u8])->Result<()>{
 let mut at=0;
 while !p.is_empty(){
  let op=take(&mut p,1)?[0];let n=match op{0..=127=>usize::from(op)+1,129..=255=>257-usize::from(op),_=>return Err(bad())};
  let end=at+n;let target=dst.get_mut(at..end).ok_or_else(bad)?;
  if op<128{target.copy_from_slice(take(&mut p,n)?)}else{target.fill(take(&mut p,1)?[0]);}at=end;
 }
 if at!=dst.len(){return Err(bad())}Ok(())
}
pub fn decode(s:VideoShape,mut packet:&[u8])->Result<Vec<u8>>{
 if !supported(s){return Err(bad())}if packet.len()>crate::MAX_CODED_VIDEO_BYTES{return Err(cap())}
 let picture_len=packet.len();let head=take(&mut packet,40)?;
 let declared=usize::from(be16(head));if declared!=0&&declared!=picture_len{return Err(bad())}
 if !rect(&head[2..10],s)||head[10..16]!=[0,17,2,255,12,0] {return Err(bad())}
 // Extended header v2: version -2, resolution, source rectangle,
 // zero reserved long; also admit the conventional zeroed header
 // used by some QuickTime containers (no extra metadata asserted).
 if head[16..40]!=[0;24]&&
  (head[16..20]!=[255,254,0,0]||be32(&head[20..])!=72<<16||be32(&head[24..])!=72<<16||!rect(&head[28..36],s)||head[36..40]!=[0;4]){
  return Err(bad())
 }
 if take(&mut packet,2)?!=[0,154]{return Err(bad())}
 let d=take(&mut packet,68)?;let w=s.width as usize;let channels=if s.format==PixelId::Rgb24{3}else{4};
 if d[..4]!=[0;4]||be16(&d[4..])!=(0x8000|((4*w)as u16))||!rect(&d[6..14],s)||be16(&d[14..])!=0||be16(&d[16..])!=4||
  be32(&d[18..])!=0||be32(&d[22..])!=72<<16||be32(&d[26..])!=72<<16||be16(&d[30..])!=16||be16(&d[32..])!=32||
  usize::from(be16(&d[34..]))!=channels||be16(&d[36..])!=8||d[38..50]!=[0;12]||
  !rect(&d[50..58],s)||!rect(&d[58..66],s)||be16(&d[66..])!=0{return Err(bad())}
 let row=w*channels;let mut scratch=Vec::new();scratch.try_reserve_exact(row).map_err(|_|cap())?;scratch.resize(row,0);
 let total=s.bytes()?;let mut out=Vec::new();out.try_reserve_exact(total).map_err(|_|cap())?;
 for _ in 0..s.height{
  let compressed=usize::from(be16(take(&mut packet,2)?));if compressed==0||compressed>2*row{return Err(bad())}
  unpack(take(&mut packet,compressed)?,&mut scratch)?;
  for x in 0..w{if channels==3{out.extend([scratch[x],scratch[w+x],scratch[2*w+x]])}
   else{out.extend([scratch[w+x],scratch[2*w+x],scratch[3*w+x],scratch[x]])}}
 }
 if (picture_len-packet.len())%2!=0&&take(&mut packet,1)?!=[0]{return Err(bad())}
 if packet!=[0,255]||out.len()!=total{return Err(bad())}Ok(out)
}
#[test]fn exact_packbits_and_reject(){
 let mut b=[0;5];unpack(&[254,7,1,8,9],&mut b).unwrap();assert_eq!(b,[7,7,7,8,9]);
 for data in [&[128,0][..],&[253,7],&[254,7,2,8,9,10],&[254,7,1,8]]{assert!(unpack(data,&mut b).is_err());}
}
