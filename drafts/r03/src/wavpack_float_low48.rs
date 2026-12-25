//! Low-exponent WavPack IEEE-754 expansion. The normalizer must stop at
//! exponent one: denormals have no hidden bit and the low-bit window is
//! limited by the exponent anchor. Preserve primary and extension CRCs.
use super::{wp,backend,bad,Result};
fn read(bits:&mut Option<wp::BitReader<'_>>,n:u32)->Result<u32>{
    if n==0{return Ok(0)}
    let r=bits.as_mut().ok_or_else(||bad("WavPack float extension required"))?;
    backend(||r.get_bits(n))
}
fn value(v:i32,info:wp::FloatInfo,reader:&mut Option<wp::BitReader<'_>>)->Result<u32>{
    let flags=info.float_flags;let sign=if v<0{0x80000000}else{0};
    let scaled=u64::from(v.unsigned_abs())<<info.float_shift;
    if scaled==0{
        if flags&wp::FLOAT_ZEROS_SENT==0{return Ok(0)}
        // At low anchors only exponent-zero literals can fall below
        // the scaled integer range, so no exponent field is transmitted.
        if read(reader,1)?!=0{let m=read(reader,23)?;let e=if info.float_max_exp>=25{read(reader,8)?}else{0};let s=read(reader,1)?;return Ok((s<<31)|(e<<23)|m)}
        let s=if flags&wp::FLOAT_NEG_ZEROS!=0{read(reader,1)?}else{0};return Ok(s<<31)
    }
    if scaled>0xffffff{
        if scaled!=0x1000000||flags&wp::FLOAT_EXCEPTIONS==0{return Err(bad("WavPack invalid exceptional scaled magnitude"))}
        let m=if read(reader,1)?!=0{read(reader,23)?}else{0};return Ok(sign|0x7f800000|m)
    }
    let scaled=scaled as u32;
    let target=24-(32-scaled.leading_zeros());
    let shift=target.min(u32::from(info.float_max_exp.saturating_sub(1)));
    let normalized=scaled<<shift;
    let exponent=if normalized&0x800000!=0{u32::from(info.float_max_exp).checked_sub(shift).filter(|e|*e>0&&*e<255).ok_or_else(||bad("WavPack float exponent"))?}else{0};
    let mask=(1u32<<shift)-1;
    let fill=if shift==0{0}else if flags&wp::FLOAT_SHIFT_SENT!=0{read(reader,shift)?}else if flags&wp::FLOAT_SHIFT_ONES!=0{mask}else if flags&wp::FLOAT_SHIFT_SAME!=0{if read(reader,1)?!=0{mask}else{0}}else{0};
    Ok(sign|(exponent<<23)|((normalized|fill)&0x7fffff))
}
pub(super) fn decode(input:&[u8],info:wp::FloatInfo,extension:Option<&[u8]>,false_stereo:bool)->Result<(Vec<i32>,bool)>{
    // Decode scaled integer samples by clearing only the float marker in a
    // private copy. Float and int32 markers are mutually excluded upstream.
    let mut integers=input.to_vec();integers[24]&=!0x80;
    let (mut vals,ok)=backend(||{let (b,_)=wp::parse_block(&integers)?;b.decode_samples_muted()})?;
    if !ok{return Ok((vals,false))}
    if info.requires_extension()&&extension.is_none(){return Err(bad("WavPack declared float extension missing"))}
    let mut reader=None;let mut expected=None;
    if let Some(ext)=extension{if ext.len()<4{return Err(bad("WavPack float extension CRC extent"))}expected=Some(u32::from_le_bytes(ext[..4].try_into().unwrap()));reader=Some(wp::BitReader::new(&ext[4..]));}
    let mut crc=0xffffffffu32;
    let stride=if false_stereo{2}else{1};if vals.len()%stride!=0{return Err(bad("WavPack false-stereo float sample extent"))}
    for group in vals.chunks_exact_mut(stride){
        if false_stereo&&group[0]!=group[1]{return Err(bad("WavPack false-stereo float identity"))}
        let b=value(group[0],info,&mut reader)?;
        let mantissa=b&0x7fffff;let exp=(b>>23)&255;let sign=b>>31;
        crc=crc.wrapping_mul(3).wrapping_add(mantissa).wrapping_mul(3).wrapping_add(exp).wrapping_mul(3).wrapping_add(sign);
        group.fill(b as i32);
    }
    // WavPack rounds overflow payload bytes to 16-bit words. Bits used by
    // the profile must be present; final pad need not be zero.
    if reader.as_ref().is_some_and(|r|r.bits_remaining()>15){return Err(bad("WavPack unused float extension data"))}
    Ok((vals,expected.is_none_or(|v|v==crc)))
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn denormal_shift_is_clamped_by_anchor(){
  let info=wp::FloatInfo{float_flags:wp::FLOAT_SHIFT_SENT,float_shift:0,float_max_exp:4,float_norm_exp:127};
  let mut r=Some(wp::BitReader::new(&[5]));assert_eq!(value(0x12345,info,&mut r).unwrap(),(0x12345<<3)|5);assert_eq!(r.unwrap().bits_consumed(),3);
  let info=wp::FloatInfo{float_flags:0,..info};assert_eq!(value(0x800000,info,&mut None).unwrap(),4<<23);
 }
 #[test]fn low_anchor_literal_has_no_exponent_field(){
  let info=wp::FloatInfo{float_flags:wp::FLOAT_ZEROS_SENT,float_shift:0,float_max_exp:24,float_norm_exp:127};let mut w=wp::BitWriter::new();w.write_bits(1,1);w.write_bits(0x123456,23);w.write_bits(1,1);let bits=w.finish();
  let mut r=Some(wp::BitReader::new(&bits));assert_eq!(value(0,info,&mut r).unwrap(),0x80123456);assert_eq!(r.unwrap().bits_consumed(),25);assert!(value(0,info,&mut None).is_err());
 }
}
