//! Lossless FLOAT_DATA encoder admission uses unchanged IEEE-754 bit patterns.
//! The pinned raw float path lacks decorrelation metadata; add one identity
//! term (zero weight and zero adaptation) to ensure interoperable blocks.
use super::wp;
pub(super) fn encode(bits:&[i32],ch:u16,index:u32)->wp::Result<Vec<u8>>{
    let max_normal=bits.iter().map(|&v|((v as u32)>>23)&255).filter(|e|*e>0&&*e<255).max();
    let mut b=if max_normal.is_some_and(|e|e<25){
        // Low exponent anchors with literal/subnormal mixtures are not
        // interoperable in the pinned encoder. Encode an all-zero scaled
        // integer block and send exact float literals at a safe anchor.
        let zeros=vec![0;bits.len()];
        let mut b=if ch==1{wp::encode_block_mono(&zeros,4,index,wp::TOTAL_SAMPLES_UNKNOWN)?}else{wp::encode_block_stereo(&zeros,4,index,wp::TOTAL_SAMPLES_UNKNOWN)?};
        b[24]|=0x80;
        let neg_zero=bits.iter().any(|&v|v as u32==0x80000000);let flags=wp::FLOAT_ZEROS_SENT|if neg_zero{wp::FLOAT_NEG_ZEROS}else{0};
        let mut w=wp::BitWriter::new();let mut crc=0xffffffffu32;
        for &v in bits{let v=v as u32;let mantissa=v&0x7fffff;let exp=(v>>23)&255;let sign=v>>31;
            if v&0x7fffffff==0{w.write_bits(0,1);if neg_zero{w.write_bits(sign,1)}}else{w.write_bits(1,1);w.write_bits(mantissa,23);w.write_bits(exp,8);w.write_bits(sign,1);}
            crc=crc.wrapping_mul(3).wrapping_add(mantissa).wrapping_mul(3).wrapping_add(exp).wrapping_mul(3).wrapping_add(sign);
        }
        let mut payload=crc.to_le_bytes().to_vec();payload.extend(w.finish());if payload.len()%2!=0{payload.push(0)}
        let words=(payload.len()/2)as u32;let wl=words.to_le_bytes();let mut aux=vec![8,2,flags,0,126,127,0x8c,wl[0],wl[1],wl[2]];aux.extend(payload);
        let size=(b.len()-8+aux.len())as u32;b[4..8].copy_from_slice(&size.to_le_bytes());b.splice(32..32,aux);b
    }else{
        let pcm:Vec<f32>=bits.iter().map(|&v|f32::from_bits(v as u32)).collect();
        if ch==1{wp::encode_block_mono_float(&pcm,index,wp::TOTAL_SAMPLES_UNKNOWN)?}else{wp::encode_block_stereo_float(&pcm,index,wp::TOTAL_SAMPLES_UNKNOWN)?}
    };
    let mut meta=vec![0x42,1,6,0];
    if ch==1{meta.extend([0x43,1,0,0]);}else{meta.extend([3,1,0,0]);}
    meta.extend([4,ch as u8]);meta.resize(meta.len()+2*usize::from(ch),0);
    let size=(b.len()-8+meta.len())as u32;b[4..8].copy_from_slice(&size.to_le_bytes());b.splice(32..32,meta);Ok(b)
}

/// The pinned float fixup's denormal arithmetic is inaccurate for very
/// low exponent anchors without an overflow CRC. Handle only the literal
/// no-extension/no-fill shape ourselves through the same validated integer
/// entropy/CRC path; for other low anchors require the extension CRC.
pub(super) fn decode(input:&[u8])->super::Result<(Vec<i32>,bool)>{
    let (info,has_extension)=super::backend(||{
        let (block,_)=wp::parse_block(input)?;
        let info=block.find_sub_block(wp::SubBlockId::FloatInfo).ok_or(wp::Error::BlockMissingFloatInfo)?;
        Ok((wp::expand_float_info(info.payload)?,block.find_sub_block(wp::SubBlockId::PackedOverflowBits).is_some()))
    })?;
    if info.float_flags&!0x3f!=0||info.float_shift>31||info.float_norm_exp!=127{
        return Err(super::no("WavPack float metadata outside normalized IEEE profile"))
    }
    if info.float_max_exp<25&&!has_extension{
        if info.float_flags!=0{return Err(super::no("WavPack low-exponent float without extension CRC or literal profile"))}
        // Clear only the float format marker in an unpublished copy. The
        // primary CRC checks decoded scaled integers, independently of float
        // formatting. No extension payload exists in this branch.
        let mut integers=input.to_vec();integers[24]&=!0x80;
        let (mut vals,ok)=super::backend(||{let (b,_)=wp::parse_block(&integers)?;b.decode_samples_muted()})?;
        if !ok{return Ok((vals,false))}
        for v in &mut vals{
            let sign=if *v<0{0x80000000u32}else{0};
            let magnitude=u64::from(v.unsigned_abs())<<info.float_shift;
            if magnitude>0xffffff{return Err(super::bad("WavPack scaled float magnitude"))}
            if magnitude==0{*v=0;continue}
            let value=magnitude as u32;let missing=24-(32-value.leading_zeros());
            let exponent=i32::from(info.float_max_exp)-missing as i32;
            let bits=if exponent>0{sign|((exponent as u32)<<23)|((value<<missing)&0x7fffff)}else{
                let mantissa=magnitude<<info.float_max_exp.saturating_sub(1);
                if mantissa>0x7fffff{return Err(super::bad("WavPack denormal mantissa overflow"))}sign|mantissa as u32
            };
            *v=bits as i32;
        }
        Ok((vals,true))
    }else{
        super::backend(||{let (block,_)=wp::parse_block(input)?;block.decode_samples_muted()})
    }
}
