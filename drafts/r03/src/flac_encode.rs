//! Native frame-only FLAC encoder, variable blocking strategy. Input is
//! interleaved signed PCM16/24/32 in canonical FLAC order. Each channel independently chooses constant,
//! verbatim or order 0..4 fixed prediction with Rice-4 coding and one
//! partition. Bit costs include warmups and residual headers. No LPC search,
//! SSE/quantization, channel decorrelation, or external runtime codec.
//! A stream writer owns STREAMINFO, stream continuity, MD5, and the invariant
//! that a block smaller than 16 samples can only be the final block.
use crate::{MAX_FLAC_BLOCK_FRAMES, MAX_FLAC_FRAME_BYTES};
use fm_core::{ErrorKind, MediaError, Result};

const LAST_SAMPLE: u64 = (1 << 36) - 1;

fn invalid(m: &'static str) -> MediaError { MediaError::new(ErrorKind::InvalidData,m) }
fn limit(m: &'static str) -> MediaError { MediaError::new(ErrorKind::ResourceLimit,m) }
fn internal() -> MediaError { MediaError::new(ErrorKind::Internal,"FLAC encoder bit budget mismatch") }

fn crc8(data: &[u8]) -> u8 {
    let mut r=0u8;
    for &byte in data {
        r ^= byte;
        for _ in 0..8 { r=(r<<1)^if r&0x80!=0 {0x07} else {0}; }
    }
    r
}
fn crc16(data: &[u8]) -> u16 {
    let mut r=0u16;
    for &byte in data {
        r ^= u16::from(byte)<<8;
        for _ in 0..8 { r=(r<<1)^if r&0x8000!=0 {0x8005} else {0}; }
    }
    r
}

// Extended UTF-8-style unsigned integer (not Unicode). The seven-byte form
// uses FE plus six continuation bytes. Caller has validated the 36-bit limit.
fn number_field(mut n:u64)->([u8;7],usize) {
    let mut bytes=[0u8;7];
    if n<128 {bytes[0]=n as u8;return (bytes,1);}
    let bits=64-n.leading_zeros();
    let len=match bits {0..=11=>2,12..=16=>3,17..=21=>4,22..=26=>5,27..=31=>6,_=>7};
    for i in (1..len).rev(){bytes[i]=0x80|(n&63) as u8;n>>=6;}
    bytes[0]=(0xffu8<<(8-len))|n as u8;
    (bytes,len)
}

// A sample rate not representable by a frame field is inherited from
// STREAMINFO (code zero), never rounded. Extra bytes are big-endian.
fn rate_field(rate:u32)->(u8,[u8;2],usize) {
    let standard=match rate {
        88200=>1,176400=>2,192000=>3,8000=>4,16000=>5,22050=>6,24000=>7,
        32000=>8,44100=>9,48000=>10,96000=>11,_=>0
    };
    if standard!=0 {(standard,[0;2],0)}
    else if rate%1000==0 && rate/1000<=255 {(12,[(rate/1000) as u8,0],1)}
    else if rate<=65535 {(13,(rate as u16).to_be_bytes(),2)}
    else if rate%10==0 && rate/10<=65535 {(14,((rate/10) as u16).to_be_bytes(),2)}
    else {(0,[0;2],0)}
}

fn header(n:usize,rate:u32,channels:u16,number:u64,width:u8)->([u8;16],usize) {
    let mut h=[0u8;16];
    let (rc,extra,extra_len)=rate_field(rate);
    let bc=if n<=256 {6} else {7};
    h[..4].copy_from_slice(&[0xff,0xf9,(bc<<4)|rc,((channels-1) as u8)<<4|match width{16=>8,24=>12,32=>14,_=>unreachable!()}]);
    let (field,len)=number_field(number);
    h[4..4+len].copy_from_slice(&field[..len]);
    let mut i=4+len;
    if n<=256 {h[i]=(n-1) as u8;i+=1;} else {
        h[i..i+2].copy_from_slice(&((n-1) as u16).to_be_bytes());i+=2;
    }
    h[i..i+extra_len].copy_from_slice(&extra[..extra_len]);i+=extra_len;
    h[i]=crc8(&h[..i]);
    (h,i+1)
}

#[derive(Clone,Copy)]
struct Lane<'a,T:Copy+Into<i32>> { data:&'a [T], stride:usize, index:usize, n:usize, width:u8 }
impl<T:Copy+Into<i32>> Lane<'_,T> {
    fn x(self,i:usize)->i32 {self.data[i*self.stride+self.index].into()}
    // Forward finite differences. Even order 4 is bounded by
    // sum(abs(binomial(4,k)))*2^31 <= 2^35, safely inside i64.
    fn residual(self,i:usize,order:usize)->i64 {
        let x=|t|i64::from(self.x(t));let v=x(i);
        match order {
            0=>v,1=>v-x(i-1),2=>v-2*x(i-1)+x(i-2),
            3=>v-3*x(i-1)+3*x(i-2)-x(i-3),
            4=>v-4*x(i-1)+6*x(i-2)-4*x(i-3)+x(i-4),
            _=>unreachable!("finite difference order selected internally"),
        }
    }
}
fn fold(r:i64)->Option<u32> {if !(-2147483647..=2147483647).contains(&r){return None}Some(if r<0 {(2*(-r)-1) as u32} else {(2*r) as u32})}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum Coding {Constant,Verbatim,Fixed{order:usize,k:u8}}
#[derive(Clone,Copy,Debug)]
struct Plan {coding:Coding,bits:usize} // includes its eight-bit subframe header
fn plan<T:Copy+Into<i32>>(x:Lane<'_,T>)->Plan {
    let constant=(1..x.n).all(|i|x.x(i)==x.x(0));
    let mut best=if constant {Plan{coding:Coding::Constant,bits:8+usize::from(x.width)}}
        else {Plan{coding:Coding::Verbatim,bits:8+usize::from(x.width)*x.n}};
    // Any fixed plan needs >= 18+n bits: 18 header bits, at least one per
    // residual, and 16 per warmup. For very short final constant blocks,
    // a fixed predictor can still beat the 24-bit constant subframe.
    if constant && x.n>=6 {return best;}
    'orders:for order in 0..=4.min(x.n-1) {
        let mut quotients=[0u64;31];
        let count=if x.width==32{31}else{15};
        for i in order..x.n {
            let Some(u)=fold(x.residual(i,order))else{continue 'orders};
            for (k,sum) in quotients[..count].iter_mut().enumerate(){*sum+=u64::from(u>>k);}
        }
        for (k,&q) in quotients[..count].iter().enumerate() {
            // Fixed header, warmups, Rice method (2), partition order (4),
            // Rice parameter (4); each residual uses unary q+1 and k bits.
            let fixed=8+usize::from(x.width)*order+2+4+(if k>=15{5}else{4})+(x.n-order)*(k+1);
            let bits=fixed as u64+q;
            if bits < best.bits as u64 {
                best=Plan{coding:Coding::Fixed{order,k:k as u8},bits:bits as usize};
            }
        }
    }
    best
}

