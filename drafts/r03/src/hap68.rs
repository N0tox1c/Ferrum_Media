//! Native Hap RGB and RGBA texture decode. BC1 (Hap1) and BC3 (Hap5),
//! short sections, raw or single Snappy block, no texture chunk tables.
use crate::video::VideoShape;
use fm_core::{ErrorKind,MediaError,Result,layout::PixelId};
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"Hap bounded texture packet")}
fn limit()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"Hap texture allocation")}
pub fn supported(s:VideoShape)->bool{s.format==PixelId::Rgba8&&s.width<=4096&&s.height<=4096&&s.bytes().is_ok()}
fn decompress(b:&[u8],expected:usize)->Result<Vec<u8>>{
 let mut pos=0;let mut len=0u64;let mut shift=0;
 loop{let v=*b.get(pos).ok_or_else(bad)?;pos+=1;len|=u64::from(v&127)<<shift;
 if v&128==0{if pos>1&&v==0{return Err(bad())}break}shift+=7;if shift>28{return Err(bad())}}
 if len!=expected as u64{return Err(bad())}
 let mut out=Vec::new();out.try_reserve_exact(expected).map_err(|_|limit())?;
 fn read(b:&[u8],p:&mut usize,n:usize)->Result<usize>{let s=b.get(*p..*p+n).ok_or_else(bad)?;*p+=n;Ok(s.iter().enumerate().fold(0usize,|v,(i,x)|v|(usize::from(*x)<<(8*i))))}
 while pos<b.len(){let t=b[pos];pos+=1;
 if t&3==0{let c=usize::from(t>>2);let n=if c<60{c+1}else{read(b,&mut pos,c-59)?.checked_add(1).ok_or_else(bad)?};
 if n>expected-out.len(){return Err(bad())}let end=pos.checked_add(n).ok_or_else(bad)?;out.extend_from_slice(b.get(pos..end).ok_or_else(bad)?);pos=end;
 }else{let(n,off)=match t&3{1=>(usize::from((t>>2)&7)+4,(usize::from(t&224)<<3)|read(b,&mut pos,1)?),2=>(usize::from(t>>2)+1,read(b,&mut pos,2)?),_=>(usize::from(t>>2)+1,read(b,&mut pos,4)?)};
 if off==0||off>out.len()||n>expected-out.len(){return Err(bad())}for _ in 0..n{out.push(out[out.len()-off]);}}
 }
 if out.len()!=expected{return Err(bad())}Ok(out)
}
// Match 9.1 endpoint expansion derived by testing all 5/6-bit
// endpoint values as independent synthetic BC1 blocks.
fn rgb(v:u16)->[u8;4]{let r=(v>>11)as u8;let g=((v>>5)&63)as u8;let b=(v&31)as u8;[((u16::from(r)*263+16)/32)as u8,((u16::from(g)*259+32)/64)as u8,((u16::from(b)*263+16)/32)as u8,255]}
fn palette(b:&[u8],bc3:bool)->[[u8;4];4]{
 let a=u16::from_le_bytes([b[0],b[1]]);let z=u16::from_le_bytes([b[2],b[3]]);let mut p=[rgb(a),rgb(z),[0,0,0,255],[0,0,0,255]];
 for i in 0..3{let(a,z)=(u16::from(p[0][i]),u16::from(p[1][i]));if bc3||u16::from_le_bytes([b[0],b[1]])>u16::from_le_bytes([b[2],b[3]]){p[2][i]=((2*a+z)/3)as u8;p[3][i]=((a+2*z)/3)as u8}else{p[2][i]=((a+z)/2)as u8;}}
 p
}
fn alpha(b:&[u8])->[u8;8]{let a=u16::from(b[0]);let z=u16::from(b[1]);let mut p=[b[0],b[1],0,0,0,0,0,255];if a>z{for i in 1..=6{p[i+1]=(((7-i)as u16*a+i as u16*z)/7)as u8}}else{for i in 1..=4{p[i+1]=(((5-i)as u16*a+i as u16*z)/5)as u8}}p}
pub fn decode(s:VideoShape,wire:&[u8])->Result<Vec<u8>>{
 if !supported(s)||wire.len()<4||wire.len()>32<<20{return Err(bad())}
 let n=u32::from_le_bytes([wire[0],wire[1],wire[2],0])as usize;
 let t=wire[3];let bc3=match t&15{11=>false,14=>true,_=>return Err(bad())};
 if n==0||n!=wire.len()-4{return Err(bad())}
 let bw=(s.width as usize).div_ceil(4);let bh=(s.height as usize).div_ceil(4);
 let stride=if bc3{16}else{8};let expected=bw*bh*stride;
 let data=match t>>4{10 if n==expected=>std::borrow::Cow::Borrowed(&wire[4..]),11=>std::borrow::Cow::Owned(decompress(&wire[4..],expected)?),_=>return Err(bad())};
 let mut out=Vec::new();let total=s.bytes()?;out.try_reserve_exact(total).map_err(|_|limit())?;out.resize(total,0);
 for (i,b) in data.chunks_exact(stride).enumerate(){
 let color=if bc3{&b[8..]}else{b};let p=palette(color,bc3);let ix=u32::from_le_bytes(color[4..8].try_into().unwrap());
 let (ap,ai)=if bc3{(alpha(b),u64::from_le_bytes([b[2],b[3],b[4],b[5],b[6],b[7],0,0]))}else{([255;8],0)};
 for j in 0..16{let x=(i%bw)*4+j%4;let y=(i/bw)*4+j/4;if x>=s.width as usize||y>=s.height as usize{continue}let at=(y*s.width as usize+x)*4;
 let mut rgba=p[((ix>>(2*j))&3)as usize];rgba[3]=ap[((ai>>(3*j))&7)as usize];out[at..at+4].copy_from_slice(&rgba);}
 }
 Ok(out)
}
#[test]fn snappy_and_color_bounds(){assert_eq!(decompress(&[8,0,42,13,1],8).unwrap(),[42;8]);assert!(decompress(&[8,0,42,13,2],8).is_err());let s=VideoShape{width:4,height:4,format:PixelId::Rgba8};let b=[8,0,0,0xab,0,0xf8,0,0,0,0,0,0];assert_eq!(decode(s,&b).unwrap(),[255,0,0,255].repeat(16));}
