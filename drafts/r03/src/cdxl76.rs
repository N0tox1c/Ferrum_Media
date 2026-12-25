//! Commodore CDXL independent video-only chunks with 32-byte big-endian
//! header. RGB24 chunky or 1..8-bit indexed MSB-first planes (plane order
//! or scanline order); standard 12-bit/custom 24-bit RGB palettes;
//! standard HAM6/HAM8 hold-and-modify. Output tight RGB24. No audio,
//! extensions, unknown flags, partial palettes or trailing bytes.
//! Header/format specification: https://mschordan.github.io/amiga/agablaster.html
//! Plane layout/flags and HAM behavior verified with FFmpeg9.1 synthetic
//! fixtures. No copied proprietary tables: colors are embedded in each packet.
use crate::video::VideoShape;
use fm_core::{ErrorKind,MediaError,Result,layout::PixelId};
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"CDXL video-only chunk extent or profile")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"CDXL allocation or packet limit")}
fn be16(b:&[u8])->u16{u16::from_be_bytes([b[0],b[1]])}
fn be32(b:&[u8])->u32{u32::from_be_bytes([b[0],b[1],b[2],b[3]])}
pub fn supported(s:VideoShape)->bool{s.format==PixelId::Rgb24&&s.bytes().is_ok()}
pub fn decode(s:VideoShape,wire:&[u8])->Result<Vec<u8>>{
 if !supported(s){return Err(bad())}if wire.len()>crate::MAX_CODED_VIDEO_BYTES{return Err(cap())}
 let h=wire.get(..32).ok_or_else(bad)?;
 if h[0]>1||be32(&h[2..])as usize!=wire.len()||be32(&h[10..])==0||u32::from(be16(&h[14..]))!=s.width||u32::from(be16(&h[16..]))!=s.height||h[18]!=0||h[22..].iter().any(|&v|v!=0){return Err(bad())}
 let (kind,mode)=(h[0],h[1]);let bpp=usize::from(h[19]);let plen=usize::from(be16(&h[20..]));let total=s.bytes()?;
 let (w,h)=(s.width as usize,s.height as usize);let mut out=Vec::new();out.try_reserve_exact(total).map_err(|_|cap())?;
 if mode==0x20{
  if bpp!=24||plen!=0||wire.len()!=32+total{return Err(bad())}
  out.extend_from_slice(&wire[32..]);return Ok(out)
 }
 if !matches!(mode,0|1|0x80|0x81)||!(1..=8).contains(&bpp){return Err(bad())}
 let ham=mode&1!=0;let interleaved=mode&0x80!=0;
 if ham&&(kind!=1||!matches!(bpp,6|8)){return Err(bad())}
 let entries=1usize<<(if ham{bpp-2}else{bpp});let color_bytes=if kind==1{2}else{3};
 if plen!=entries*color_bytes{return Err(bad())}
 let stride=w.div_ceil(16)*2;let picture_size=stride*h*bpp;
 if wire.len()!=32+plen+picture_size{return Err(bad())}
 let mut palette=[[0;3];256];
 for (i,p) in wire[32..32+plen].chunks_exact(color_bytes).enumerate(){
  palette[i]=if kind==0{[p[0],p[1],p[2]]}else{
   let v=be16(p);if v&0xf000!=0{return Err(bad())}
   [((v>>8)&15)as u8*17,((v>>4)&15)as u8*17,(v&15)as u8*17]
  };
 }
 let body=&wire[32+plen..];
 for y in 0..h{
  let mut hold=palette[0];
  for x in 0..w{
   let mut index=0usize;
   for plane in 0..bpp{
    let line=if interleaved{y*bpp+plane}else{plane*h+y};
    let byte=body[line*stride+x/8];
    index|=usize::from((byte>>(7-x%8))&1)<<plane;
   }
   if !ham{out.extend_from_slice(&palette[index]);continue}
   let arg=index&(entries-1);
   match index/(entries){
    0=>hold=palette[arg],
    op=>{
     let c=match op{1=>2,2=>0,3=>1,_=>return Err(bad())};
     hold[c]=if bpp==6{arg as u8*17}else{((arg as u8)<<2)|(hold[c]&3)};
    }
   }
   out.extend_from_slice(&hold);
  }
 }
 Ok(out)
}
#[test]fn indexed_planes_and_ham_hold(){
 let s=VideoShape{width:3,height:1,format:PixelId::Rgb24};
 let mut p=vec![0;38];p[0]=1;p[2..6].copy_from_slice(&38u32.to_be_bytes());p[10..14].copy_from_slice(&1u32.to_be_bytes());p[14..16].copy_from_slice(&3u16.to_be_bytes());p[16..18].copy_from_slice(&1u16.to_be_bytes());p[19]=1;p[20..22].copy_from_slice(&4u16.to_be_bytes());
 p[34..36].copy_from_slice(&0x0f12u16.to_be_bytes());p[36]=0xa0;
 assert_eq!(decode(s,&p).unwrap(),[255,17,34,0,0,0,255,17,34]);
 p[34]=0xff;assert!(decode(s,&p).is_err());
}
