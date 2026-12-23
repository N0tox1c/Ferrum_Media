//! ISO/IEC 11172-2 and 13818-2 single I-picture sequences. All six intra blocks carry
//! quantized orthonormal DCT coefficients; no prediction across pictures.
//! Y Cb Cr 4:2:0, 25 Hz, square pixels, one independently reset slice per row.
use crate::video::VideoShape;
use fm_core::{layout::PixelId, ErrorKind, MediaError, Result};

pub fn supported(s:VideoShape)->bool {
    s.format==PixelId::Yuv420p8 && (16..=256).contains(&s.width) && (16..=256).contains(&s.height)
        && s.width%16==0 && s.height%16==0
}
struct Bits { bytes:Vec<u8>, at:u8 }
impl Bits {
    fn put(&mut self,n:u8,v:u32) {
        for k in (0..n).rev() {
            if self.at==0 {self.bytes.push(0);}
            let j=self.bytes.len()-1;
            self.bytes[j]|=(((v>>k)&1) as u8)<<(7-self.at);
            self.at=(self.at+1)%8;
        }
    }
    fn start(&mut self,v:u8){self.at=0;self.bytes.extend_from_slice(&[0,0,1,v]);}
}
const ZZ:[usize;64]=[0,1,8,16,9,2,3,10,17,24,32,25,18,11,4,5,12,19,26,33,40,48,41,34,27,20,13,6,7,14,21,28,35,42,49,56,57,50,43,36,29,22,15,23,30,37,44,51,58,59,52,45,38,31,39,46,53,60,61,54,47,55,62,63];
const Y_DC:[(u8,u32);9]=[(3,4),(2,0),(2,1),(3,5),(3,6),(4,14),(5,30),(6,62),(7,126)];
const C_DC:[(u8,u32);9]=[(2,0),(2,1),(2,2),(3,6),(4,14),(5,30),(6,62),(7,126),(8,254)];
fn block(b:&mut Bits,src:&[u8],stride:usize,base:usize,pred:&mut i32,luma:bool,mpeg2:bool,c:&[[f64;8];8]){
    let mut tmp=[[0.;8];8];let mut sum=0u32;
    for y in 0..8{for x in 0..8{
        let v=src[base+y*stride+x];sum+=v as u32;
        for u in 0..8{tmp[y][u]+=f64::from(v)*c[u][x];}
    }}
    let dc=((sum+32)/64) as i32;
    let diff=dc-*pred;*pred=dc;
    let n=(32-diff.unsigned_abs().leading_zeros()) as u8;
    let (len,code)=if luma{Y_DC}else{C_DC}[n as usize]; b.put(len,code);
    if n!=0{b.put(n,if diff<0{((1i32<<n)-1+diff) as u32}else{diff as u32});}
    let mut run=0;
    for &pos in &ZZ[1..]{
        let u=pos%8;let v=pos/8;
        let f=(0..8).map(|y|tmp[y][u]*c[v][y]).sum::<f64>();
        let level=(f/4.).round().clamp(-255.,255.) as i32;
        if level==0{run+=1;continue;}
        b.put(6,1);b.put(6,run);run=0;
        if mpeg2{b.put(12,(level as u32)&0xfff);}
        else if level < -127{b.put(8,128);b.put(8,(level+256) as u32);}
        else if level>127{b.put(8,0);b.put(8,level as u32);}
        else{b.put(8,level as u8 as u32);}
    }
    b.put(2,2);
}
pub fn encode(shape:VideoShape,input:&[u8])->Result<Vec<u8>>{picture(shape,input,false)}
pub fn encode_mpeg2(shape:VideoShape,input:&[u8])->Result<Vec<u8>>{picture(shape,input,true)}
fn picture(shape:VideoShape,input:&[u8],mpeg2:bool)->Result<Vec<u8>>{
    if !supported(shape){return Err(MediaError::new(ErrorKind::Unsupported,"MPEG intra requires aligned YUV420p8 16..256"));}
    let n=shape.bytes()?; if input.len()!=n{return Err(MediaError::new(ErrorKind::InvalidData,"MPEG intra raw extent"));}
    let (w,h)=(shape.width as usize,shape.height as usize);
    let mut b=Bits{bytes:Vec::new(),at:0};
    // <=28 bits per coefficient, plus <=128 bytes per slice/header combined overhead.
    b.bytes.try_reserve_exact(n*4+4096).map_err(|_|MediaError::new(ErrorKind::ResourceLimit,"MPEG intra output allocation"))?;
    b.start(0xb3);b.put(12,w as u32);b.put(12,h as u32);b.put(4,1);b.put(4,3);
    b.put(18,if mpeg2{200000}else{0x3ffff});b.put(1,1);b.put(10,400);b.put(1,0);b.put(1,1);
    for _ in 0..64{b.put(8,16);} b.put(1,0);
    if mpeg2 {
        // Main profile, High level, progressive sequence, 4:2:0.
        b.start(0xb5);b.put(4,1);b.put(8,0x44);b.put(1,1);b.put(2,1);
        b.put(2,0);b.put(2,0);b.put(12,0);b.put(1,1);b.put(8,0);b.put(1,1);b.put(2,0);b.put(5,0);
    }
    b.start(0);b.put(10,0);b.put(3,1);b.put(16,0xffff);b.put(1,0);
    if mpeg2 {
        // Frame picture; DC precision 8; frame-pred-frame-DCT, scan zigzag,
        // VLC table zero, linear quantizer scale, progressive chroma/frame.
        b.start(0xb5);b.put(4,8);b.put(16,0xffff);b.put(2,0);b.put(2,3);
        b.put(1,0);b.put(1,1);b.put(1,0);b.put(1,0);b.put(1,0);b.put(1,0);
        b.put(1,0);b.put(1,1);b.put(1,1);b.put(1,0);
    }
    let mut c=[[0.;8];8];
    for u in 0..8{for x in 0..8{c[u][x]=if u==0{1./8f64.sqrt()}else{0.5*((2*x+1) as f64*u as f64*std::f64::consts::PI/16.).cos()};}}
    for row in 0..h/16{
        b.start((row+1) as u8);b.put(5,2);b.put(1,0);let mut pred=[128;3];
        for col in 0..w/16{
            b.put(1,1);b.put(1,1);
            for k in 0..4{block(&mut b,input,w,(16*row+8*(k/2))*w+16*col+8*(k%2),&mut pred[0],true,mpeg2,&c);}
            for ch in 0..2{block(&mut b,input,w/2,w*h+ch*w*h/4+8*row*(w/2)+8*col,&mut pred[ch+1],false,mpeg2,&c);}
        }
    }
    b.start(0xb7);Ok(b.bytes)
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn mpeg2_has_sequence_and_picture_extensions(){
        let s=VideoShape{format:PixelId::Yuv420p8,width:32,height:32};
        let raw:Vec<u8>=(0..1536).map(|i|(i%251) as u8).collect();
        let data=encode_mpeg2(s,&raw).unwrap();
        let codes:Vec<_>=data.windows(5).filter(|v|v[..4]==[0,0,1,0xb5]).map(|v|v[4]>>4).collect();
        assert_eq!(codes,[1,8]);assert!(data.ends_with(&[0,0,1,0xb7]));
    }
    #[test]fn bounds_and_structure(){
        let mut s=VideoShape{format:PixelId::Yuv420p8,width:16,height:16};
        assert!(encode(s,&[128;383]).is_err());let a=encode(s,&[128;384]).unwrap();
        assert_eq!(&a[..4],&[0,0,1,0xb3]);assert!(a.ends_with(&[0,0,1,0xb7]));
        let mut noisy=[128;384];noisy[5]=0;assert_ne!(a,encode(s,&noisy).unwrap());
        s.width=17;assert!(!supported(s));s.width=272;assert!(!supported(s));
    }
}
