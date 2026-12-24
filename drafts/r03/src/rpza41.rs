//! Native Apple Video / RPZA independent RGB555 wire frame, full-range RGB24
//! host reconstruction. Four-aligned raster, bounded top-down 4x4 blocks.
//! No skip/reference state or container claim. Encoder uses solid runs and
//! raw sixteen-color blocks at deterministic nearest-5-bit precision.
use crate::video::VideoShape;
use fm_core::{layout::PixelId,ErrorKind,MediaError,Result};
fn bad(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,m)}
fn no(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
pub fn supported(s:VideoShape)->bool{s.format==PixelId::Rgb24&&(4..=256).contains(&s.width)&&(4..=256).contains(&s.height)&&s.width%4==0&&s.height%4==0}
fn rgb(v:u16)->[u8;3]{[(v>>10)&31,(v>>5)&31,v&31].map(|x|((x<<3)|(x>>2))as u8)}
fn pack(v:&[u8])->u16{let q=|x:u8|(u16::from(x)*31+127)/255;q(v[0])<<10|q(v[1])<<5|q(v[2])}
fn word(b:&[u8],p:&mut usize)->Result<u16>{let x=b.get(*p..*p+2).ok_or_else(||bad("RPZA color extent"))?;*p+=2;Ok(u16::from_be_bytes([x[0],x[1]]))}
fn mix(a:u16,b:u16,m:u16,n:u16)->u16{
 [0,5,10].into_iter().map(|sh|(((((a>>sh)&31)*m+((b>>sh)&31)*n)>>5)<<sh)).sum()
}
pub fn decode(b:&[u8],s:VideoShape)->Result<Vec<u8>>{
 if !supported(s){return Err(no("RPZA bounded four-aligned RGB24 geometry"))}let(w,h)=(s.width as usize,s.height as usize);let blocks=w*h/16;
 if b.len()<7||b.len()>4+32*blocks||b[0]!=0xe1{return Err(bad("RPZA header/packet extent"))}
 let len=(usize::from(b[1])<<16)|(usize::from(b[2])<<8)|usize::from(b[3]);if len!=b.len(){return Err(bad("RPZA exact chunk size"))}
 let mut out=vec![0;s.bytes()?];let(mut p,mut k)=(4usize,0usize);
 let mut emit=|v:&[u16;16],k:usize|{let x0=k%(w/4)*4;let y0=k/(w/4)*4;for(j,&c)in v.iter().enumerate(){let at=((y0+j/4)*w+x0+j%4)*3;out[at..at+3].copy_from_slice(&rgb(c));}};
 while p<len{
  if k>=blocks{return Err(bad("RPZA extra block data"))}
  let op=b[p];p+=1;let(mut a,mut c)=(0u16,0u16);let mut n=usize::from(op&31)+1;
  let kind=if op&0x80==0{
   p-=1;a=word(b,&mut p)?;c=word(b,&mut p)?;n=1;
   if c&0x8000!=0{c&=0x7fff;0xc0}else{0}
  }else{op&0xe0};
  if k+n>blocks{return Err(bad("RPZA block count exceeds raster"))}
  match kind{
   0=>{let mut v=[0;16];v[0]=a;v[1]=c;for x in &mut v[2..]{*x=word(b,&mut p)?;if *x&0x8000!=0{return Err(bad("RPZA raw color reserved bit"))}}emit(&v,k);k+=1;},
   0x80=>return Err(no("RPZA skip requires unsupported reference state")),
   0xa0=>{let c=word(b,&mut p)?;if c&0x8000!=0{return Err(bad("RPZA solid color reserved bit"))}for _ in 0..n{emit(&[c;16],k);k+=1;}},
   0xc0=>{if op&0x80!=0{a=word(b,&mut p)?;c=word(b,&mut p)?;if (a|c)&0x8000!=0{return Err(bad("RPZA explicit palette reserved bit"))}}
    let pal=[c,mix(a,c,11,21),mix(a,c,21,11),a];for _ in 0..n{let bits=u32::from_be_bytes(b.get(p..p+4).ok_or_else(||bad("RPZA four-color indices extent"))?.try_into().unwrap());p+=4;let v=std::array::from_fn(|j|pal[((bits>>(30-2*j))&3)as usize]);emit(&v,k);k+=1}
   },
   _=>return Err(no("RPZA unknown block opcode")),
  }
 }
 if k!=blocks{return Err(bad("RPZA incomplete raster"))}Ok(out)
}
pub fn encode(s:VideoShape,raw:&[u8])->Result<Vec<u8>>{
 if !supported(s)||raw.len()!=s.bytes()?{return Err(bad("RPZA input geometry/extent"))}let(w,h)=(s.width as usize,s.height as usize);let blocks=w*h/16;
 let block=|k:usize|{let x0=k%(w/4)*4;let y0=k/(w/4)*4;std::array::from_fn::<u16,16,_>(|j|{let at=((y0+j/4)*w+x0+j%4)*3;pack(&raw[at..at+3])})};
 let mut out=vec![0xe1,0,0,0];let mut k=0;
 while k<blocks{let v=block(k);if v.iter().all(|&x|x==v[0]){let mut n=1;while n<32&&k+n<blocks&&block(k+n)==v{n+=1}out.push(0xa0|(n-1)as u8);out.extend_from_slice(&v[0].to_be_bytes());k+=n;}else{for x in v{out.extend_from_slice(&x.to_be_bytes())}k+=1}}
 let n=out.len()as u32;out[1..4].copy_from_slice(&n.to_be_bytes()[1..]);Ok(out)
}
#[cfg(test)]mod tests{use super::*;#[test]fn four_color_and_raw_extent(){let s=VideoShape{width:4,height:4,format:PixelId::Rgb24};let b=[0xe1,0,0,13,0xc0,0x7c,0,0,0x1f,0x1b,0x1b,0x1b,0x1b];let d=decode(&b,s).unwrap();assert_eq!(&d[..12],&[0,0,255,82,0,165,165,0,82,255,0,0]);assert_eq!(decode(&encode(s,&d).unwrap(),s).unwrap(),d);assert!(decode(&b[..12],s).is_err());assert!(decode(&[0xe1,0,0,7,0x80,0,0],s).is_err())}}
