//! Native Hap RGB/RGBA texture decode: BC1 (Hap1), BC3 (Hap5),
//! scaled YCoCg-BC3 (HapY), its separate BC4 alpha texture (HapM),
//! and alpha-only BC4 (HapA, grayscale in the RGBA carrier),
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
// A short HAP section contains a nonzero 24-bit body length and a
// compression/texture nibble. Parent containers are checked to exhaustion.
fn section(wire:&[u8])->Result<(u8,&[u8],&[u8])>{
 let h=wire.get(..4).ok_or_else(bad)?;
 let n=u32::from_le_bytes([h[0],h[1],h[2],0])as usize;
 if n==0{return Err(bad())}
 let body=wire.get(4..4+n).ok_or_else(bad)?;
 Ok((h[3],body,&wire[4+n..]))
}
fn texture(t:u8,b:&[u8],expected:usize)->Result<std::borrow::Cow<'_,[u8]>>{
 match t>>4{10 if b.len()==expected=>Ok(std::borrow::Cow::Borrowed(b)),11=>Ok(std::borrow::Cow::Owned(decompress(b,expected)?)),_=>Err(bad())}
}
// Scaled YCoCg-DXT5: red and green carry biased signed Co/Cg, blue
// carries the scale, and BC3 alpha carries Y. Clamp only reconstructed
// RGB, leaving separate BC4 transparency independent of the transform.
fn ycocg(rgba:[u8;4],y:u8)->[u8;4]{
 let scale=1+i32::from(rgba[2])/8;let co=(i32::from(rgba[0])-128)/scale;let cg=(i32::from(rgba[1])-128)/scale;let y=i32::from(y);
 let c=|x:i32|x.clamp(0,255)as u8;
 [c(y+co-cg),c(y+cg),c(y-co-cg),255]
}
pub fn decode(s:VideoShape,wire:&[u8])->Result<Vec<u8>>{
 if !supported(s)||wire.len()<4||wire.len()>32<<20{return Err(bad())}
 let(t,body,rest)=section(wire)?;if !rest.is_empty(){return Err(bad())}
 let bw=(s.width as usize).div_ceil(4);let bh=(s.height as usize).div_ceil(4);let blocks=bw*bh;
 let (typ,data,transparency)=if t==13{
  let(ct,c,rest)=section(body)?;let(at,a,rest)=section(rest)?;
  if ct&15!=15||at&15!=1||!rest.is_empty(){return Err(bad())}
  (15,texture(ct,c,blocks*16)?,Some(texture(at,a,blocks*8)?))
 }else{
  let typ=t&15;let stride=match typ{1|11=>8,14|15=>16,_=>return Err(bad())};
  (typ,texture(t,body,blocks*stride)?,None)
 };
 let bc3=typ==14||typ==15;let ycg=typ==15;let alpha_only=typ==1;let stride=if bc3{16}else{8};
 let mut out=Vec::new();let total=s.bytes()?;out.try_reserve_exact(total).map_err(|_|limit())?;out.resize(total,0);
 for (i,b) in data.chunks_exact(stride).enumerate(){
 let color=if bc3{&b[8..]}else{b};let p=palette(color,bc3);let ix=u32::from_le_bytes(color[4..8].try_into().unwrap());
 let (ap,ai)=if bc3||alpha_only{(alpha(b),alpha_indices(b))}else{([255;8],0)};
 let (tp,ti)=if let Some(a)=&transparency{let a=&a[i*8..i*8+8];(alpha(a),alpha_indices(a))}else{([255;8],0)};
 for j in 0..16{let x=(i%bw)*4+j%4;let y=(i/bw)*4+j/4;if x>=s.width as usize||y>=s.height as usize{continue}let at=(y*s.width as usize+x)*4;
 let base=p[((ix>>(2*j))&3)as usize];let ay=ap[((ai>>(3*j))&7)as usize];
 let rgba=if ycg{let mut rgba=ycocg(base,ay);rgba[3]=tp[((ti>>(3*j))&7)as usize];rgba}else if alpha_only{[ay,ay,ay,255]}else{[base[0],base[1],base[2],ay]};
 out[at..at+4].copy_from_slice(&rgba);}
 }
 Ok(out)
}
fn alpha_indices(b:&[u8])->u64{u64::from_le_bytes([b[2],b[3],b[4],b[5],b[6],b[7],0,0])}
#[test]fn snappy_and_color_bounds(){assert_eq!(decompress(&[8,0,42,13,1],8).unwrap(),[42;8]);assert!(decompress(&[8,0,42,13,2],8).is_err());let s=VideoShape{width:4,height:4,format:PixelId::Rgba8};let b=[8,0,0,0xab,0,0xf8,0,0,0,0,0,0];assert_eq!(decode(s,&b).unwrap(),[255,0,0,255].repeat(16));}

