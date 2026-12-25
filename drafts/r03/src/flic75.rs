//! FLIC/FLC truecolor 24-bit BGR independent frames.
//! Frame chunk 0xF1FA with exactly one full-raster BLACK, COPY/DTA_COPY,
//! BYTE_RUN (byte counts) or DTA_BRUN (pixel counts) chunk. No palette,
//! delta, BMP-like row reversal, metadata or partial reference updates.
//! Format specification: https://compuphase.com/flic.htm
//! COPY row alignment (even pixel width) verified by the FFmpeg9.1 oracle.
use crate::video::VideoShape;
use fm_core::{ErrorKind,MediaError,Result,layout::PixelId};
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"FLIC truecolor frame or chunk bounds")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"FLIC allocation or input bound")}
fn le16(b:&[u8])->u16{u16::from_le_bytes([b[0],b[1]])}
fn le32(b:&[u8])->u32{u32::from_le_bytes([b[0],b[1],b[2],b[3]])}
pub fn supported(s:VideoShape)->bool{s.format==PixelId::Bgr24&&s.bytes().is_ok()}
pub fn valid_header(s:VideoShape,header:&[u8])->bool{
 supported(s)&&header.len()==128&&le32(header)>=128&&matches!(le16(&header[4..]),0xaf12|0xaf44)&&le16(&header[6..])!=0&&u32::from(le16(&header[8..]))==s.width&&u32::from(le16(&header[10..]))==s.height&&le16(&header[12..])==24
}
fn take<'a>(input:&mut &'a[u8],n:usize)->Result<&'a[u8]>{let b=input.get(..n).ok_or_else(bad)?;*input=&input[n..];Ok(b)}
pub fn decode(s:VideoShape,wire:&[u8])->Result<Vec<u8>>{
 if !supported(s){return Err(bad())}if wire.len()>crate::MAX_CODED_VIDEO_BYTES{return Err(cap())}
 let frame=wire.get(..16).ok_or_else(bad)?;
 if le32(frame)as usize!=wire.len()||le16(&frame[4..])!=0xf1fa||le16(&frame[6..])!=1||frame[10..].iter().any(|&b|b!=0){return Err(bad())}
 let mut chunk=&wire[16..];let header=take(&mut chunk,6)?;
 if le32(header)as usize!=wire.len()-16{return Err(bad())}
 let typ=le16(&header[4..]);let row=s.width as usize*3;let total=s.bytes()?;
 let mut out=Vec::new();out.try_reserve_exact(total).map_err(|_|cap())?;out.resize(total,0);
 match typ{
  13=>{if !chunk.is_empty(){return Err(bad())}}
  16|26=>{
   let stride=(s.width as usize).div_ceil(2)*6;
   if chunk.len()!=stride*s.height as usize{return Err(bad())}
   for(dst,src)in out.chunks_exact_mut(row).zip(chunk.chunks_exact(stride)){dst.copy_from_slice(&src[..row]);}
  }
  15|25=>{
   let step=if typ==25{3}else{1};let body_len=chunk.len();
   for dst in out.chunks_exact_mut(row){
    let _row_packet_hint=take(&mut chunk,1)?[0];
    let mut x=0usize;
    while x<row{
     let opcode=take(&mut chunk,1)?[0]as i8;
     if opcode==0{return Err(bad())}
     let run=usize::from(opcode.unsigned_abs())*step;
     let end=x.checked_add(run).ok_or_else(bad)?;let target=dst.get_mut(x..end).ok_or_else(bad)?;
     if opcode>0{
      let pixel=take(&mut chunk,step)?;
      for part in target.chunks_exact_mut(step){part.copy_from_slice(pixel)}
     }else{target.copy_from_slice(take(&mut chunk,run)?);}
     x=end;
    }
   }
   if !chunk.is_empty()&&!(body_len%2==0&&chunk==[0]){return Err(bad())}
  }
  _=>return Err(bad())
 }
 Ok(out)
}
#[test]fn full_pixel_run_and_extent(){
 let s=VideoShape{width:3,height:1,format:PixelId::Bgr24};
 let mut b=vec![0;22];b[4..6].copy_from_slice(&0xf1fau16.to_le_bytes());b[6]=1;b[20]=25;
 b.extend_from_slice(&[2,2,1,2,3,255,4,5,6]);
 let n=b.len();b[..4].copy_from_slice(&(n as u32).to_le_bytes());b[16..20].copy_from_slice(&((n-16)as u32).to_le_bytes());
 assert_eq!(decode(s,&b).unwrap(),[1,2,3,1,2,3,4,5,6]);
 assert!(decode(s,&b[..n-1]).is_err());b[23]=0;assert!(decode(s,&b).is_err());
}
