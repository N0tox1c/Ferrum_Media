//! Bounded bare JPEG2000 Part 1 reversible 5/3 still codestream.
//! RGB24, single tile/part/layer, LRCP, standard coding style, no MCT,
//! no JP2 container, colour conversion, auxiliary components or overrides.
use crate::video::VideoShape;
use fm_core::layout::PixelId;
use fm_core::{ErrorKind,MediaError,Result};
use oxideav_jpeg2000 as j2k;
const MAX_DIM:u32=128;
const MAX_CODED:usize=1024*1024;
fn bad(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,m)}
fn no(m:&'static str)->MediaError{MediaError::new(ErrorKind::Unsupported,m)}
fn cap(m:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,m)}
pub fn supported(s:VideoShape)->bool{s.format==PixelId::Rgb24&&(16..=MAX_DIM).contains(&s.width)&&(16..=MAX_DIM).contains(&s.height)&&s.bytes().is_ok()}
fn inspect(data:&[u8],s:VideoShape)->Result<()>{
 if !supported(s){return Err(no("JPEG2000 RGB24 geometry profile"))}if data.len()>MAX_CODED{return Err(cap("JPEG2000 coded cap"))}if data.len()<64||!data.starts_with(&[0xff,0x4f])||!data.ends_with(&[0xff,0xd9]){return Err(bad("JPEG2000 raw SOC/EOC"))}
 let mut pos=2;let mut seen=[false;3];let mut comment=false;
 loop{let m=data.get(pos..pos+2).ok_or_else(||bad("JPEG2000 marker extent"))?;let n=u16::from_be_bytes(data.get(pos+2..pos+4).ok_or_else(||bad("JPEG2000 marker length"))?.try_into().unwrap())as usize;let end=pos.checked_add(2+n).ok_or_else(||bad("JPEG2000 marker overflow"))?;if n<2||end>data.len()-2{return Err(bad("JPEG2000 marker bounds"))}
  match m{[0xff,0x51] if pos==2&&!seen[0]&&n==47=>seen[0]=true,[0xff,0x52] if seen[0]&&!seen[1]&&n==12=>seen[1]=true,[0xff,0x5c] if seen[1]&&!seen[2]&&n<=32=>seen[2]=true,[0xff,0x64] if seen[2]&&!comment&&n<=256=>comment=true,
   [0xff,0x90] if seen.iter().all(|x|*x)&&n==10=>{let b=&data[pos+4..end];if b[..2]!=[0;2]||b[6..]!=[0,1]||data.get(end..end+2)!=Some(&[0xff,0x93][..]){return Err(no("JPEG2000 single tile-part without overrides"))}let psot=u32::from_be_bytes(b[2..6].try_into().unwrap())as usize;if psot<=14||pos.checked_add(psot)!=Some(data.len()-2){return Err(bad("JPEG2000 tile extent"))}break},_=>return Err(no("JPEG2000 unsupported marker/header shape"))}
  pos=end;
 }
 let h=std::panic::catch_unwind(||j2k::parse_j2k_header(data)).map_err(|_|bad("JPEG2000 header parser panic"))?.map_err(|_|bad("JPEG2000 header parser"))?;let z=&h.siz;let c=&h.cod;
 if z.rsiz!=0||z.x_size!=s.width||z.y_size!=s.height||z.x_offset!=0||z.y_offset!=0||z.tile_x_offset!=0||z.tile_y_offset!=0||z.tile_width<s.width||z.tile_height<s.height||z.tile_width>256||z.tile_height>256||z.components.len()!=3||z.components.iter().any(|v|v.precision_bits!=8||v.is_signed||v.h_separation!=1||v.v_separation!=1){return Err(no("JPEG2000 SIZ profile"))}
 if c.scod!=0||c.progression!=j2k::ProgressionOrder::Lrcp||c.layers!=1||c.multi_component_transform!=0||c.decomposition_levels>6||c.code_block_width_exp>4||c.code_block_height_exp>4||c.code_block_style!=0||c.transform!=j2k::WaveletTransform::Reversible5x3||h.qcd.style!=j2k::QuantizationStyle::None||h.qcd.guard_bits>2||h.qcd.spqcd.iter().any(|x|x>>3>16){return Err(no("JPEG2000 coding profile"))}
 Ok(())
}
pub fn decode(data:&[u8],s:VideoShape)->Result<Vec<u8>>{inspect(data,s)?;let opts=j2k::DecodeOptions::new().with_strict(true).with_max_width(MAX_DIM).with_max_height(MAX_DIM).with_max_pixels(u64::from(MAX_DIM)*u64::from(MAX_DIM)).with_max_bytes(1024*1024);let d=std::panic::catch_unwind(||j2k::decode_with(data,&opts)).map_err(|_|bad("JPEG2000 decoder backend panic"))?.map_err(|_|bad("JPEG2000 decode rejected"))?;if d.width!=s.width||d.height!=s.height||d.format!=j2k::PixelFormat::Rgb24{return Err(bad("JPEG2000 native RGB shape"))}let y=d.to_rgb8();if y.len()!=s.bytes()?{return Err(bad("JPEG2000 RGB extent"))}Ok(y)}
pub fn encode(s:VideoShape,raw:&[u8])->Result<Vec<u8>>{if !supported(s)||raw.len()!=s.bytes()?{return Err(bad("JPEG2000 RGB input extent"))}let mut opts=j2k::EncodeOptions::default();opts.container=j2k::Container::J2k;opts.mct=Some(false);let y=std::panic::catch_unwind(||j2k::encode_rgb8(s.width,s.height,raw,&opts)).map_err(|_|bad("JPEG2000 encoder backend panic"))?.map_err(|_|bad("JPEG2000 encode rejected"))?;inspect(&y,s)?;Ok(y)}
#[cfg(test)]mod tests{use super::*;#[test]fn reversible_rgb_and_reject_trailing(){let s=VideoShape{width:33,height:21,format:PixelId::Rgb24};let rgb:Vec<_>=(0..s.bytes().unwrap()).map(|i|(i*73)as u8).collect();let y=encode(s,&rgb).unwrap();assert_eq!(decode(&y,s).unwrap(),rgb);let mut truncated=y.clone();truncated.pop();assert!(decode(&truncated,s).is_err());let mut trailing=y.clone();trailing.extend_from_slice(&[0xff,0xd9]);assert!(decode(&trailing,s).is_err());assert!(decode(&y,VideoShape{width:34,..s}).is_err());}}