// Writes only to a preflighted zeroed slice. The ORs never touch padding;
// skipping unary zeros is O(1), not proportional to a quotient.
struct Bits<'a> { out:&'a mut [u8], pos:usize }
impl Bits<'_> {
    fn skip_zero(&mut self,n:usize)->Result<()> {
        self.pos=self.pos.checked_add(n).filter(|v|*v<=self.out.len()*8).ok_or_else(internal)?;
        Ok(())
    }
    fn put(&mut self,value:u32,n:u8)->Result<()> {
        let mut left=usize::from(n);
        if left>32 || self.pos+left>self.out.len()*8 {return Err(internal());}
        while left!=0 {
            let free=8-self.pos%8;
            let take=free.min(left);
            left-=take;
            let b=(value>>left)&((1<<take)-1);
            self.out[self.pos/8]|=(b as u8)<<(free-take);
            self.pos+=take;
        }
        Ok(())
    }
    fn sample(&mut self,x:i32,width:u8)->Result<()> {self.put(x as u32,width)}
}

fn subframe<T:Copy+Into<i32>>(bits:&mut Bits<'_>,x:Lane<'_,T>,p:Plan)->Result<()> {
    let start=bits.pos;
    match p.coding {
        Coding::Constant=>{bits.put(0,8)?;bits.sample(x.x(0),x.width)?;}
        Coding::Verbatim=>{bits.put(2,8)?;for i in 0..x.n {bits.sample(x.x(i),x.width)?;}}
        Coding::Fixed{order,k}=>{
            // zero pad, six-bit type 001xxx for fixed, no wasted-bits flag
            bits.put(((8+order)<<1) as u32,8)?;
            for i in 0..order {bits.sample(x.x(i),x.width)?;}
            bits.put(u32::from(k>=15),2)?;bits.put(0,4)?;bits.put(u32::from(k),if k>=15{5}else{4})?;
            for i in order..x.n {
                let u=fold(x.residual(i,order)).ok_or_else(internal)?;
                bits.skip_zero((u>>k) as usize)?;
                let low_mask=(1u32<<k)-1;
                bits.put((1<<k)|(u&low_mask),k+1)?;
            }
        }
    }
    if bits.pos-start!=p.bits {return Err(internal());}
    Ok(())
}

