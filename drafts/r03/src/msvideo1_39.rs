//! Native MS Video 1 16-bit wire profile, RGB24 full-range reconstructed pixels.
//! Intra frame only, 4x4 blocks bottom-up, fixed single frame and zero end marker.
use crate::video::VideoShape;
use fm_core::{layout::PixelId,ErrorKind,MediaError,Result};
fn bad(s:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,s)}
fn no(s:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,s)}
pub fn supported(s:VideoShape)->bool{s.format==PixelId::Rgb24&&(4..=256).contains(&s.width)&&(4..=256).contains(&s.height)&&s.width%4==0&&s.height%4==0}
fn u16le(b:&[u8],p:&mut usize)->Result<u16>{let x=b.get(*p..*p+2).ok_or_else(||bad("MS Video1 word extent"))?;*p+=2;Ok(u16::from_le_bytes([x[0],x[1]]))}
fn rgb(x:u16)->[u8;3]{[(x>>10)&31,(x>>5)&31,x&31].map(|v|((v<<3)|(v>>2))as u8)}
fn pack(x:&[u8])->u16{let q=|x:u8|((u16::from(x)*31+127)/255);q(x[0])<<10|q(x[1])<<5|q(x[2])}
pub fn decode(b:&[u8],s:VideoShape)->Result<Vec<u8>>{
 if !supported(s){return Err(no("MS Video1 16bit RGB24 geometry"))}let(w,h)=(s.width as usize,s.height as usize);let blocks=w*h/16;
 if b.len()>18*blocks+2||b.len()<2*blocks+2{return Err(bad("MS Video1 packet extent"))}
 let mut out=vec![0;s.bytes()?];let mut p=0;
 for k in 0..blocks{
  let word=u16le(b,&mut p)?;if word&0xfc00==0x8400{return Err(no("MS Video1 intra profile disallows skip"))}
  let x0=k%(w/4)*4;let y0=h-1-k/(w/4)*4;
  let mut cs=[0u16;8];let mut quad=false;
  if word&0x8000!=0{cs[0]=word&0x7fff;cs[1]=cs[0];}else{
   cs[0]=u16le(b,&mut p)?;quad=cs[0]&0x8000!=0;cs[0]&=0x7fff;
   let n=if quad{8}else{2};for c in &mut cs[1..n]{*c=u16le(b,&mut p)?;if *c&0x8000!=0{return Err(bad("MS Video1 color reserved bit"))}}
  }
  for y in 0..4{for x in 0..4{
   let base=if quad{2*((y/2)*2+x/2)}else{0};let c=cs[base+1-((word>>(y*4+x))&1)as usize];
   let at=((y0-y)*w+x0+x)*3;out[at..at+3].copy_from_slice(&rgb(c));
  }}
 }
 if u16le(b,&mut p)?!=0||p!=b.len(){return Err(bad("MS Video1 exact zero end marker"))}Ok(out)
}
fn dist(a:u16,b:u16)->u32{let a=rgb(a);let b=rgb(b);a.into_iter().zip(b).map(|(x,y)|{let d=i32::from(x)-i32::from(y);(d*d)as u32}).sum()}
pub fn encode(s:VideoShape,raw:&[u8])->Result<Vec<u8>>{
 if !supported(s)||raw.len()!=s.bytes()?{return Err(bad("MS Video1 RGB24 input"))}
 let(w,h)=(s.width as usize,s.height as usize);let mut out=Vec::with_capacity(w*h/16*18+2);
 for k in 0..w*h/16{
  let x0=k%(w/4)*4;let y0=h-1-k/(w/4)*4;
  let at=|x:usize,y:usize|{let p=((y0-y)*w+x0+x)*3;pack(&raw[p..p+3])};
  let mut mask=0u16;let mut colors=[0u16;8];
  for q in 0..4{
   let (qx,qy)=(q%2*2,q/2*2);
   let v=[at(qx,qy),at(qx+1,qy),at(qx,qy+1),at(qx+1,qy+1)];
   let(mut a,mut b)=(v[0],v[0]);let mut score=0;
   for &i in &v{for &j in &v{let d=dist(i,j);if d>score{a=i;b=j;score=d}}}
   // The top bit of the mask identifies solid mode; choose the last palette
   // order so bottom-up macroblock bit 15 is always zero.
   if q==3&&dist(v[3],a)<=dist(v[3],b){std::mem::swap(&mut a,&mut b)}
   colors[q*2]=a;colors[q*2+1]=b;
   for i in 0..4{let bit=(qy+i/2)*4+qx+i%2;if bit!=15&&dist(v[i],a)<=dist(v[i],b){mask|=1<<bit}}
  }
  out.extend_from_slice(&mask.to_le_bytes());colors[0]|=0x8000;for c in colors{out.extend_from_slice(&c.to_le_bytes())}
 }
 out.extend_from_slice(&[0,0]);Ok(out)
}
#[cfg(test)]mod tests{use super::*;#[test]fn block_palette(){let s=VideoShape{width:4,height:4,format:PixelId::Rgb24};let raw:Vec<_>=(0..16).flat_map(|i|if i%2==0{[255,0,0]}else{[0,255,255]}).collect();let p=encode(s,&raw).unwrap();assert_eq!(decode(&p,s).unwrap(),raw);assert!(decode(&p[..p.len()-1],s).is_err());assert!(decode(&[1,0x84,0,0],s).is_err());}}
