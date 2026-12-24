//! One complete FLAC audio frame, per RFC 9639 section 9. This packet API
//! has no stream sequencing or metadata parser; the caller supplies the rate,
//! channel count and selected integer depth for fields inherited from STREAMINFO.
//! Fixed/variable numbering is reported, not converted to an assumed PTS.
use fm_core::bit_cursor::{BitCursor, BitOrder};
use fm_core::{ErrorKind, MediaError, Result};
use crate::{MAX_FLAC_BLOCK_FRAMES, MAX_FLAC_FRAME_BYTES};

#[derive(Debug)]
pub struct DecodedFrame {
    pub pcm: Vec<i16>,
    pub frames: usize,
    pub number: u64,
    pub variable: bool,
}
#[derive(Debug)]
pub struct DecodedFrameWide {
    pub pcm: Vec<i32>, pub frames:usize, pub number:u64, pub variable:bool,
}
fn bad(m:&'static str)->MediaError {MediaError::new(ErrorKind::InvalidData,m)}
fn limit(m:&'static str)->MediaError {MediaError::new(ErrorKind::ResourceLimit,m)}
fn unsupported(m:&'static str)->MediaError {MediaError::new(ErrorKind::Unsupported,m)}

fn crc8(bytes:&[u8])->u8 {
    let mut r=0u8;
    for &b in bytes {r^=b; for _ in 0..8 {r=(r<<1)^if r&0x80!=0 {0x07} else {0};}}
    r
}
fn crc16(bytes:&[u8])->u16 {
    let mut r=0u16;
    for &b in bytes {r^=u16::from(b)<<8; for _ in 0..8 {r=(r<<1)^if r&0x8000!=0 {0x8005} else {0};}}
    r
}
fn number(b:&mut BitCursor<'_>,variable:bool)->Result<u64> {
    let first=b.read_bits(8)? as u8;
    let len=first.leading_ones() as usize;
    if len==0 {return Ok(u64::from(first));}
    if !(2..=if variable {7}else{6}).contains(&len) {return Err(bad("invalid FLAC coded number prefix"));}
    let mut n=u64::from(first & (0x7f>>len));
    for _ in 1..len {
        let c=b.read_bits(8)?;
        if c>>6!=2 {return Err(bad("invalid FLAC coded number continuation"));}
        n=(n<<6)|(c&63);
    }
    const MIN:[u64;8]=[0,0,1<<7,1<<11,1<<16,1<<21,1<<26,1<<31];
    if n<MIN[len] {return Err(bad("overlong FLAC coded number"));}
    Ok(n)
}
fn signed(b:&mut BitCursor<'_>,width:u8)->Result<i64>{
    if width==0 {return Ok(0);}
    let raw=b.read_bits(width)? as i64;
    let sign=1i64<<(width-1);
    Ok((raw^sign)-sign)
}
fn sample_ok(value:i64,width:u8)->bool {
    let half=1i64<<(width-1); value>=-half && value<half
}
fn unary(b:&mut BitCursor<'_>,max:u64)->Result<u64>{
    let mut n=0u64;
    // The immutable input window bounds total scanning work. Never allocate
    // or loop an output count derived from the quotient.
    loop {
        if b.read_bits(1)?!=0 {return Ok(n);}
        n+=1;
        if n>max {return Err(bad("unary value exceeds FLAC field range"));}
    }
}

fn residual(b:&mut BitCursor<'_>,n:usize,order:usize,mut emit:impl FnMut(i64)->Result<()>)->Result<()>{
    let param_bits=match b.read_bits(2)? {0=>4,1=>5,_=>return Err(bad("reserved FLAC residual method"))};
    let partitions=1usize<<(b.read_bits(4)? as usize);
    let per=n/partitions;
    // RFC 9639 §9.2.7 strictly requires per > order. The pinned FFmpeg
    // encoder emits per == order on some LPC inputs, and its decoder
    // accepts that case: partition 0 still includes its coding parameter,
    // but no residual values. Admit only this bounded interoperability
    // extension; negative residual counts and zero-size partitions fail.
    if n%partitions!=0 || per==0 || per<order {return Err(bad("invalid FLAC residual partition geometry"));}
    for p in 0..partitions {
        let k=b.read_bits(param_bits)? as u8;
        let count=per-if p==0 {order}else{0};
        if u64::from(k)==(1u64<<param_bits)-1 {
            let width=b.read_bits(5)? as u8;
            for _ in 0..count {emit(signed(b,width)?)?;}
        } else {
            // RFC 9639 excludes -2^31, hence largest folded code is 2^32-2.
            let max=u64::from(u32::MAX)-1;
            for _ in 0..count {
                let v=(unary(b,max>>k)?<<k)|b.read_bits(k)?;
                if v>max {return Err(bad("FLAC residual out of range"));}
                let r=(v>>1) as i64;
                emit(if v&1==0 {r}else{-1-r})?;
            }
        }
    }
    Ok(())
}

fn subframe(b:&mut BitCursor<'_>,n:usize,bits:u8)->Result<Vec<i64>>{
    if b.read_bits(1)?!=0 {return Err(bad("invalid FLAC subframe padding bit"));}
    let mode=b.read_bits(6)? as u8;
    let wasted=if b.read_bits(1)?!=0 {
        (unary(b,u64::from(bits-2))?+1) as u8
    } else {0};
    let width=bits-wasted;
    let mut out=Vec::new();
    out.try_reserve_exact(n).map_err(|_|limit("FLAC subframe allocation"))?;
    match mode {
        0=>{let s=signed(b,width)?;out.resize(n,s);}
        1=>for _ in 0..n {out.push(signed(b,width)?);},
        8..=12|32..=63=>{
            let fixed=mode<32;
            let order=usize::from(if fixed {mode-8} else {mode-31});
            if order>=n {return Err(bad("FLAC predictor order leaves no residual samples"));}
            for _ in 0..order {out.push(signed(b,width)?);}
            let mut coeff=[0i64;32];
            let shift=if fixed {
                const COEFFS:[&[i64];5]=[&[],&[1],&[2,-1],&[3,-3,1],&[4,-6,4,-1]];
                coeff[..order].copy_from_slice(COEFFS[order]);
                0
            } else {
                let precision=b.read_bits(4)? as u8+1;
                if precision==16 {return Err(bad("invalid FLAC LPC coefficient precision"));}
                let s=signed(b,5)?;
                if s<0 {return Err(bad("negative FLAC LPC shift is forbidden"));}
                for v in &mut coeff[..order] {*v=signed(b,precision)?;}
                s as u8
            };
            residual(b,n,order,|r| {
                let sum=coeff[..order].iter().zip(out.iter().rev()).try_fold(0i64,|acc,(c,s)|{
                    c.checked_mul(*s).and_then(|v|acc.checked_add(v)).ok_or_else(||bad("FLAC predictor overflow"))
                })?;
                let x=(sum>>shift).checked_add(r).ok_or_else(||bad("FLAC residual reconstruction overflow"))?;
                if !sample_ok(x,width) {return Err(bad("FLAC decoded sample exceeds subframe width"));}
                out.push(x); Ok(())
            })?;
        }
        _=>return Err(bad("reserved FLAC subframe type")),
    }
    // Every value fits 'width', and width+wasted is at most 33.
    if wasted!=0 {for x in &mut out {*x*=1i64<<wasted;}}
    Ok(out)
}

pub fn decode_frame(input:&[u8],rate:u32,channels:u16)->Result<DecodedFrame> {
    let d=decode_frame_width(input,rate,channels,16)?;
    let mut pcm=Vec::new(); pcm.try_reserve_exact(d.pcm.len()).map_err(|_|limit("FLAC PCM16 allocation"))?;
    pcm.extend(d.pcm.into_iter().map(|x|x as i16));
    Ok(DecodedFrame{pcm,frames:d.frames,number:d.number,variable:d.variable})
}
pub fn decode_frame_width(input:&[u8],rate:u32,channels:u16,width:u8)->Result<DecodedFrameWide> {
    if !matches!(width,16|24|32){return Err(unsupported("FLAC requires PCM16, PCM24 or PCM32 width"));}

    if input.len()>MAX_FLAC_FRAME_BYTES {return Err(limit("FLAC packet exceeds 64 KiB"));}
    if input.len()<8 {return Err(bad("short FLAC frame"));}
    if !(1..=0x0f_ffff).contains(&rate) || !(1..=8).contains(&channels) {return Err(unsupported("FLAC requires known positive rate and 1–8 channels"));}
    let end=input.len()-2;
    if crc16(&input[..end])!=u16::from_be_bytes([input[end],input[end+1]]) {return Err(bad("FLAC frame CRC16 mismatch"));}
    let mut b=BitCursor::new(&input[..end],BitOrder::MsbFirst)?;
    if b.read_bits(15)?!=0x7ffc {return Err(bad("invalid FLAC sync/reserved bit"));}
    let variable=b.read_bits(1)?!=0;
    let block_code=b.read_bits(4)?;
    let rate_code=b.read_bits(4)?;
    let assignment=b.read_bits(4)?;
    let coded_channels=match assignment {0..=7=>assignment+1,8..=10=>2,_=>return Err(bad("reserved FLAC channel assignment"))};
    if u64::from(channels)!=coded_channels {return Err(bad("FLAC channel assignment disagrees with profile"));}
    match b.read_bits(3)? {0=>(),4 if width==16=>(),6 if width==24=>(),7 if width==32=>(),3=>return Err(bad("reserved FLAC sample width")),_=>return Err(unsupported("FLAC sample width differs from selected profile"))}
    if b.read_bits(1)?!=0 {return Err(bad("reserved FLAC frame header bit"));}
    let number=number(&mut b,variable)?;
    let frames=match block_code {
        0=>return Err(bad("reserved FLAC block size")),1=>192,2..=5=>576<<(block_code-2),
        6=>b.read_bits(8)? as usize+1,7=>b.read_bits(16)? as usize+1,8..=15=>1usize<<block_code,
        _=>unreachable!(),
    };
    if frames==65536 {return Err(bad("forbidden FLAC block size"));}
    if frames>MAX_FLAC_BLOCK_FRAMES {return Err(limit("FLAC decoded frame limit exceeded"));}
    // A variable-block coded number is the first sample position. Every
    // decoded position must fit the FLAC 36-bit sample domain. In a fixed
    // block stream this field is instead a frame index, not a sample offset.
    if variable && number.checked_add(frames as u64 - 1).is_none_or(|last|last >= 1u64<<36) {
        return Err(bad("FLAC variable-block sample number/span exceeds 36 bits"));
    }
    let coded_rate=match rate_code {
        0=>rate,1..=11=>[88200,176400,192000,8000,16000,22050,24000,32000,44100,48000,96000][rate_code as usize-1],
        12=>b.read_bits(8)? as u32*1000,13=>b.read_bits(16)? as u32,14=>b.read_bits(16)? as u32*10,
        _=>return Err(bad("forbidden FLAC sample rate code")),
    };
    if coded_rate!=rate {return Err(bad("FLAC frame rate disagrees with expected rate"));}
    let h=b.position_bits()/8;
    if b.read_bits(8)? as u8!=crc8(&input[..h]) {return Err(bad("FLAC header CRC8 mismatch"));}

    let mut lanes=Vec::with_capacity(usize::from(channels));
    for c in 0..channels {
        let side=(assignment==9 && c==0) || (matches!(assignment,8|10) && c==1);
        lanes.push(subframe(&mut b,frames,width+u8::from(side))?);
    }
    let padding=((8-b.position_bits()%8)%8) as u8;
    if b.read_bits(padding)?!=0 || b.remaining_bits()!=0 {return Err(bad("nonzero FLAC padding or trailing data"));}

    let mut pcm=Vec::new();
    pcm.try_reserve_exact(frames*usize::from(channels)).map_err(|_|limit("FLAC PCM allocation"))?;
    let restored=|s:i64|if sample_ok(s,width){Ok(s as i32)}else{Err(bad("restored FLAC channel outside selected PCM width"))};
    for i in 0..frames {
        if assignment<=7 {
            for lane in &lanes {pcm.push(restored(lane[i])?);}
        } else {
            let (x,y)=(lanes[0][i],lanes[1][i]);
            let (left,right)=match assignment {
                8=>(x,x-y),9=>(x+y,y),10=>{let l=x+((y+1)>>1);(l,l-y)},_=>unreachable!(),
            };
            pcm.push(restored(left)?); pcm.push(restored(right)?);
        }
    }
    Ok(DecodedFrameWide {pcm,frames,number,variable})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Default)]
    struct Bits {v:Vec<u8>,n:usize}
    impl Bits {
        fn u(&mut self,w:u8,x:u64){for i in (0..w).rev(){if self.n%8==0{self.v.push(0);}let pos=self.n/8;
            self.v[pos]|=(((x>>i)&1) as u8)<<(7-self.n%8);self.n+=1;}}
        fn s(&mut self,w:u8,x:i64){self.u(w,x as u64);}
    }
    fn seal(mut v:Vec<u8>)->Vec<u8>{let crc=crc16(&v);v.extend_from_slice(&crc.to_be_bytes());v}
    fn frame(mut header:Vec<u8>,body:&[u8])->Vec<u8> {
        header.push(crc8(&header));header.extend_from_slice(body);seal(header)
    }
    fn mono(n:usize,b:&Bits)->Vec<u8>{frame(vec![0xff,0xf8,0x64,0x08,0,(n-1) as u8],&b.v)}
    fn fixed(o:u8)->Bits{let mut b=Bits::default();b.u(8,16+u64::from(o)*2);for i in 0..o{b.s(16,i64::from(i)+1);}b}
    #[test]
    fn published_one_sample_vector_including_wasted_bits_and_both_crcs(){
        // Frame payload and PCM from RFC 9639, Appendix D.1 (not an FFmpeg fixture).
        let q=[0xff,0xf8,0x69,0x18,0,0,0xbf,3,0x58,0xfd,3,0x12,0x8b,0xaa,0x9a];
        let d=decode_frame(&q,44100,2).unwrap();
        assert_eq!((d.frames,d.number,d.variable),(1,0,false));assert_eq!(d.pcm,[25588,10416]);
        assert_eq!(crc8(b"123456789"),0xf4);assert_eq!(crc16(b"123456789"),0xfee8);
        for i in [3,6,8,13,14] {let mut corrupt=q;corrupt[i]^=1;assert!(decode_frame(&corrupt,44100,2).is_err());}
        let mut bad_crc8=q[..13].to_vec();bad_crc8[6]^=1;
        assert!(decode_frame(&seal(bad_crc8),44100,2).unwrap_err().message.contains("CRC8"));
    }
    #[test]
    fn fixed_orders_zero_through_four_and_lpc_order32(){
        for o in 0..=4 {
            let mut b=fixed(o); b.u(2,0);b.u(4,0);b.u(4,15);b.u(5,0);
            let d=decode_frame(&mono(8,&b),8000,1).unwrap();
            let want:Vec<i16>=match o {0=>vec![0;8],1=>vec![1;8],_ =>(1..=8).collect()};
            assert_eq!(d.pcm,want);
        }
        let mut b=Bits::default();b.u(8,126); // LPC order 32
        for n in 0..32 {b.s(16,n);}
        b.u(4,2);b.s(5,1); // precision 3, shift 1, use coefficient 2 for most recent
        b.s(3,2);for _ in 1..32{b.s(3,0);}
        b.u(2,1);b.u(4,0);b.u(5,31);b.u(5,2);b.s(2,-1);
        let d=decode_frame(&mono(33,&b),8000,1).unwrap();
        assert_eq!(d.pcm[31..],[31,30]);
    }
    #[test]
    fn rice4_rice5_two_partitions_and_signed_unfolding(){
        for method in [0,1] {
            let mut b=fixed(1);b.u(2,method);b.u(4,1);
            let w=4+method as u8;
            b.u(w,1); // first partition (n=4 minus one warmup): +1,-1,0
            b.u(3,0b010);b.u(2,0b11);b.u(2,0b10);
            b.u(w,(1<<w)-1);b.u(5,3);
            for v in [2,-2,0,1] {b.s(3,v);}
            assert_eq!(decode_frame(&mono(8,&b),8000,1).unwrap().pcm,[1,2,1,1,3,1,1,2]);
        }
        let mut b=fixed(2);b.u(2,0);b.u(4,2);b.u(4,15);b.u(5,0);
        assert!(decode_frame(&mono(8,&b),8000,1).is_err()); // truncated later partitions
    }
    #[test]
    fn ffmpeg_empty_first_residual_partition_consumes_its_parameter() {
        // FFmpeg-compatible extension, not strict RFC 9639 conformance.
        for method in [0u64,1] {
            for escaped in [false,true] {
                let mut b=fixed(2); b.u(2,method); b.u(4,2); // 4 partitions, per=order=2
                let w=4+method as u8;
                if escaped { b.u(w,(1<<w)-1);b.u(5,3); } else {b.u(w,1);}
                // No residual samples in partition 0. Remaining 3 partitions are all zeros.
                for _ in 0..3 { b.u(w,(1<<w)-1);b.u(5,0); }
                assert_eq!(decode_frame(&mono(8,&b),8000,1).unwrap().pcm,[1,2,3,4,5,6,7,8]);
                b.v.pop();assert!(decode_frame(&mono(8,&b),8000,1).is_err());
            }
        }
        // Predictor order 3 cannot fit 2 samples/partition. Ensure checked rejection.
        let mut b=fixed(3);b.u(2,0);b.u(4,2);
        assert!(decode_frame(&mono(8,&b),8000,1).unwrap_err().message.contains("geometry"));
        let mut b=fixed(0);b.u(2,0);b.u(4,4);
        assert!(decode_frame(&mono(8,&b),8000,1).unwrap_err().message.contains("geometry"));
    }
    #[test]
    fn assignments_and_odd_side_include_both_pcm_extremes(){
        for (assign,x,y) in [(8,-32768,-65535),(9,-65535,32767),(10,-1,-65535)] {
            let mut b=Bits::default();b.u(8,0);b.s(if assign==9{17}else{16},x);
            b.u(8,0);b.s(if assign==9{16}else{17},y);
            let q=frame(vec![0xff,0xf8,0x64,(assign<<4)|8,0,1],&b.v);
            assert_eq!(decode_frame(&q,8000,2).unwrap().pcm,[-32768,32767,-32768,32767]);
        }
        let mut b=Bits::default();b.u(8,0);b.s(16,32767);b.u(8,0);b.s(17,-65535);
        assert!(decode_frame(&frame(vec![0xff,0xf8,0x64,0x88,0,0],&b.v),8000,2).is_err());
    }
    #[test]
    fn pcm32_decorrelated_side_uses_full_33_bit_domain(){
        for (assign,x,y) in [(8,-2147483648i64,-4294967295i64),(9,-4294967295,2147483647),(10,-1,-4294967295)] {
            let mut b=Bits::default();b.u(8,0);b.s(if assign==9{33}else{32},x);
            b.u(8,0);b.s(if assign==9{32}else{33},y);
            let q=frame(vec![0xff,0xf8,0x64,(assign<<4)|14,0,1],&b.v);
            assert_eq!(decode_frame_width(&q,8000,2,32).unwrap().pcm,[i32::MIN,i32::MAX,i32::MIN,i32::MAX]);
            assert!(decode_frame_width(&q,8000,2,24).is_err());
        }
    }
    #[test]
    fn extended_number_and_explicit_sample_rates_validate_before_decode(){
        let body=[2,0xff,0xfe]; // verbatim -2, one sample
        let q=frame(vec![0xff,0xf9,0x7d,0,0xfe,0xbf,0xbf,0xbf,0xbf,0xbf,0xbf,0,0,0x1f,0x40],&body);
        let d=decode_frame(&q,8000,1).unwrap();assert_eq!((d.variable,d.number,d.pcm),(true,(1u64<<36)-1,vec![-2]));
        for (code,extra) in [(0xc,&[8][..]),(0xd,&[0x1f,0x40]),(0xe,&[0x03,0x20])] {
            let mut h=vec![0xff,0xf8,0x60|code,0x08,0xc2,0x80,0]; h.extend_from_slice(extra);
            let q=frame(h,&body);assert_eq!(decode_frame(&q,8000,1).unwrap().number,128);
            assert!(decode_frame(&q,44100,1).is_err());
        }
        for num in [&[0xc0,0x80][..],&[0xc2,0xff],&[0xfe,0xbf,0xbf,0xbf,0xbf,0xbf,0xbf],&[0x80]]{
            let mut h=vec![0xff,0xf8,0x64,0x08];h.extend_from_slice(num);h.push(0);
            assert!(decode_frame(&frame(h,&body),8000,1).is_err());
        }
    }
    #[test]
    fn variable_sample_span_checks_its_last_position_but_not_a_fixed_frame_index(){
        let body=[0,0xff,0xff]; // constant -1, independent of block length
        let make=|start_low:u8,minus_one:u8|frame(
            vec![0xff,0xf9,0x64,0x08,0xfe,0xbf,0xbf,0xbf,0xbf,0xbf,start_low,minus_one],&body);
        let last=(1u64<<36)-1;
        let one=decode_frame(&make(0xbf,0),8000,1).unwrap();
        assert_eq!((one.number,one.pcm),(last,vec![-1]));
        let two=decode_frame(&make(0xbe,1),8000,1).unwrap();
        assert_eq!((two.number,two.pcm),(last-1,vec![-1,-1]));
        let err=decode_frame(&make(0xbf,1),8000,1).unwrap_err();
        assert_eq!(err.kind,ErrorKind::InvalidData);
        assert!(err.message.contains("sample number/span"));
        let fixed=frame(vec![0xff,0xf8,0x64,0x08,0xfd,0xbf,0xbf,0xbf,0xbf,0xbf,1],&body);
        let d=decode_frame(&fixed,8000,1).unwrap();
        assert_eq!((d.variable,d.number,d.pcm),(false,(1u64<<31)-1,vec![-1,-1]));
    }
    #[test]
    fn rejects_trailing_reserved_nonzero_padding_oversize_and_prediction_overflow(){
        let mut b=fixed(0);b.u(2,0);b.u(4,0);b.u(4,0);b.u(1,1);
        assert_eq!(decode_frame(&mono(1,&b),8000,1).unwrap().pcm,[0]);
        let mut pad=b.v.clone();*pad.last_mut().unwrap()|=1;
        assert!(decode_frame(&frame(vec![0xff,0xf8,0x64,8,0,0],&pad),8000,1).is_err());
        b.v.push(0);assert!(decode_frame(&mono(1,&b),8000,1).is_err());
        for body in [&[0x80,0,0][..], &[0x04,0,0], &[1,0,0,0], &[16,0xff,0]]{
            assert!(decode_frame(&frame(vec![0xff,0xf8,0x64,8,0,0],body),8000,1).is_err());
        }
        let mut b=Bits::default();b.u(8,18);b.s(16,32767);b.u(2,0);b.u(4,0);b.u(4,15);b.u(5,2);b.s(2,1);
        assert!(decode_frame(&mono(2,&b),8000,1).is_err());
        let bad=frame(vec![0xff,0xf8,0xd4,8,0],&[0,0,0]);
        assert_eq!(decode_frame(&bad,8000,1).unwrap_err().kind,ErrorKind::ResourceLimit);
        assert!(decode_frame(&vec![0;MAX_FLAC_FRAME_BYTES+1],8000,1).is_err());
    }
}