#[test]fn hapq_luma_is_not_opacity(){
 let s=VideoShape{width:4,height:4,format:PixelId::Rgba8};
 let mut color=vec![16,0,0,0xaf,128,0,0,0,0,0,0,0];
 // 565 R=16 G=32 B=0 gives reconstructed Co=4, Cg=2.
 color.extend_from_slice(&0x8400u16.to_le_bytes());color.extend_from_slice(&0x8400u16.to_le_bytes());color.extend_from_slice(&[0;4]);
 let opaque=decode(s,&color).unwrap();assert_eq!(opaque,[130,130,122,255].repeat(16));
 let mut dual=vec![32,0,0,13];dual.extend_from_slice(&color);dual.extend_from_slice(&[8,0,0,0xa1,17,0,0,0,0,0,0,0]);
 let transparent=decode(s,&dual).unwrap();assert_eq!(transparent,[130,130,122,17].repeat(16));
 assert_eq!(decode(s,&dual[24..]).unwrap(),[17,17,17,255].repeat(16));
 dual.push(0);assert!(decode(s,&dual).is_err());
}

// Native encoder for opaque BC1 RGB24 and BC3 RGBA8. Fixed single
// uncompressed short section; partial edge blocks use replicated pixels.
pub fn supported_encode(s:VideoShape)->bool{
 matches!(s.format,PixelId::Rgb24|PixelId::Rgba8)&&s.width<=1280&&s.height<=720&&s.bytes().is_ok()
}
fn pack565(p:[u8;4])->u16{
 (((u16::from(p[0])*31+127)/255)<<11)|(((u16::from(p[1])*63+127)/255)<<5)|((u16::from(p[2])*31+127)/255)
}
fn distance(a:[u8;4],b:[u8;4])->u32{
 (0..3).map(|i|{let v=i32::from(a[i])-i32::from(b[i]);(v*v)as u32}).sum()
}
fn color_fit(block:&[[u8;4];16],a:u16,b:u16)->(u32,[u8;8]){
 let(a,b)=if a>=b{(a,b)}else{(b,a)};
 let mut wire=[0;8];wire[..2].copy_from_slice(&a.to_le_bytes());wire[2..4].copy_from_slice(&b.to_le_bytes());
 let p=palette(&wire,true);
 let mut err=0;let mut indices=0u32;
 for (i,pixel) in block.iter().enumerate(){
  let (e,j)=(0..4).map(|j|(distance(*pixel,p[j]),j)).min().unwrap();
  // Equal endpoints permit index zero, preserving opacity even in BC1.
  err+=e;indices|=(if a==b{0}else{j as u32})<<(2*i);
 }
 wire[4..].copy_from_slice(&indices.to_le_bytes());(err,wire)
}
fn color_encode(block:&[[u8;4];16],fixed_blue:Option<u16>)->[u8;8]{
 let pack=|v:[u8;4]|{let c=pack565(v);if let Some(b)=fixed_blue{(c&!31)|b}else{c}};
 let mut candidates=Vec::with_capacity(18);
 for pixel in block{let c=pack(*pixel);if !candidates.contains(&c){candidates.push(c)}}
 let mut low=[255;4];let mut high=[0;4];for p in block{for c in 0..3{low[c]=low[c].min(p[c]);high[c]=high[c].max(p[c]);}}
 for c in [pack(low),pack(high)]{if !candidates.contains(&c){candidates.push(c)}}
 let mut best=color_fit(block,candidates[0],candidates[0]);
 for (i,&a) in candidates.iter().enumerate(){for &b in &candidates[..=i]{let q=color_fit(block,a,b);if q.0<best.0{best=q}}}
 // Refine using a least-squares fit for the current palette assignments.
 // The palette coefficients are scaled by three, keeping the solve
 // deterministic and entirely in small signed integer arithmetic.
 for _ in 0..3{
  let indices=u32::from_le_bytes(best.1[4..].try_into().unwrap());
  let(mut aa,mut ab,mut bb)=(0i32,0i32,0i32);let(mut ar,mut br)=([0i32;3],[0i32;3]);
  for(i,p)in block.iter().enumerate(){let(a,b)=[(3,0),(0,3),(2,1),(1,2)][((indices>>(i*2))&3)as usize];
   aa+=a*a;ab+=a*b;bb+=b*b;for c in 0..3{ar[c]+=3*a*i32::from(p[c]);br[c]+=3*b*i32::from(p[c]);}}
  let det=aa*bb-ab*ab;if det==0{break}
  let round=|n:i32|((n+det/2)/det).clamp(0,255)as u8;
  let(mut a,mut b)=([0,0,0,255],[0,0,0,255]);
  for c in 0..3{a[c]=round(bb*ar[c]-ab*br[c]);b[c]=round(aa*br[c]-ab*ar[c]);}
  let q=color_fit(block,pack(a),pack(b));if q.0>=best.0{break}best=q;
 }
 // Refine endpoint channels individually around the best observed pair.
 for _ in 0..2{
  let original=best;
  for i in [0,2]{let a=u16::from_le_bytes([best.1[i],best.1[i+1]]);
   let other=2-i;let b=u16::from_le_bytes([best.1[other],best.1[other+1]]);
   for (shift,mask) in [(0,31u16),(5,63),(11,31)]{if shift==0&&fixed_blue.is_some(){continue}let v=(a>>shift)&mask;for n in [v.saturating_sub(1),(v+1).min(mask)]{let c=(a&!(mask<<shift))|(n<<shift);let q=color_fit(block,c,b);if q.0<best.0{best=q}}}
  }
  if best.0==original.0{break}
 }
 best.1
}
fn alpha_fit(block:&[[u8;4];16],a:u8,z:u8)->(u32,[u8;8]){
 let mut b=[0;8];b[0]=a;b[1]=z;let p=alpha(&b);let mut err=0;let mut codes=0u64;
 for(i,v)in block.iter().enumerate(){let(e,j)=(0..8).map(|j|{let d=i32::from(v[3])-i32::from(p[j]);((d*d)as u32,j)}).min().unwrap();err+=e;codes|=(j as u64)<<(3*i)}
 b[2..].copy_from_slice(&codes.to_le_bytes()[..6]);(err,b)
}
fn alpha_encode(block:&[[u8;4];16])->[u8;8]{
 let mut a=0;let mut z=255;let mut upper=0;let mut lower=255;
 for p in block{a=a.max(p[3]);z=z.min(p[3]);if p[3]<255{upper=upper.max(p[3]);}if p[3]>0{lower=lower.min(p[3]);}}
 let mut best=alpha_fit(block,a,z);
 for (a,z) in [(z,a),(lower.min(upper),upper.max(lower))]{let q=alpha_fit(block,a,z);if q.0<best.0{best=q}}
 best.1
}
pub fn encode(s:VideoShape,raw:&[u8])->Result<Vec<u8>>{
 if !supported_encode(s)||raw.len()!=s.bytes()?{return Err(bad())}
 let bc3=s.format==PixelId::Rgba8;let lanes=if bc3{4}else{3};let stride=if bc3{16}else{8};
 let(w,h)=(s.width as usize,s.height as usize);let bw=w.div_ceil(4);let bh=h.div_ceil(4);let n=bw*bh*stride;
 if n>=1<<24{return Err(limit())}
 let mut out=Vec::new();out.try_reserve_exact(n+4).map_err(|_|limit())?;
 out.extend_from_slice(&(n as u32).to_le_bytes()[..3]);out.push(if bc3{0xae}else{0xab});
 for by in 0..bh{for bx in 0..bw{
  let mut block=[[0,0,0,255];16];
  for(i,p)in block.iter_mut().enumerate(){let y=(by*4+i/4).min(h-1);let x=(bx*4+i%4).min(w-1);let at=(y*w+x)*lanes;p[..lanes].copy_from_slice(&raw[at..at+lanes]);}
  if bc3{out.extend_from_slice(&alpha_encode(&block));}out.extend_from_slice(&color_encode(&block,None));
 }}
 Ok(out)
}
#[test]fn encode_rgb_and_alpha(){
 for format in [PixelId::Rgb24,PixelId::Rgba8]{
 let s=VideoShape{width:3,height:5,format};let lanes=if format==PixelId::Rgb24{3}else{4};
 let mut raw=Vec::new();for i in 0..15{raw.extend_from_slice(&[255,0,0]);if lanes==4{raw.push(if i%2==0{255}else{0})}}
 let wire=encode(s,&raw).unwrap();let decoded=decode(VideoShape{format:PixelId::Rgba8,..s},&wire).unwrap();
 for(i,p)in decoded.chunks_exact(4).enumerate(){assert_eq!(p,[255,0,0,if lanes==4&&i%2==1{0}else{255}]);}
 assert!(encode(s,&raw[..raw.len()-1]).is_err());
 }
}