/// Emit exactly one CRC-protected native FLAC frame (no marker, metadata or
/// container). Valid input: mono/stereo interleaved signed 16-bit samples,
/// nonzero rate <=384000 Hz, 1..4096 sample frames, absolute 36-bit PCM
/// starting sample number. Caller supplies the same rate in STREAMINFO.
pub fn encode_frame(samples:&[i16],rate:u32,channels:u16,sample_number:u64)->Result<Vec<u8>> {
    encode_width(samples,rate,channels,sample_number,16)
}
pub fn encode_frame24(samples:&[i32],rate:u32,channels:u16,sample_number:u64)->Result<Vec<u8>> {
    if samples.iter().any(|&v|!(-8388608..=8388607).contains(&v)){return Err(invalid("FLAC PCM24 sample exceeds signed width"));}
    encode_width(samples,rate,channels,sample_number,24)
}
pub fn encode_frame32(samples:&[i32],rate:u32,channels:u16,sample_number:u64)->Result<Vec<u8>> {
    encode_width(samples,rate,channels,sample_number,32)
}
fn encode_width<T:Copy+Into<i32>>(samples:&[T],rate:u32,channels:u16,sample_number:u64,width:u8)->Result<Vec<u8>> {
    if rate==0 {return Err(invalid("FLAC rate is zero"));}
    if rate>384_000 || !(1..=8).contains(&channels) {
        return Err(MediaError::new(ErrorKind::Unsupported,"FLAC PCM16/24/32 encoder requires 1–8 channels at <=384000 Hz"));
    }
    let stride=usize::from(channels);
    if samples.is_empty() || samples.len()%stride!=0 {return Err(invalid("empty or incomplete FLAC sample frame"));}
    let n=samples.len()/stride;
    if n>MAX_FLAC_BLOCK_FRAMES {return Err(limit("FLAC block exceeds 4096 samples per channel"));}
    if sample_number.checked_add(n as u64-1).is_none_or(|last|last>LAST_SAMPLE) {
        return Err(invalid("FLAC sample number/span exceeds 36 bits"));
    }

    let (head,h)=header(n,rate,channels,sample_number,width);
    let lane=|index|Lane{data:samples,stride,index,n,width};
    let mut plans=[Plan{coding:Coding::Constant,bits:0};8];
    let mut total_bits=0usize;
    for (i,p) in plans[..stride].iter_mut().enumerate() {*p=plan(lane(i));total_bits+=p.bits;}
    let size=h+total_bits.div_ceil(8)+2;
    if size>MAX_FLAC_FRAME_BYTES {return Err(limit("FLAC encoded frame exceeds 64 KiB"));}
    let mut out=Vec::new();
    out.try_reserve_exact(size).map_err(|_|limit("FLAC frame allocation failed"))?;
    out.extend_from_slice(&head[..h]);out.resize(size,0);
    {
        let mut bits=Bits {out:&mut out[h..size-2],pos:0};
        for (i,&p) in plans[..stride].iter().enumerate() {subframe(&mut bits,lane(i),p)?;}
        if bits.pos!=total_bits {return Err(internal());}
    }
    let crc=crc16(&out[..size-2]);
    out[size-2..].copy_from_slice(&crc.to_be_bytes());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn selected(x:&[i16])->Coding {plan(Lane{data:x,stride:1,n:x.len(),index:0,width:16}).coding}
    #[test]
    fn pcm32_extrema_and_rice5_prediction() {
        let edges=[i32::MIN,i32::MAX,-1,0,1,1234567];
        let f=encode_frame32(&edges,48000,2,0).unwrap();
        assert_eq!(crate::flac_decode::decode_frame_width(&f,48000,2,32).unwrap().pcm,edges);
        assert!(fold(i64::from(i32::MIN)).is_none());
        assert!(fold(4294967295).is_none());
        let mut state=1234u32;let mut v=12345678i32;let mut samples=Vec::new();
        for _ in 0..1024{state=state.wrapping_mul(1664525).wrapping_add(1013904223);v+=(state%700001) as i32-350000;samples.push(v)}
        let coding=plan(Lane{data:&samples,stride:1,n:samples.len(),index:0,width:32}).coding;
        assert!(matches!(coding,Coding::Fixed{k,..} if k>=15));
        let f=encode_frame32(&samples,48000,1,0).unwrap();
        assert_eq!(crate::flac_decode::decode_frame_width(&f,48000,1,32).unwrap().pcm,samples);
    }
    #[test]
    fn pcm24_signed_extrema_and_width_negotiation() {
        let v=[-8388608i32,8388607,0,-1,1,1234567];
        let f=encode_frame24(&v,48000,2,42).unwrap();
        let d=crate::flac_decode::decode_frame_width(&f,48000,2,24).unwrap();
        assert_eq!(d.pcm,v);
        assert_eq!(d.number,42);
        assert!(crate::flac_decode::decode_frame(&f,48000,2).is_err());
        assert!(encode_frame24(&[8388608],48000,1,0).is_err());
        assert!(encode_frame24(&[-8388609],48000,1,0).is_err());
    }

    #[test]
    fn golden_constant_frame_and_check_polynomials() {
        assert_eq!(crc8(b"123456789"),0xf4);
        assert_eq!(crc16(b"123456789"),0xfee8);
        let got=encode_frame(&[0;16],8000,1,0).unwrap();
        assert_eq!(got,[0xff,0xf9,0x64,0x08,0,15,0xac,0,0,0,0x20,0xf4]);
        assert_eq!(crc16(&got),0);
    }
    #[test]
    fn shortest_number_fields_and_exact_rate_representations() {
        for (x,expected) in [
            (0,&[0][..]),(127,&[0x7f]),(128,&[0xc2,0x80]),
            (0x7ff,&[0xdf,0xbf]),(0x800,&[0xe0,0xa0,0x80]),
            (0xffff,&[0xef,0xbf,0xbf]),(0x10000,&[0xf0,0x90,0x80,0x80]),
            (1<<21,&[0xf8,0x88,0x80,0x80,0x80]),
            (1<<26,&[0xfc,0x84,0x80,0x80,0x80,0x80]),
            (1<<31,&[0xfe,0x82,0x80,0x80,0x80,0x80,0x80]),
            (LAST_SAMPLE,&[0xfe,0xbf,0xbf,0xbf,0xbf,0xbf,0xbf])] {
            let (field,n)=number_field(x);assert_eq!(&field[..n],expected);
        }
        assert_eq!(rate_field(44100),(9,[0;2],0));
        assert_eq!(rate_field(111000),(12,[111,0],1));
        assert_eq!(rate_field(12345),(13,[0x30,0x39],2));
        assert_eq!(rate_field(384000),(14,[0x96,0x00],2));
        assert_eq!(rate_field(123457),(0,[0,0],0));
        for n in [1,16,255,256,257,4096] {
            let encoded=encode_frame(&vec![-3;n],123457,1,0).unwrap();
            assert_eq!(encoded[2]>>4,if n<=256{6}else{7});
            assert_eq!(crc16(&encoded),0);
        }
    }
    #[test]
    fn fixed_predictions_compete_with_real_verbatim_and_constant_cost() {
        assert_eq!(selected(&[i16::MIN;511]),Coding::Constant);
        assert_eq!(selected(&[0;2]),Coding::Fixed{order:0,k:0});
        let ramp:Vec<_>=(0..128).map(|i|(i*31-4000) as i16).collect();
        assert_eq!(selected(&ramp),Coding::Fixed{order:2,k:0});
        let quad:Vec<_>=(0..128).map(|i|(i*i-7000) as i16).collect();
        assert_eq!(selected(&quad),Coding::Fixed{order:3,k:0});
        let cubic:Vec<_>=(-31..32).map(|i|(i*i*i) as i16).collect();
        assert_eq!(selected(&cubic),Coding::Fixed{order:4,k:0});
        let dense:Vec<_>=(0..256).map(|i|if i%3==0{1}else{-1}).collect();
        assert!(matches!(selected(&dense),Coding::Fixed{order:0,..}));
        let step:Vec<_>=(0..1024).map(|i|if i<512{-24}else{24}).collect();
        assert!(matches!(selected(&step),Coding::Fixed{order:1,..}));
        let mut state=1u32;
        let noise:Vec<i16>=(0..4096).map(|_|{state=state.wrapping_mul(1664525).wrapping_add(1013904223);(state>>16) as i16}).collect();
        assert_eq!(selected(&noise),Coding::Verbatim);
        let mut interleaved=Vec::new();
        for (i,&v) in noise.iter().enumerate(){interleaved.extend_from_slice(&[v,ramp[i%128]]);}
        let out=encode_frame(&interleaved,48000,2,8192).unwrap();
        assert_eq!(crc16(&out),0);
        assert!(out.len()<16*1024); // no better than verbatim lane, smooth other lane
    }
    #[test]
    fn surround_keeps_frame_byte_limit_not_an_unbounded_channel_multiplier(){
        let mut state=1u32;
        let noise:Vec<i32>=(0..8*4096).map(|_|{state=state.wrapping_mul(1664525).wrapping_add(1013904223);state as i32}).collect();
        assert_eq!(encode_frame32(&noise,48000,8,0).unwrap_err().kind,ErrorKind::ResourceLimit);
        let small=encode_frame32(&vec![0;8*4096],48000,8,0).unwrap();
        assert_eq!(crate::flac_decode::decode_frame_width(&small,48000,8,32).unwrap().pcm.len(),8*4096);
    }
    #[test]
    fn bounded_intake_and_short_final_block() {
        for (s,r,c,num) in [(&[][..],8000,1,0),(&[1,2,3],8000,2,0),
            (&[0],0,1,0),(&[0],500000,1,0),(&[0],8000,0,0),
            (&[0;9],8000,9,0),(&[0,0],8000,1,LAST_SAMPLE),
            (&[0],8000,1,u64::MAX)] {
            assert!(encode_frame(s,r,c,num).is_err());
        }
        assert!(encode_frame(&[32767],384000,1,LAST_SAMPLE).is_ok());
        assert_eq!(encode_frame(&vec![0;8194],8000,2,0).unwrap_err().kind,ErrorKind::ResourceLimit);
    }
}
