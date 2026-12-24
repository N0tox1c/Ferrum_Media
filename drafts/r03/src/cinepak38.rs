//! Bounded standalone intra Cinepak RGB24; one strip, full codebook replacement,
//! mixed or V1-only macroblocks. No inter state, grayscale or deviant FILM mode.
use crate::video::VideoShape;
use fm_core::{layout::PixelId,ErrorKind,MediaError,Result};
use oxideav_cinepak as cp;
fn bad(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,m)}
fn no(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
pub fn supported(s:VideoShape)->bool{s.format==PixelId::Rgb24&&(16..=128).contains(&s.width)&&(16..=128).contains(&s.height)&&s.width%4==0&&s.height%4==0}
fn u16be(b:&[u8])->usize{u16::from_be_bytes([b[0],b[1]])as usize}
fn inspect(data:&[u8],s:VideoShape)->Result<()>{
 if !supported(s){return Err(no("Cinepak RGB24 bounded geometry"))}
 if !(26..=65545).contains(&data.len()){return Err(bad("Cinepak frame extent"))}
 let len=(usize::from(data[1])<<16)|(usize::from(data[2])<<8)|usize::from(data[3]);
 if data[0]!=0||len!=data.len()||u16be(&data[4..])!=s.width as usize||u16be(&data[6..])!=s.height as usize||u16be(&data[8..])!=1||data[10..12]!=[0x10,0]||u16be(&data[12..])!=len-10||data[14..18]!=[0;4]||u16be(&data[18..])!=s.height as usize||u16be(&data[20..])!=s.width as usize{return Err(no("Cinepak standalone single intra strip"))}
 let mut pos=22;let mut v4=None;let mut v1=None;let mut vectors=false;let total=(s.width/4*s.height/4)as usize;
 while pos<len{
  if len-pos<4{return Err(bad("Cinepak chunk header extent"))}
  let kind=u16be(&data[pos..]);let n=u16be(&data[pos+2..]);if n<4||n>len-pos||vectors{return Err(bad("Cinepak chunk extent/order"))}
  let b=&data[pos+4..pos+n];
  match kind{
   0x2000|0x2200=>{if b.len()%6!=0||b.len()>1536{return Err(bad("Cinepak full codebook extent"))}let slot=if kind==0x2000{&mut v4}else{&mut v1};if slot.is_some(){return Err(bad("Cinepak duplicate codebook"))}*slot=Some(b.len()/6);}
   0x3000|0x3200=>{
    let(v4,v1)=match(v4,v1){(Some(a),Some(b))=>(a,b),_=>return Err(no("Cinepak both full codebooks required"))};
    let mut at=0;let mut flags=0u32;
    for mb in 0..total{
     if kind==0x3000&&mb%32==0{let f=b.get(at..at+4).ok_or_else(||bad("Cinepak flags extent"))?;flags=u32::from_be_bytes(f.try_into().unwrap());at+=4;}
     let is_v4=kind==0x3000&&(flags&0x80000000!=0);flags<<=1;
     let count=if is_v4{4}else{1};let max=if is_v4{v4}else{v1};let indices=b.get(at..at+count).ok_or_else(||bad("Cinepak macroblock extent"))?;
     if indices.iter().any(|&i|usize::from(i)>=max){return Err(bad("Cinepak codebook index"))}at+=count;
    }
    if at!=b.len(){return Err(bad("Cinepak vector trailing data"))}vectors=true;
   }
   _=>return Err(no("Cinepak unsupported chunk")),
  }
  pos+=n;
 }
 if !vectors{return Err(bad("Cinepak missing vectors"))}Ok(())
}
pub fn decode(data:&[u8],s:VideoShape)->Result<Vec<u8>>{
 inspect(data,s)?;let f=std::panic::catch_unwind(||cp::CinepakDecoder::new().decode_frame(data,None)).map_err(|_|bad("Cinepak decode panic"))?.map_err(|_|bad("Cinepak decode rejection"))?;
 if f.width!=s.width||f.height!=s.height||f.pixel_format!=cp::CinepakPixelFormat::Rgb24||f.stride()!=s.width as usize*3||f.pixels().len()!=s.bytes()?{return Err(bad("Cinepak RGB output extent"))}Ok(f.pixels().to_vec())
}
pub fn encode(s:VideoShape,raw:&[u8])->Result<Vec<u8>>{
 if !supported(s)||raw.len()!=s.bytes()?{return Err(bad("Cinepak RGB input"))}
 let y=std::panic::catch_unwind(||cp::encode_rgb24(raw,s.width,s.height,cp::EncoderOptions::default())).map_err(|_|bad("Cinepak encode panic"))?.map_err(|_|bad("Cinepak encode rejection"))?;inspect(&y,s)?;Ok(y)
}
#[cfg(test)]mod tests{use super::*;#[test]fn intra_extent(){let s=VideoShape{width:32,height:32,format:PixelId::Rgb24};let rgb:Vec<_>=(0..s.bytes().unwrap()).map(|i|(i*73)as u8).collect();let y=encode(s,&rgb).unwrap();assert_eq!(decode(&y,s).unwrap().len(),rgb.len());let mut trailing=y.clone();trailing.push(0);assert!(decode(&trailing,s).is_err());assert!(decode(&y[..y.len()-1],s).is_err());let mut inter=y;inter[10]=0x11;assert!(decode(&inter,s).is_err())}}
