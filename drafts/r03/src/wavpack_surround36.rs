//! Strict single member-set framing; never infer a speaker mask from count alone.
use super::{bad,no,Profile,Result,wp,backend,MAX_CODED,encode_int32_identity,float,SampleId};
pub(super) fn mask(ch:u16)->u32 {match ch{3=>7,4=>0x33,5=>0x37,6=>0x3f,7=>0x70f,8=>0x63f,_=>0}}
pub(super) fn check(p:Profile,b:&[u8],n:usize)->Result<()> {
 if b.len()>MAX_CODED{return Err(bad("WavPack set length"))}
 let info=backend(||wp::stream_channel_info(b))?.ok_or_else(||no("missing WavPack channel info"))?;
 if info.count!=p.ch as u8||info.mask!=mask(p.ch){return Err(no("WavPack channel mask"))}
 let mut off=0;let mut channels=0;let mut idx=None;let mut total=None;
 while off<b.len(){
  let (h,_)=backend(||wp::parse_block_header(&b[off..]))?;let end=off.checked_add(h.ck_size as usize+8).filter(|e|*e>=off+32&&*e<=b.len()).ok_or_else(||bad("member extent"))?;
  let flags=u32::from_le_bytes(b[off+24..off+28].try_into().unwrap());let f=h.flags;
  if (flags&0x800!=0)!=(off==0)||(flags&0x1000!=0)!=(end==b.len())||h.block_samples as usize!=n||idx.is_some_and(|v|v!=h.block_index)||!f.is_lossless()||f.float_data!=(p.sample==SampleId::F32Le)||(f.float_data&&f.int32_mode)||usize::from(f.bytes_per_sample())!=p.width()||f.left_shift!=0||f.standard_sample_rate()!=Some(p.rate)||f.is_experimental()||f.reserved_bit_27||h.track_number!=0||h.track_sub_index!=0{return Err(no("WavPack member profile"))}
  let stop=h.block_index.checked_add(h.block_samples).ok_or_else(||bad("member index overflow"))?;
  if total.is_some_and(|t|t!=h.total_samples&&h.total_samples!=0)|| (h.total_samples!=wp::TOTAL_SAMPLES_UNKNOWN && !(h.total_samples==0 && (off!=0||h.block_index!=0)) && stop>h.total_samples)||f.hybrid_shaping||f.hybrid_profile!=0||f.hybrid_noise_shaping_iir{return Err(bad("member total/flags"))}
  if off==0{total=Some(h.total_samples);}idx=Some(h.block_index);channels+=u16::from(f.channels_in_block());if channels>p.ch{return Err(bad("too many lanes"))}off=end;
 }if channels!=p.ch{return Err(bad("member channel count"))}Ok(())
}
pub(super) fn encode(samples:&[i32],ch:u16,index:u32,width:u8,is_float:bool)->wp::Result<Vec<u8>>{
 let mut set=Vec::new();
 for c in 0..ch{
  let lane:Vec<i32>=samples.iter().skip(usize::from(c)).step_by(usize::from(ch)).copied().collect();
  let mut b=if is_float{float::encode(&lane,1,index)?}else if width==4{encode_int32_identity(&lane,1,index)?}else{wp::encode_block_mono_auto(&lane,wp::DecorrProfile::Fast,width,index,wp::TOTAL_SAMPLES_UNKNOWN)?};
  let flags=u32::from_le_bytes(b[24..28].try_into().unwrap()) & !0x1800;
  let marker=if c==0{0x800}else if c+1==ch{0x1000}else{0};
  b[24..28].copy_from_slice(&(flags|marker).to_le_bytes());
  if c==0{
   let m=mask(ch).to_le_bytes();
   // Canonical 6.1/7.1 use the second speaker-mask byte. The
   // three-byte metadata payload has the WavPack odd-length flag and pad.
   let meta=if ch<=6{vec![13,1,ch as u8,m[0]]}else{vec![0x4d,2,ch as u8,m[0],m[1],0]};
   let size=(b.len()-8+meta.len()) as u32;b[4..8].copy_from_slice(&size.to_le_bytes());b.splice(32..32,meta);
  }
  set.extend_from_slice(&b);
 }Ok(set)
}
