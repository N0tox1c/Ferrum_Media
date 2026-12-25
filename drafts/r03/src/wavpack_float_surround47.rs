//! Decode already-admitted FLOAT_DATA member sets one member at a time.
//! Each member uses the standalone CRC/fixup path; marker bits are changed
//! only in a private copy and never affect audio CRCs. Preserve wire lane order.
use super::{bad,cap,backend,float,Profile,Result,wp};
pub(super) fn decode(p:Profile,input:&[u8],frames:usize)->Result<(Vec<i32>,bool)>{
    let channels=usize::from(p.ch);let count=frames.checked_mul(channels).ok_or_else(||cap("WavPack float set output extent"))?;
    let mut pcm=Vec::new();pcm.try_reserve_exact(count).map_err(|_|cap("WavPack float set scratch allocation"))?;pcm.resize(count,0);
    let mut offset=0usize;let mut lane=0usize;
    while offset<input.len(){
        let (h,_)=backend(||wp::parse_block_header(&input[offset..]))?;
        let end=offset.checked_add(h.ck_size as usize+8).filter(|e|*e>=offset+32&&*e<=input.len()).ok_or_else(||bad("WavPack float member extent"))?;
        let width=usize::from(h.flags.channels_in_block());
        if !matches!(width,1|2)||lane+width>channels||h.block_samples as usize!=frames{return Err(bad("WavPack float member geometry"))}
        let mut member=input[offset..end].to_vec();member[25]|=0x18;
        let (samples,ok)=float::decode(&member)?;
        if !ok||samples.len()!=frames*width{return Err(bad("WavPack float member CRC or sample extent"))}
        for (frame,x) in samples.chunks_exact(width).enumerate(){pcm[frame*channels+lane..frame*channels+lane+width].copy_from_slice(x);}
        lane+=width;offset=end;
    }
    if lane!=channels{return Err(bad("WavPack float set missing channels"))}Ok((pcm,true))
}