/// Explicit profile names keep the pre-existing Hap1/Hap5 defaults intact.
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum HapProfile{Q,QAlpha,AlphaOnly}
impl HapProfile{
 pub fn parse(name:&str)->Option<Self>{Some(match name{"hap-q"=>Self::Q,"hap-q-alpha"=>Self::QAlpha,"hap-alpha-only"=>Self::AlphaOnly,_=>return None})}
 pub fn supports(self,s:VideoShape)->bool{
  s.width<=1280&&s.height<=720&&s.bytes().is_ok()&&s.format==match self{Self::Q=>PixelId::Rgb24,Self::QAlpha=>PixelId::Rgba8,Self::AlphaOnly=>PixelId::Gray8}
 }
}
fn rgb_to_ycocg(p:[u8;4])->(i32,i32,i32){
 let (r,g,b)=(i32::from(p[0]),i32::from(p[1]),i32::from(p[2]));
 let y=(r+2*g+b+2)/4;let co=(r-b)/2;let cg=g-y;
 (y,co,cg)
}
fn q_block(block:&[[u8;4];16])->[u8;16]{
 let mut max_chroma=0;
 let transformed=block.map(rgb_to_ycocg);
 for (_,co,cg) in transformed{max_chroma=max_chroma.max(co.abs()).max(cg.abs())}
 let scale=if max_chroma<=31{4}else if max_chroma<=63{2}else{1};
 let blue=(scale-1)as u8*8;
 let mut packed=[[0;4];16];
 for(i,(y,co,cg))in transformed.into_iter().enumerate(){packed[i]=[(128+co*scale).clamp(0,255)as u8,(128+cg*scale).clamp(0,255)as u8,blue,y as u8];}
 let b=pack565([0,0,blue,0])&31;
 let mut out=[0;16];
 out[..8].copy_from_slice(&alpha_encode(&packed));
 out[8..].copy_from_slice(&color_encode(&packed,Some(b)));
 out
}
fn write_header(out:&mut Vec<u8>,n:usize,t:u8)->Result<()>{
 if n==0||n>=1<<24{return Err(limit())}
 out.extend_from_slice(&(n as u32).to_le_bytes()[..3]);out.push(t);Ok(())
}
pub fn encode_profile(s:VideoShape,raw:&[u8],profile:HapProfile)->Result<Vec<u8>>{
 if !profile.supports(s)||raw.len()!=s.bytes()?{return Err(bad())}
 let lanes=match profile{HapProfile::Q=>3,HapProfile::QAlpha=>4,HapProfile::AlphaOnly=>1};
 let(w,h)=(s.width as usize,s.height as usize);let bw=w.div_ceil(4);let bh=h.div_ceil(4);let blocks=bw*bh;
 let mut out=Vec::new();let separate=profile==HapProfile::QAlpha;let alpha_only=profile==HapProfile::AlphaOnly;
 let n=blocks*if alpha_only{8}else{16};let tail=if separate{4+blocks*8}else{0};
 out.try_reserve_exact(4+n+tail+if separate{4}else{0}).map_err(|_|limit())?;
 if separate{write_header(&mut out,4+n+tail,13)?;}
 write_header(&mut out,n,if alpha_only{0xa1}else{0xaf})?;
 let mut alpha=Vec::new();if separate{alpha.try_reserve_exact(blocks*8).map_err(|_|limit())?}
 for by in 0..bh{for bx in 0..bw{
  let mut block=[[0,0,0,255];16];
  for(i,p)in block.iter_mut().enumerate(){let y=(by*4+i/4).min(h-1);let x=(bx*4+i%4).min(w-1);let at=(y*w+x)*lanes;
   if alpha_only{p[3]=raw[at]}else{p[..lanes].copy_from_slice(&raw[at..at+lanes]);}}
  if alpha_only{out.extend_from_slice(&alpha_encode(&block));}else{out.extend_from_slice(&q_block(&block));if separate{alpha.extend_from_slice(&alpha_encode(&block));}}
 }}
 if separate{write_header(&mut out,alpha.len(),0xa1)?;out.extend_from_slice(&alpha);}
 Ok(out)
}
#[test]fn named_q_profiles_and_alpha(){
 let s=VideoShape{width:3,height:5,format:PixelId::Rgba8};let b=[128,128,128,17].repeat(15);
 let q=encode_profile(s,&b,HapProfile::QAlpha).unwrap();let decoded=decode(s,&q).unwrap();
 assert!(decoded.chunks_exact(4).all(|p|p[3]==17&&p[0].abs_diff(128)<=2&&p[1].abs_diff(128)<=2&&p[2].abs_diff(128)<=2));
 assert!(encode_profile(s,&b,HapProfile::Q).is_err());
 let g=VideoShape{format:PixelId::Gray8,..s};let raw=[91;15];let q=encode_profile(g,&raw,HapProfile::AlphaOnly).unwrap();
 assert_eq!(decode(s,&q).unwrap(),[91,91,91,255].repeat(15));
}
