//! Baseline sequential JPEG for full-range 8-bit grayscale or planar Y/Cb/Cr
//! 4:4:4, 4:2:2, 4:2:0. Chroma is already sampled by the caller; no RGB
//! conversion, chroma resampling or range remapping is performed.
//! Each packet is a self-contained SOI..EOI image (no AVI markers, global
//! tables, restart intervals or external metadata). This is a fixed lossy
//! coding policy, not quality-setting or byte-stream parity with libavcodec.
use crate::video::VideoShape;
use fm_core::layout::PixelId;
use fm_core::{ErrorKind, MediaError, Result};

fn limit(m: &'static str)->MediaError { MediaError::new(ErrorKind::ResourceLimit,m) }
fn invalid(m: &'static str)->MediaError { MediaError::new(ErrorKind::InvalidData,m) }

// Rounded orthonormal 8-point DCT-II basis, Q14:
// 2^14 * C(u)/2 * cos((2*x+1)*u*pi/16), C(0)=1/sqrt(2), C(u>0)=1.
const BASIS:[[i32;8];8]=[
 [5793,5793,5793,5793,5793,5793,5793,5793],
 [8035,6811,4551,1598,-1598,-4551,-6811,-8035],
 [7568,3135,-3135,-7568,-7568,-3135,3135,7568],
 [6811,-1598,-8035,-4551,4551,8035,1598,-6811],
 [5793,-5793,-5793,5793,5793,-5793,-5793,5793],
 [4551,-8035,1598,6811,-6811,-1598,8035,-4551],
 [3135,-7568,7568,-3135,-3135,7568,-7568,3135],
 [1598,-4551,6811,-8035,8035,-6811,4551,-1598],
];
const ZZ:[usize;64]=[
 0,1,8,16,9,2,3,10,17,24,32,25,18,11,4,5,12,19,26,33,40,48,41,34,
 27,20,13,6,7,14,21,28,35,42,49,56,57,50,43,36,29,22,15,23,30,37,
 44,51,58,59,52,45,38,31,39,46,53,60,61,54,47,55,62,63,
];
fn quantum(i:usize)->u8 { (4+(i/8)+(i%8)) as u8 }

// Replicate the final row/column for edge blocks. No padding pixels are
// advertised in the coded dimensions. i32 row sums fit: 8*128*8035;
// i64 column sums fit even before the single signed rounding/quantization.
fn block(input:&[u8],w:usize,h:usize,x:usize,y:usize)->[i16;64] {
    let mut row=[[0i32;8];8];
    for (dy,r) in row.iter_mut().enumerate() {
        let start=(y+dy).min(h-1)*w;
        let mut pixels=[0;8];
        for (dx,v) in pixels.iter_mut().enumerate() {*v=i32::from(input[start+(x+dx).min(w-1)])-128;}
        for (u,b) in BASIS.iter().enumerate() {
            r[u]=pixels.iter().zip(b).map(|(&p,&a)|p*a).sum();
        }
    }
    let mut out=[0i16;64];
    for (v,b) in BASIS.iter().enumerate() {for u in 0..8 {
        let s:i64=row.iter().zip(b).map(|(r,&a)|i64::from(r[u])*i64::from(a)).sum();
        let denominator=(1_i64<<28)*i64::from(quantum(v*8+u));
        out[v*8+u]=(s.signum()*((s.abs()+denominator/2)/denominator)) as i16;
    }}
    out
}

struct Writer { data:Vec<u8>, bits:u32, count:u8 }
impl Writer {
    fn new()->Self{Self{data:Vec::new(),bits:0,count:0}}
    fn append(&mut self,bytes:&[u8])->Result<()> {
        let next=self.data.len().checked_add(bytes.len()).filter(|&n|n<=crate::MAX_CODED_VIDEO_BYTES)
            .ok_or_else(||limit("JPEG exceeds coded packet cap"))?;
        if next>self.data.capacity(){
            let cap=self.data.capacity().saturating_mul(2).max(1024).max(next).min(crate::MAX_CODED_VIDEO_BYTES);
            self.data.try_reserve_exact(cap-self.data.len()).map_err(|_|limit("JPEG output allocation"))?;
        }
        self.data.extend_from_slice(bytes); Ok(())
    }
    fn marker(&mut self,m:u8,payload:&[u8])->Result<()> {
        let n=u16::try_from(payload.len()+2).map_err(|_|invalid("JPEG marker length"))?;
        self.append(&[255,m])?;self.append(&n.to_be_bytes())?;self.append(payload)
    }
    fn code(&mut self,v:u16,n:u8)->Result<()> {
        // At entry <8 bits are pending, and this encoder emits <=11 bits.
        if n>11 || u32::from(v)>=(1u32<<n) {return Err(invalid("invalid JPEG entropy symbol"));}
        self.bits=(self.bits<<n)|u32::from(v);self.count+=n;
        while self.count>=8 {
            self.count-=8;let b=(self.bits>>self.count) as u8;
            self.bits&=(1u32<<self.count)-1;
            if b==255 {self.append(&[255,0])?;}else{self.append(&[b])?;}
        }
        Ok(())
    }
    fn finish_scan(&mut self)->Result<()> {
        if self.count!=0 {let n=8-self.count;self.code((1u16<<n)-1,n)?;}
        self.append(&[255,217])
    }
}
fn magnitude(v:i16)->(u16,u8) {
    let a=v.unsigned_abs();let n=(16-a.leading_zeros()) as u8;
    (if v<0 {((1u16<<n)-1)-a}else{a},n)
}
// JPEG's canonical code assignment counts symbols at each length. These
// tables have 12 DC codes of length 4; 162 AC codes of length 8 in order
// EOB, ZRL, then all (0..15 leading zeros, 1..10 amplitude bits).
// Neither table assigns an all-ones code, as required for scan padding.
fn tables()->[u8;208] {
    let mut d=[0u8;208];d[4]=12;
    for i in 0..12{d[17+i]=i as u8;}
    let s=29;d[s]=0x10;d[s+8]=162;
    d[s+17]=0;d[s+18]=0xf0;
    for z in 0..16 { for n in 1..=10 {d[s+19+z*10+n-1]=(z*16+n) as u8;} }
    d
}
fn code_block(w:&mut Writer,b:&[i16;64],previous:&mut i16)->Result<()> {
    let (a,n)=magnitude(b[0]-*previous); *previous=b[0];
    if n>11 {return Err(invalid("JPEG DC coefficient exceeds baseline"));}
    w.code(u16::from(n),4)?;w.code(a,n)?;
    let mut zeros=0u16;
    for &i in &ZZ[1..] {
        let v=b[i];if v==0 {zeros+=1;continue;}
        while zeros>=16 {w.code(1,8)?;zeros-=16;}
        let (a,n)=magnitude(v);
        if n>10 {return Err(invalid("JPEG AC coefficient exceeds baseline"));}
        w.code(2+zeros*10+u16::from(n)-1,8)?;w.code(a,n)?;zeros=0;
    }
    if zeros>0 {w.code(0,8)?;} Ok(())
}
pub fn encode(shape:VideoShape,input:&[u8])->Result<Vec<u8>> {
    let (planes,sx,sy):(usize,usize,usize)=match shape.format {
        PixelId::Gray8=>(1,1,1),PixelId::Yuv444p8=>(3,1,1),
        PixelId::Yuv422p8=>(3,2,1),PixelId::Yuv420p8=>(3,2,2),
        _=>return Err(MediaError::new(ErrorKind::Unsupported,"JPEG encoder requires Gray8 or planar full-range 8-bit YCbCr")),
    };
    let size=shape.bytes()?;if input.len()!=size{return Err(invalid("JPEG input size mismatch"));}
    let w=shape.width as usize;let h=shape.height as usize;let extent=w*h;
    let cw=w.div_ceil(sx);let ch=h.div_ceil(sy);let chroma=cw*ch;
    let mut out=Writer::new();out.append(&[255,216])?;
    let mut q=[0u8;65];for (p,&i) in ZZ.iter().enumerate(){q[p+1]=quantum(i);}
    out.marker(219,&q)?;
    let hbe=(h as u16).to_be_bytes();let wbe=(w as u16).to_be_bytes();
    let mut sof=[0u8;15];sof[..6].copy_from_slice(&[8,hbe[0],hbe[1],wbe[0],wbe[1],planes as u8]);
    let mut sos=[0u8;10];sos[0]=planes as u8;
    for c in 0..planes {
        sof[6+c*3..9+c*3].copy_from_slice(&[c as u8+1,if c==0{(sx*16+sy) as u8}else{0x11},0]);
        sos[1+c*2..3+c*2].copy_from_slice(&[c as u8+1,0]);
    }
    sos[1+2*planes..4+2*planes].copy_from_slice(&[0,63,0]);
    out.marker(192,&sof[..6+3*planes])?;
    out.marker(196,&tables())?;
    out.marker(218,&sos[..4+2*planes])?;
    let mut prev=[0i16;3]; // Each component has its own DC history.
    for my in 0..h.div_ceil(sy*8){for mx in 0..w.div_ceil(sx*8){
        for by in 0..sy{for bx in 0..sx{
            code_block(&mut out,&block(&input[..extent],w,h,8*(mx*sx+bx),8*(my*sy+by)),&mut prev[0])?;
        }}
        for c in 1..planes {
            let start=extent+(c-1)*chroma;
            code_block(&mut out,&block(&input[start..start+chroma],cw,ch,8*mx,8*my),&mut prev[c])?;
        }
    }}
    out.finish_scan()?;Ok(out.data)
}
#[cfg(test)]
mod tests{
    use super::*;
    fn gray(w:u32,h:u32)->VideoShape {VideoShape{width:w,height:h,format:PixelId::Gray8}}
    #[test]fn dc_and_zigzag_tables() {
        let mut zz=ZZ;zz.sort();assert_eq!(zz,std::array::from_fn(|i|i));
        for v in [0u8,64,127,128,129,191,255]{
            let b=block(&[v],1,1,0,0);
            assert_eq!(b[0],2*(i16::from(v)-128));assert!(b[1..].iter().all(|&x|x==0));
        }
        for x in -1023i16..=1023 {
            let (a,n)=magnitude(x);let decoded=if n!=0&&a<1<<(n-1){(a as i32)-(1<<n)+1}else{i32::from(a)};
            assert_eq!(decoded,i32::from(x));
        }
    }
    #[test]fn entropy_padding_and_byte_stuffing() {
        let mut w=Writer::new();w.code(0xff,8).unwrap();w.code(7,3).unwrap();w.finish_scan().unwrap();
        assert_eq!(w.data,[255,0,255,0,255,217]);
        let mut w=Writer::new();assert!(w.code(4,2).is_err());assert!(w.code(0,12).is_err());
    }
    #[test]fn odd_subsampled_geometry_and_frame_headers() {
        for (f,sx,sy) in [(PixelId::Yuv444p8,1,1),(PixelId::Yuv422p8,2,1),(PixelId::Yuv420p8,2,2)] {
            let s=VideoShape{format:f,..gray(17,9)};
            let n=s.bytes().unwrap();let pixels=(0..n).map(|p|(p*53+7) as u8).collect::<Vec<_>>();
            let x=encode(s,&pixels).unwrap();let i=x.windows(2).position(|m|m==[255,192]).unwrap();
            assert_eq!(&x[i+4..i+19],&[8,0,9,0,17,3,1,(sx<<4)|sy,0,2,17,0,3,17,0]);
            assert_eq!(&x[x.len()-2..],&[255,217]);assert!(encode(s,&pixels[..n-1]).is_err());
        }
    }
    #[test]fn geometry_markers_and_exact_flat_scan() {
        let x=encode(gray(1,1),&[128]).unwrap();
        assert_eq!(&x[..6],&[255,216,255,219,0,67]);
        assert_eq!(&x[x.len()-4..],&[0,15,255,217]);
        let s=gray(17,9);let raw:Vec<u8>=(0..153).map(|i|(i*17)as u8).collect();
        assert_eq!(encode(s,&raw).unwrap(),encode(s,&raw).unwrap());
        for (s,n) in [(gray(0,1),0),(gray(4097,1),4097),(gray(2,2),3),(gray(2,2),5)]{assert!(encode(s,&vec![0;n]).is_err());}
        assert!(encode(VideoShape{format:PixelId::Rgb24,..gray(1,1)},&[0;3]).is_err());
    }
}
