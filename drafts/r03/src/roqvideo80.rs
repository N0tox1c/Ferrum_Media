//! id RoQ independent VQ video, YUV444P8. Frame contains a complete
//! local 2x2/4x4 codebook chunk followed by one intra VQ chunk.
//! Supports 8x8 scaled vectors, subdivided 4x4 vectors, and direct 2x2
//! vectors. Motion/skip, prior codebook state, audio and foreign chunks
//! are deliberately excluded. Encoder constructs a local codebook with
//! farthest-first selection and uses direct 2x2 vectors; no temporal modes.
//! Format facts verified against id's public RoQ specification/code and
//! https://ffmpeg.org/doxygen/trunk/roqvideodec_8c.html
use crate::video::VideoShape;
use fm_core::{ErrorKind,MediaError,Result,layout::PixelId};
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"RoQ intra codebook/frame syntax")}
fn cap()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"RoQ frame allocation or input bound")}
pub fn supported(s:VideoShape)->bool{s.format==PixelId::Yuv444p8&&s.width%16==0&&s.height%16==0&&s.bytes().is_ok()}
pub fn supported_encode(s:VideoShape)->bool{supported(s)&&s.width<=640&&s.height<=480}
fn take<'a>(p:&mut &'a[u8],n:usize)->Result<&'a[u8]>{let b=p.get(..n).ok_or_else(bad)?;*p=&p[n..];Ok(b)}
fn chunk<'a>(p:&mut &'a[u8],id:u16)->Result<(u16,&'a[u8])>{
 let h=take(p,8)?;if u16::from_le_bytes([h[0],h[1]])!=id{return Err(bad())}
 let n=u32::from_le_bytes(h[2..6].try_into().unwrap())as usize;let arg=u16::from_le_bytes([h[6],h[7]]);
 Ok((arg,take(p,n)?))
}
struct Codes<'a>{rest:&'a[u8],flags:u16,left:u8}
impl<'a> Codes<'a>{
 fn next(&mut self)->Result<u8>{
  if self.left==0{self.flags=u16::from_le_bytes(take(&mut self.rest,2)?.try_into().unwrap());self.left=8;}
  self.left-=1;Ok(((self.flags>>(2*self.left))&3)as u8)
 }
 fn byte(&mut self)->Result<usize>{Ok(usize::from(take(&mut self.rest,1)?[0]))}
 fn done(&self)->bool{self.rest.is_empty()&&(self.flags&((1u16<<(2*self.left))-1))==0}
}
type Cell=[u8;6];
fn paint(dst:&mut[u8],w:usize,h:usize,x:usize,y:usize,cell:&Cell,scale:usize){
 let n=w*h;
 for i in 0..2*scale{for j in 0..2*scale{
  let at=(y+i)*w+x+j;dst[at]=cell[(i/scale)*2+j/scale];dst[n+at]=cell[4];dst[2*n+at]=cell[5];
 }}
}
fn vector(dst:&mut[u8],w:usize,h:usize,x:usize,y:usize,scale:usize,book:&[Cell],v:&[u8])->Result<()>{
 for i in 0..4{let cell=book.get(v[i]as usize).ok_or_else(bad)?;paint(dst,w,h,x+i%2*2*scale,y+i/2*2*scale,cell,scale);}
 Ok(())
}
pub fn decode(s:VideoShape,mut packet:&[u8])->Result<Vec<u8>>{
 if !supported(s){return Err(bad())}if packet.len()>crate::MAX_CODED_VIDEO_BYTES{return Err(cap())}
 let(arg,b)=chunk(&mut packet,0x1002)?;
 let n2=if arg>>8==0{256}else{usize::from(arg>>8)};let n4=if arg&255==0{if b.len()==6*n2{0}else{256}}else{usize::from(arg&255)};
 if b.len()!=6*n2+4*n4{return Err(bad())}
 let mut book=Vec::new();book.try_reserve_exact(n2).map_err(|_|cap())?;
 for c in b[..6*n2].chunks_exact(6){book.push(c.try_into().unwrap())}
 let q=&b[6*n2..];if q.iter().any(|&v|usize::from(v)>=n2){return Err(bad())}
 let (arg,body)=chunk(&mut packet,0x1011)?;
 if !packet.is_empty()||arg!=0{return Err(bad())}
 let(w,h)=(s.width as usize,s.height as usize);let n=s.bytes()?;
 let mut out=Vec::new();out.try_reserve_exact(n).map_err(|_|cap())?;out.resize(n,0);
 let mut codes=Codes{rest:body,flags:0,left:0};
 for my in (0..h).step_by(16){for mx in (0..w).step_by(16){
  for by in (my..my+16).step_by(8){for bx in (mx..mx+16).step_by(8){
   match codes.next()?{
    2=>{let i=codes.byte()?;let cell=q.get(i*4..i*4+4).ok_or_else(bad)?;vector(&mut out,w,h,bx,by,2,&book,cell)?;}
    3=>{for y in (by..by+8).step_by(4){for x in (bx..bx+8).step_by(4){
     match codes.next()?{
      2=>{let i=codes.byte()?;let cell=q.get(i*4..i*4+4).ok_or_else(bad)?;vector(&mut out,w,h,x,y,1,&book,cell)?;}
      3=>{let mut cells=[0;4];for v in &mut cells{*v=codes.byte()?as u8;}vector(&mut out,w,h,x,y,1,&book,&cells)?;}
      _=>return Err(bad())
     }
    }}}
    _=>return Err(bad())
   }
  }}
 }}
 if !codes.done(){return Err(bad())}Ok(out)
}
/// Persistent codebook and double-buffer frame references. MOT retains the
/// destination buffer (two pictures back, or the previous on picture two);
/// FCC copies from the immediately preceding picture with signed mean motion.
#[derive(Clone,Default)]
pub(crate) struct Temporal {
 pub(crate) prior:Vec<u8>,pub(crate) older:Vec<u8>,book:Vec<Cell>,q:Vec<u8>,
}
fn motion(dst:&mut[u8],src:&[u8],w:usize,h:usize,x:usize,y:usize,dim:usize,dx:i32,dy:i32)->Result<()> {
 let sx=x as i32+dx;let sy=y as i32+dy;let n=w*h;
 if src.len()!=3*n||sx<0||sy<0||sx as usize+dim>w||sy as usize+dim>h{return Err(bad())}
 for p in 0..3{for j in 0..dim{
  let a=p*n+y*w+x+j*w;let b=p*n+(sy as usize+j)*w+sx as usize;
  dst[a..a+dim].copy_from_slice(&src[b..b+dim]);
 }}Ok(())
}
impl Temporal{
 pub(crate) fn picture(&self,s:VideoShape,mut packet:&[u8],key:bool)->Result<Self>{
  if !supported(s)||packet.len()>crate::MAX_CODED_VIDEO_BYTES{return Err(bad())}
  let (w,h)=(s.width as usize,s.height as usize);let n=s.bytes()?;
  let mut book=if key{Vec::new()}else{self.book.clone()};let mut q=if key{Vec::new()}else{self.q.clone()};
  if packet.starts_with(&[2,16]){
   let(arg,b)=chunk(&mut packet,0x1002)?;
   let n2=if arg>>8==0{256}else{usize::from(arg>>8)};
   let n4=if arg&255==0{if b.len()==6*n2{0}else{256}}else{usize::from(arg&255)};
   if b.len()!=6*n2+4*n4{return Err(bad())}
   book.resize(book.len().max(n2),[0;6]);for(i,c)in b[..6*n2].chunks_exact(6).enumerate(){book[i]=c.try_into().unwrap()}
   q.resize(q.len().max(4*n4),0);q[..4*n4].copy_from_slice(&b[6*n2..]);
   if q.iter().any(|&v|v as usize>=book.len()){return Err(bad())}
  }
  let(arg,body)=chunk(&mut packet,0x1011)?;
  if !packet.is_empty()||key&&self.prior.is_empty()&&book.is_empty()||!key&&self.prior.len()!=n{return Err(bad())}
  let base_x=i32::from((arg>>8)as u8 as i8);let base_y=i32::from(arg as u8 as i8);
  let mut out=vec![0;n];let mut codes=Codes{rest:body,flags:0,left:0};
  let reference=if self.older.is_empty(){&self.prior}else{&self.older};
  let temporal=|out:&mut[u8],codes:&mut Codes<'_>,mode:u8,x:usize,y:usize,dim:usize|->Result<()>{
   if key{return Err(bad())}
   if mode==0{motion(out,reference,w,h,x,y,dim,0,0)}else{let v=codes.byte()?;motion(out,&self.prior,w,h,x,y,dim,8-(v>>4)as i32-base_x,8-(v&15)as i32-base_y)}
  };
  for my in (0..h).step_by(16){for mx in (0..w).step_by(16){for by in (my..my+16).step_by(8){for bx in (mx..mx+16).step_by(8){
   match codes.next()?{
    m@0..=1=>temporal(&mut out,&mut codes,m,bx,by,8)?,
    2=>{let i=codes.byte()?;vector(&mut out,w,h,bx,by,2,&book,q.get(i*4..i*4+4).ok_or_else(bad)?)?;}
    3=>{for y in (by..by+8).step_by(4){for x in (bx..bx+8).step_by(4){
     match codes.next()?{
      m@0..=1=>temporal(&mut out,&mut codes,m,x,y,4)?,
      2=>{let i=codes.byte()?;vector(&mut out,w,h,x,y,1,&book,q.get(i*4..i*4+4).ok_or_else(bad)?)?;}
      3=>{let mut cells=[0;4];for v in &mut cells{*v=codes.byte()? as u8}vector(&mut out,w,h,x,y,1,&book,&cells)?;}
      _=>return Err(bad())
     }
    }}}
    _=>return Err(bad())
   }
  }}}}
  if !codes.done(){return Err(bad())}
  Ok(Self{prior:out,older:self.prior.clone(),book,q})
 }
}
fn distance(a:&Cell,b:&Cell)->u32{
 a.iter().zip(b).enumerate().map(|(i,(&x,&y))|{let v=i32::from(x)-i32::from(y);(v*v)as u32*if i>=4{4}else{1}}).sum()
}
fn pack_chunk(out:&mut Vec<u8>,id:u16,arg:u16,b:&[u8])->Result<()>{
 if out.len()+8+b.len()>crate::MAX_CODED_VIDEO_BYTES{return Err(cap())}
 out.try_reserve_exact(8+b.len()).map_err(|_|cap())?;
 out.extend(id.to_le_bytes());out.extend((b.len()as u32).to_le_bytes());out.extend(arg.to_le_bytes());out.extend_from_slice(b);Ok(())
}
struct FlagWriter{body:Vec<u8>,slot:usize,count:usize,flags:u16}
impl FlagWriter{
 fn push(&mut self,code:u16,data:&[u8]){
  if self.count==0{self.slot=self.body.len();self.body.extend([0,0]);self.flags=0;}
  self.flags|=code<<(14-2*self.count);self.count+=1;
  self.body[self.slot..self.slot+2].copy_from_slice(&self.flags.to_le_bytes());self.body.extend_from_slice(data);self.count%=8;
 }
}
pub fn encode(s:VideoShape,raw:&[u8])->Result<Vec<u8>>{encode_temporal(s,raw,None,false)}
pub(crate) fn encode_temporal(s:VideoShape,raw:&[u8],refs:Option<&Temporal>,allow_skip:bool)->Result<Vec<u8>>{
 if !supported_encode(s)||raw.len()!=s.bytes()?{return Err(bad())}
 let(w,h)=(s.width as usize,s.height as usize);let n=w*h;
 let mut cells=Vec::new();cells.try_reserve_exact(n/4).map_err(|_|cap())?;
 for y in (0..h).step_by(2){for x in (0..w).step_by(2){
  let a=y*w+x;let p=[a,a+1,a+w,a+w+1];
  let avg=|off:usize|((p.iter().map(|&i|u16::from(raw[off+i])).sum::<u16>()+2)/4)as u8;
  cells.push([raw[a],raw[a+1],raw[a+w],raw[a+w+1],avg(n),avg(2*n)]);
 }}
 let mut book=Vec::new();book.try_reserve_exact(256).map_err(|_|cap())?;
 let mut nearest=vec![u32::MAX;cells.len()];let mut assignment=vec![0u8;cells.len()];
 book.push(cells[0]);
 loop{
  let k=book.len()-1;let mut worst=(0,0);
  for(i,c)in cells.iter().enumerate(){let error=distance(c,&book[k]);if error<nearest[i]{nearest[i]=error;assignment[i]=k as u8}if nearest[i]>worst.0{worst=(nearest[i],i)}}
  if book.len()==256||worst.0==0{break}book.push(cells[worst.1]);
 }
 // Two deterministic weighted-metric centroid refinements.
 for _ in 0..2{
  let mut sums=[[0u64;6];256];let mut counts=[0u64;256];
  for(c,&k)in cells.iter().zip(&assignment){let k=k as usize;counts[k]+=1;for j in 0..6{sums[k][j]+=u64::from(c[j]);}}
  for(k,b)in book.iter_mut().enumerate(){if counts[k]!=0{for j in 0..6{b[j]=((sums[k][j]+counts[k]/2)/counts[k])as u8;}}}
  for(i,c)in cells.iter().enumerate(){assignment[i]=(0..book.len()).min_by_key(|&k|distance(c,&book[k])).unwrap()as u8;}
 }
 let mut payload=Vec::new();payload.try_reserve_exact(book.len()*6+4).map_err(|_|cap())?;
 for c in &book{payload.extend(c)}payload.extend([0;4]);
 let mut out=Vec::new();let mut used_vq=false;
 let mut body=Vec::new();body.try_reserve_exact(n/4+n/32+16).map_err(|_|cap())?;
 let mut f=FlagWriter{body,slot:0,count:0,flags:0};
 let half=w/2;
 for my in (0..h).step_by(16){for mx in (0..w).step_by(16){for by in (my..my+16).step_by(8){for bx in (mx..mx+16).step_by(8){
  if let Some(r)=refs{
   // Use exact 8x8 matches; otherwise code the complete block as VQ.
   // Fixed search radius limits work. Chroma and luma must both match.
   let same=|src:&[u8],dx:i32,dy:i32|->bool{
    let sx=bx as i32+dx;let sy=by as i32+dy;if src.len()!=3*n||sx<0||sy<0||sx as usize+8>w||sy as usize+8>h{return false}
    (0..3).all(|p|(0..8).all(|y|{let a=p*n+(by+y)*w+bx;let b=p*n+(sy as usize+y)*w+sx as usize;raw[a..a+8]==src[b..b+8]}))
   };
   let old=if r.older.is_empty(){&r.prior}else{&r.older};
   if allow_skip&&same(old,0,0){f.push(0,&[]);continue}
   let mut mv=None;
   'find:for d in 0i32..=4{for dy in -d..=d{for dx in -d..=d{if dx.abs().max(dy.abs())==d&&same(&r.prior,dx,dy){mv=Some((((8-dx)<<4)|(8-dy))as u8);break 'find}}}}
   if let Some(m)=mv{f.push(1,&[m]);continue}
  }
  used_vq=true;f.push(3,&[]);
  for y in (by..by+8).step_by(4){for x in (bx..bx+8).step_by(4){
   let i=y/2*half+x/2;f.push(3,&[assignment[i],assignment[i+1],assignment[i+half],assignment[i+half+1]]);
  }}
 }}}}
 if used_vq{pack_chunk(&mut out,0x1002,(((book.len()%256)as u16)<<8)|1,&payload)?;}
 pack_chunk(&mut out,0x1011,0,&f.body)?;Ok(out)
}
#[test]fn solid_and_reject(){
 let s=VideoShape{width:16,height:16,format:PixelId::Yuv444p8};let b=[vec![12;256],vec![34;256],vec![56;256]].concat();
 let p=encode(s,&b).unwrap();assert_eq!(decode(s,&p).unwrap(),b);assert!(decode(s,&p[..p.len()-1]).is_err());
}
