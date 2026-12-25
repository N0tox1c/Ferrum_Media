//! ATI VCR1 independent YUV410P8 frames. First 32 bytes contain
//! sixteen two-byte deltas; luma reconstruction is modulo 256.
//! Four-scanline group: four first-sample seeds, then one interleaved
//! luma/chroma row and three luma-only rows. Width divisible by 8,
//! height divisible by 4, exact coded extent; no invented padding.
//! Bit layout checked against public FFmpeg codec documentation:
//! https://ffmpeg.org/doxygen/9.0/vcr1_8c.html
//! No static proprietary tables: the complete delta table is carried
//! in each input frame. Decoder uses explicit nibble sequence and scanline
//! accumulation from each supplied seed.
use crate::video::VideoShape;
use fm_core::{ErrorKind,MediaError,Result,layout::PixelId};
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"VCR1 shape or packet extent")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"VCR1 allocation or packet bound")}
pub fn supported(s:VideoShape)->bool{s.format==PixelId::Yuv410p8&&s.width%8==0&&s.height%4==0&&s.bytes().is_ok()}
fn scanline(dst:&mut[u8],seed:u8,table:&[u8;16],codes:impl Iterator<Item=u8>){
 // The seed is already the first pixel. The first nibble does not
 // contribute a delta, subsequent symbols are modulo-256 differences.
 dst[0]=seed;let mut v=seed;
 for(p,c)in dst[1..].iter_mut().zip(codes.skip(1)){v=v.wrapping_add(table[usize::from(c)]);*p=v;}
}
fn nibbles(b:u8)->[u8;2]{[b&15,b>>4]}
pub fn decode(s:VideoShape,wire:&[u8])->Result<Vec<u8>>{
 if !supported(s){return Err(bad())}if wire.len()>crate::MAX_CODED_VIDEO_BYTES{return Err(cap())}
 let(w,h)=(s.width as usize,s.height as usize);let pixels=w*h;
 let group=4+w+3*w/2;let expected=32+group*(h/4);
 if wire.len()!=expected{return Err(bad())}
 let mut table=[0;16];
 for (i,p) in wire[..32].chunks_exact(2).enumerate(){table[i]=p[0];} // only the residue modulo 256 matters
 let mut out=Vec::new();let total=s.bytes()?;out.try_reserve_exact(total).map_err(|_|cap())?;out.resize(total,0);
 let(y,rest)=out.split_at_mut(pixels);let (u,v)=rest.split_at_mut(pixels/16);
 for (g,b) in wire[32..].chunks_exact(group).enumerate(){
  let row0=&b[4..4+w];let yc=&mut y[g*4*w..(g+1)*4*w];
  scanline(&mut yc[..w],b[0],&table,row0.chunks_exact(4).flat_map(|p|[p[2],p[0]].into_iter().flat_map(nibbles)));
  for(i,p) in row0.chunks_exact(4).enumerate(){u[g*w/4+i]=p[3];v[g*w/4+i]=p[1];}
  for (i,row) in b[4+w..].chunks_exact(w/2).enumerate(){
   scanline(&mut yc[(i+1)*w..(i+2)*w],b[i+1],&table,row.chunks_exact(4).flat_map(|p|[p[2],p[3],p[0],p[1]].into_iter().flat_map(nibbles)));
  }
 }
 Ok(out)
}
#[test]fn four_scanline_group_and_chroma(){
 let s=VideoShape{width:8,height:4,format:PixelId::Yuv410p8};
 let mut wire=Vec::new();for i in 0..16{wire.extend([i,0]);}wire.extend([10,20,30,40]);wire.extend(0..8);wire.extend(0..12);
 let raw=decode(s,&wire).unwrap();
 assert_eq!(raw,[10,10,10,10,16,16,20,20,20,20,23,23,23,23,24,24,30,30,37,37,41,41,46,46,40,40,51,51,59,59,68,68,3,7,1,5]);
 assert!(decode(s,&wire[..wire.len()-1]).is_err());
}
