//! VBLE lossless YUV420 intra, independent implementation from the public
//! description https://wiki.multimedia.cx/index.php?title=VBLE and synthetic
//! FFmpeg oracle probes. Planar residuals, unary widths LSB-first then values,
//! median of left, top and modular gradient; left resets each scanline.
//! Zero 32-bit prefix and canonical zero bit padding only.
use crate::video::VideoShape;use fm_core::{ErrorKind,MediaError,Result};use fm_core::layout::PixelId;
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"VBLE entropy/geometry")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"VBLE resource limit")}
fn shape(s:VideoShape)->Result<usize>{if s.format!=PixelId::Yuv420p8||s.width%2!=0||s.height%2!=0{return Err(bad())}let n=s.bytes()?;if 4+(n*17).div_ceil(8)>crate::MAX_CODED_VIDEO_BYTES{return Err(cap())}Ok(n)}
pub fn supported(s:VideoShape)->bool{shape(s).is_ok()}
fn predictor(out:&[u8],i:usize,w:usize)->u8{
 let left=if i%w==0{0}else{out[i-1]};if i<w{return left}
 let top=out[i-w];let corner=if i%w==0{top}else{out[i-w-1]};
 let gradient=left.wrapping_add(top).wrapping_sub(corner);gradient.clamp(left.min(top),left.max(top))
}
struct Reader<'a>{b:&'a[u8],i:usize}
impl Reader<'_>{fn bit(&mut self)->Result<u8>{let x=*self.b.get(self.i/8).ok_or_else(bad)?;let v=(x>>(self.i%8))&1;self.i+=1;Ok(v)}fn get(&mut self,n:u8)->Result<u8>{let mut v=0;for i in 0..n{v|=self.bit()?<<i}Ok(v)}}
struct Writer{out:Vec<u8>,acc:u8,n:u8}
impl Writer{fn new(capacity:usize)->Result<Self>{let mut out=Vec::new();out.try_reserve_exact(capacity).map_err(|_|cap())?;out.extend_from_slice(&[0;4]);Ok(Self{out,acc:0,n:0})}
 fn put(&mut self,v:u8,k:u8){for i in 0..k{self.acc|=((v>>i)&1)<<self.n;self.n+=1;if self.n==8{self.out.push(self.acc);self.acc=0;self.n=0}}}
 fn finish(mut self)->Vec<u8>{if self.n!=0{self.out.push(self.acc)}self.out}}
fn dims(s:VideoShape)->[(usize,usize);3]{let(w,h)=(s.width as usize,s.height as usize);[(w,h),(w/2,h/2),(w/2,h/2)]}
pub fn decode(s:VideoShape,b:&[u8])->Result<Vec<u8>>{
 let n=shape(s)?;if b.len()>crate::MAX_CODED_VIDEO_BYTES||b.get(..4)!=Some(&[0;4]){return Err(bad())}
 let mut r=Reader{b:&b[4..],i:0};let mut lens=Vec::new();lens.try_reserve_exact(n).map_err(|_|cap())?;
 for _ in 0..n{let mut k=0;while r.bit()?==0{k+=1;if k>8{return Err(bad())}}lens.push(k)}
 let mut out:Vec<u8>=Vec::new();out.try_reserve_exact(n).map_err(|_|cap())?;
 let mut start=0;
 for(w,h)in dims(s){for i in 0..w*h{
  let k=lens[start+i];let d=if k==0{0}else{let v=r.get(k)?;let mag=(1u8<<(k-1)).wrapping_add(v>>1);if v&1==0{mag.wrapping_neg()}else{mag}};
  let prev=predictor(&out[start..],i,w);out.push(prev.wrapping_add(d));
 }start+=w*h}
 if r.i.div_ceil(8)!=r.b.len(){return Err(bad())}
 while r.i<r.b.len()*8{if r.bit()?!=0{return Err(bad())}}
 Ok(out)
}
pub fn encode(s:VideoShape,raw:&[u8])->Result<Vec<u8>>{
 let n=shape(s)?;if raw.len()!=n{return Err(bad())}
 let mut symbols=Vec::new();symbols.try_reserve_exact(n).map_err(|_|cap())?;
 let mut writer=Writer::new(4+(n*17).div_ceil(8))?;let mut start=0;
 for(w,h)in dims(s){for i in 0..w*h{
  let prev=predictor(&raw[start..],i,w);let d=raw[start+i].wrapping_sub(prev)as i8;let mag=d.unsigned_abs();
  let k=(8-mag.leading_zeros())as u8;let v=if k==0{0}else{((mag-(1u8<<(k-1)))<<1)|u8::from(d>0)};
  writer.put(0,k);writer.put(1,1);symbols.push((k,v));
 }start+=w*h}
 for(k,v)in symbols{writer.put(v,k)}Ok(writer.finish())
}
#[cfg(test)]mod tests{use super::*;#[test]fn all_differences(){let s=VideoShape{width:32,height:16,format:PixelId::Yuv420p8};let b:Vec<_>=(0..s.bytes().unwrap()).map(|i|(i*73+17)as u8).collect();let p=encode(s,&b).unwrap();assert_eq!(decode(s,&p).unwrap(),b);assert!(decode(s,&p[..p.len()-1]).is_err());}}
