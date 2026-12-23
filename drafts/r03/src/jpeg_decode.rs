//! JPEG SOF0, eight-bit gray or interleaved YCbCr in one full scan.
//! Emit full-range planes directly; there is no RGB transform or chroma upsampling.
//! Color requires conventional component IDs 1/2/3 in Y, Cb, Cr order.
//! Entropy-coded blocks are dequantized and reconstructed with a separable
//! floating-point inverse DCT. Integer IDCT implementations can differ by one
//! level. No implicit default tables, metadata stripping or second image.
use crate::{video::VideoShape, MAX_CODED_VIDEO_BYTES};
use fm_core::{layout::PixelId, ErrorKind, MediaError, Result};

fn bad(s: &'static str) -> MediaError { MediaError::new(ErrorKind::InvalidData,s) }
fn unsup(s: &'static str) -> MediaError { MediaError::new(ErrorKind::Unsupported,s) }
fn cap(s: &'static str) -> MediaError { MediaError::new(ErrorKind::ResourceLimit,s) }

fn take<'a>(s: &mut &'a [u8], n: usize) -> Result<&'a [u8]> {
    let (a,b)=s.split_at_checked(n).ok_or_else(||bad("short JPEG segment"))?;
    *s=b; Ok(a)
}
fn byte(s:&mut &[u8])->Result<u8>{Ok(take(s,1)?[0])}
fn word(s:&mut &[u8])->Result<usize>{let a=take(s,2)?; Ok(usize::from(u16::from_be_bytes([a[0],a[1]])))}
fn marker(s:&mut &[u8])->Result<u8>{
    if byte(s)?!=255{return Err(bad("expected JPEG marker prefix"));}
    loop {let v=byte(s)?; if v==0{return Err(bad("unexpected stuffed marker"));} if v!=255{return Ok(v);} }
}

// Coordinates of a frequency coefficient at each scan index (row-major v,u).
const ZZ:[usize;64]=[0,1,8,16,9,2,3,10,17,24,32,25,18,11,4,5,12,19,26,33,40,48,41,34,
    27,20,13,6,7,14,21,28,35,42,49,56,57,50,43,36,29,22,15,23,30,37,44,51,58,59,
    52,45,38,31,39,46,53,60,61,54,47,55,62,63];

struct Huff {
    // At each bit length, the first code and its contiguous symbols.
    first:[u32;16], start:[u16;16], count:[u8;16], values:[u8;256],
}
impl Huff {
    fn new(count:[u8;16], values:&[u8],ac:bool)->Result<Self>{
        if values.is_empty() || values.len()>256 {return Err(bad("empty or oversized JPEG Huffman table"));}
        let mut h=Self{first:[0;16],start:[0;16],count,values:[0;256]};
        let mut code=0u32;let mut pos=0usize;
        for (i,&n) in count.iter().enumerate(){
            h.first[i]=code;h.start[i]=pos as u16;
            let end=code+u32::from(n);
            // The all-one codeword is reserved for padding.
            if end>=(1u32<<(i+1)){return Err(bad("oversubscribed JPEG Huffman table or all-one code"));}
            code=end<<1;pos+=usize::from(n);
        }
        if pos!=values.len(){return Err(bad("JPEG Huffman symbol count"));}
        let mut seen=[false;256];
        for &v in values{
            let valid=if ac {v==0||v==0xf0||(1..=10).contains(&(v&15))} else {v<=11};
            if !valid||seen[usize::from(v)]{return Err(bad("invalid or duplicate baseline Huffman symbol"));}
            seen[usize::from(v)]=true;
        }
        h.values[..pos].copy_from_slice(values);Ok(h)
    }
    fn symbol(&self,b:&mut Bits<'_>)->Result<u8>{
        let mut code=0u32;
        for i in 0..16{
            code=(code<<1)|u32::from(b.bit()?);
            if let Some(d)=code.checked_sub(self.first[i]){
                if d<u32::from(self.count[i]){return Ok(self.values[usize::from(self.start[i])+d as usize]);}
            }
        }
        Err(bad("unknown JPEG Huffman code"))
    }
}
struct Bits<'a>{s:&'a [u8],current:u8,left:u8}
impl Bits<'_>{
    fn bit(&mut self)->Result<u8>{
        if self.left==0{
            self.current=byte(&mut self.s)?;
            if self.current==255&&byte(&mut self.s)?!=0{return Err(bad("marker inside JPEG block"));}
            self.left=8;
        }
        self.left-=1;Ok((self.current>>self.left)&1)
    }
    fn signed(&mut self,n:u8)->Result<i32>{
        if n==0{return Ok(0);}
        let mut v=0i32;for _ in 0..n{v=(v<<1)|i32::from(self.bit()?);}
        Ok(if v<(1<<(n-1)){v+1-(1<<n)}else{v})
    }
    fn end_interval(&mut self,expected:u8)->Result<()>{
        let mask=((1u16<<self.left)-1) as u8;
        if self.current&mask!=mask{return Err(bad("non-one JPEG entropy pad bits"));}
        self.left=0;
        if marker(&mut self.s)?!=expected{return Err(bad("wrong JPEG restart or final marker"));}Ok(())
    }
}
fn basis()->[[f64;8];8]{
    let mut m=[[0.0;8];8];
    for (x,row) in m.iter_mut().enumerate(){for (u,a) in row.iter_mut().enumerate(){
        let c=if u==0{std::f64::consts::FRAC_1_SQRT_2}else{1.0};
        *a=0.5*c*((2*x+1) as f64*u as f64*std::f64::consts::PI/16.0).cos();
    }}m
}
fn block(bits:&mut Bits<'_>,dc:&Huff,ac:&Huff,q:&[u8;64],pred:&mut i32)->Result<[i32;64]>{
    let mut f=[0i32;64];let n=dc.symbol(bits)?;
    *pred+=bits.signed(n)?;
    // Defensive envelope for one baseline 8-bit quantized block. Differential
    // DC is category <=11; an unbounded running predictor is not valid data.
    if !(-2047..=2047).contains(pred){return Err(bad("JPEG DC predictor outside 8-bit envelope"));}
    f[0]=*pred*i32::from(q[0]);let mut i=1usize;
    while i<64{
        let s=ac.symbol(bits)?;
        if s==0{break;}
        if s==0xf0{
            i+=16;if i>64{return Err(bad("JPEG ZRL exceeds block"));}continue;
        }
        i+=usize::from(s>>4);if i>=64{return Err(bad("JPEG AC run exceeds block"));}
        f[ZZ[i]]=bits.signed(s&15)?*i32::from(q[i]);i+=1;
    }Ok(f)
}
#[derive(Clone,Copy,Default)]
struct Plane { id:u8, h:usize, v:usize, q:usize, w:usize, ht:usize, offset:usize }
#[derive(Clone,Copy)]
struct Geometry { p:[Plane;3], count:usize, max_h:usize, max_v:usize }
impl Geometry {
    fn new(a:&[u8],shape:VideoShape)->Result<Self>{
        if a.len()<6 || a[0]!=8 {return Err(unsup("JPEG requires 8-bit baseline frame"));}
        let count=usize::from(a[5]);
        if !matches!(count,1|3){return Err(unsup("only Gray or YCbCr JPEG is supported"));}
        if a.len()!=6+count*3{return Err(bad("invalid JPEG frame header length"));}
        let ht=usize::from(u16::from_be_bytes([a[1],a[2]]));
        let w=usize::from(u16::from_be_bytes([a[3],a[4]]));
        if w!=shape.width as usize||ht!=shape.height as usize{return Err(bad("JPEG frame differs from selected shape"));}
        let mut p=[Plane::default();3];let mut max_h=0;let mut max_v=0;let mut blocks=0;
        for i in 0..count {
            let at=6+3*i;let id=a[at];let h=usize::from(a[at+1]>>4);let v=usize::from(a[at+1]&15);
            if count==3&&id!=1+i as u8{return Err(unsup("JPEG color requires conventional Y/Cb/Cr IDs"));}
            if !(1..=2).contains(&h)||!(1..=2).contains(&v)||a[at+2]>3{return Err(unsup("JPEG sampling factors / quantizer selector"));}
            max_h=max_h.max(h);max_v=max_v.max(v);blocks+=h*v;
            p[i]=Plane{id,h,v,q:usize::from(a[at+2]),..Plane::default()};
        }
        if blocks>10{return Err(bad("more than ten JPEG blocks per MCU"));}
        let fmt=if count==1 {
            if (max_h,max_v)!=(1,1){return Err(unsup("JPEG grayscale requires unit sampling"));}
            PixelId::Gray8
        }else{
            if (p[0].h,p[0].v)!=(max_h,max_v)||(p[1].h,p[1].v)!=(p[2].h,p[2].v){
                return Err(unsup("unsupported JPEG chroma sampling grid"));
            }
            match(max_h/p[1].h,max_v/p[1].v){
                (1,1)=>PixelId::Yuv444p8,(2,1)=>PixelId::Yuv422p8,(2,2)=>PixelId::Yuv420p8,
                _=>return Err(unsup("unsupported JPEG chroma subsampling")),
            }
        };
        if shape.format!=fmt{return Err(unsup("JPEG sampling/selected pixel format mismatch"));}
        let mut offset=0;
        for i in 0..count{
            let plane=&mut p[i];
            plane.w=(w*plane.h).div_ceil(max_h);plane.ht=(ht*plane.v).div_ceil(max_v);plane.offset=offset;
            offset+=plane.w*plane.ht;
        }
        if offset!=shape.bytes()?{return Err(bad("JPEG plane geometry mismatch"));}
        Ok(Self{p,count,max_h,max_v})
    }
}
fn write_block(f:&[i32;64],m:&[[f64;8];8],out:&mut [u8],w:usize,h:usize,bx:usize,by:usize){
    let ww=(w-bx).min(8);let hh=(h-by).min(8);
    fn pixel(x:f64)->u8{(x+128.0).round().clamp(0.0,255.0) as u8}
    if f[1..].iter().all(|&x|x==0){
        let v=pixel(f64::from(f[0])/8.0);
        for y in by..by+hh{let start=y*w+bx;out[start..start+ww].fill(v);}return
    }
    let mut tmp=[[0.0;8];8];
    for v in 0..8{for x in 0..ww{
        tmp[v][x]=(0..8).map(|u|m[x][u]*f64::from(f[8*v+u])).sum();
    }}
    for y in 0..hh{for x in 0..ww{out[(by+y)*w+bx+x]=pixel((0..8).map(|v|m[y][v]*tmp[v][x]).sum());}}
}
/// One whole JPEG image; absence of a terminal EOI or extra input is an error.
pub fn decode(input:&[u8],shape:VideoShape)->Result<Vec<u8>>{
    let extent=shape.bytes()?;
    if !matches!(shape.format,PixelId::Gray8|PixelId::Yuv444p8|PixelId::Yuv422p8|PixelId::Yuv420p8){return Err(unsup("baseline JPEG decoder requires gray or full-range YCbCr planes"));}
    if input.len()>MAX_CODED_VIDEO_BYTES{return Err(cap("JPEG coded size limit"));}
    let mut s=input;
    if take(&mut s,2)?!=[255,216]{return Err(bad("JPEG missing SOI"));}
    let mut q:[Option<[u8;64]>;4]=[None;4];
    let mut htables:[Option<Huff>;4]=std::array::from_fn(|_|None);
    let mut frame=None;let mut dri=None;let mut jfif=false;
    for _ in 0..64 {
        let id=marker(&mut s)?;
        if !matches!(id,0xdb|0xc4|0xc0|0xda|0xe0|0xdd){
            return Err(unsup("unsupported JPEG marker, profile or metadata"));
        }
        let len=word(&mut s)?.checked_sub(2).ok_or_else(||bad("invalid JPEG segment length"))?;
        let mut a=take(&mut s,len)?;
        match id{
            0xe0=>{
                if jfif||frame.is_some()||a.len()!=14||&a[..5]!=b"JFIF\0"||a[5]!=1||a[6]>2||a[7]!=0
                  ||a[8..10]!=a[10..12]||a[8..10]==[0,0]||a[12..]!=[0,0]{
                    return Err(unsup("unsupported JPEG APP0 metadata/density/thumbnail"));
                }jfif=true;
            }
            0xdb=>{
                if a.is_empty(){return Err(bad("empty JPEG DQT"));}
                while !a.is_empty(){
                    let spec=usize::from(byte(&mut a)?);
                    if spec>=4{return Err(unsup("JPEG DQT requires 8-bit table 0..3"));}
                    if q[spec].is_some(){return Err(unsup("redefined JPEG quantization table"));}
                    let table:[u8;64]=take(&mut a,64)?.try_into().map_err(|_|bad("JPEG DQT size"))?;
                    if table.contains(&0){return Err(bad("JPEG zero quantizer"));}q[spec]=Some(table);
                }
            }
            0xc4=>{
                if a.is_empty(){return Err(bad("empty JPEG DHT"));}
                while !a.is_empty(){
                    let spec=byte(&mut a)?;let ac=spec>>4;let tid=spec&15;
                    if ac>1||tid>1{return Err(unsup("JPEG baseline permits two DC/AC sets"));}
                    let slot=usize::from(ac*2+tid);
                    if htables[slot].is_some(){return Err(unsup("redefined JPEG Huffman table"));}
                    let cnt:[u8;16]=take(&mut a,16)?.try_into().map_err(|_|bad("JPEG DHT lengths"))?;
                    let n=cnt.iter().map(|&v|usize::from(v)).sum();
                    htables[slot]=Some(Huff::new(cnt,take(&mut a,n)?,ac==1)?);
                }
            }
            0xc0=>{
                if frame.is_some(){return Err(bad("multiple JPEG frame headers"));}
                frame=Some(Geometry::new(a,shape)?);
            }
            0xdd=>{
                if dri.is_some()||a.len()!=2{return Err(bad("malformed or duplicate JPEG restart interval"));}
                dri=Some(word(&mut a)?);
            }
            0xda=>{
                let geom=frame.ok_or_else(||bad("JPEG scan without frame"))?;
                let count=geom.count;
                if a.len()!=4+2*count||usize::from(a[0])!=count||a[1+2*count..]!=[0,63,0] {
                    return Err(unsup("JPEG requires a single full baseline scan"));
                }
                let mut selectors=[(0usize,0usize);3];
                for i in 0..count{
                    if a[1+2*i]!=geom.p[i].id{return Err(unsup("JPEG scan must preserve frame component order"));}
                    let b=a[2+2*i];let di=usize::from(b>>4);let ai=usize::from(b&15);
                    if di>1||ai>1{return Err(unsup("unsupported JPEG Huffman selector"));}
                    if htables[di].is_none()||htables[2+ai].is_none()||q[geom.p[i].q].is_none(){return Err(bad("missing selected JPEG tables"));}
                    selectors[i]=(di,2+ai);
                }
                let mut out=Vec::new();out.try_reserve_exact(extent).map_err(|_|cap("JPEG image allocation"))?;
                out.resize(extent,0);
                let mut bits=Bits{s,current:0,left:0};let m=basis();
                let (w,h)=(shape.width as usize,shape.height as usize);let interval=dri.unwrap_or(0);
                let (mut pred,mut mcus,mut rst)=([0;3],0usize,0u8);
                for my in 0..h.div_ceil(8*geom.max_v){for mx in 0..w.div_ceil(8*geom.max_h){
                    if interval!=0&&mcus==interval{
                        bits.end_interval(0xd0+rst)?;pred=[0;3];mcus=0;rst=(rst+1)&7;
                    }
                    for i in 0..count{
                        let p=geom.p[i];let (di,ai)=selectors[i];
                        let dc=htables[di].as_ref().ok_or_else(||bad("missing JPEG DC"))?;
                        let ac=htables[ai].as_ref().ok_or_else(||bad("missing JPEG AC"))?;
                        let qt=q[p.q].as_ref().ok_or_else(||bad("missing JPEG quantization table"))?;
                        for vy in 0..p.v {for hx in 0..p.h {
                            let f=block(&mut bits,dc,ac,qt,&mut pred[i])?;
                            let bx=(mx*p.h+hx)*8;let by=(my*p.v+vy)*8;
                            if bx<p.w&&by<p.ht {
                                write_block(&f,&m,&mut out[p.offset..p.offset+p.w*p.ht],p.w,p.ht,bx,by);
                            }
                        }}
                    }
                    mcus+=1;
                }}
                bits.end_interval(0xd9)?;
                if !bits.s.is_empty(){return Err(bad("trailing bytes or additional JPEG image"));}
                return Ok(out)
            }
            _=>unreachable!(),
        }
    }
    Err(cap("JPEG header segment limit"))
}

#[cfg(test)]
mod tests{
    use super::*;
    fn shape(w:u32,h:u32,format:PixelId)->VideoShape{VideoShape{width:w,height:h,format}}
    fn segment(out:&mut Vec<u8>,marker:u8,body:&[u8]){
        out.extend_from_slice(&[255,marker]);out.extend_from_slice(&((body.len()+2) as u16).to_be_bytes());out.extend_from_slice(body);
    }
    // Constant 128, independent hand-built tables, not encoder roundtrip.
    fn headers(w:u8,h:u8,components:&[[u8;3]], restart:Option<u16>,ac:&[u8])->Vec<u8>{
        let mut b=vec![255,216];
        let mut q=vec![8;65];q[0]=0;segment(&mut b,0xdb,&q);
        let mut d=vec![0,1];d.resize(17,0);d.push(0); // DC difference category 0, code 0
        d.push(16);let mut lens=[0;16];lens[0]=1;if ac.len()==2{lens[1]=1;}
        d.extend_from_slice(&lens);d.extend_from_slice(ac);segment(&mut b,0xc4,&d);
        let mut f=vec![8,0,h,0,w,components.len() as u8];for c in components{f.extend_from_slice(c);}
        segment(&mut b,0xc0,&f);
        if let Some(n)=restart{segment(&mut b,0xdd,&n.to_be_bytes());}
        let mut scan=vec![components.len() as u8];for c in components{scan.extend_from_slice(&[c[0],0]);}
        scan.extend_from_slice(&[0,63,0]);segment(&mut b,0xda,&scan);b
    }
    fn gray(w:u8,h:u8,r:Option<u16>,tail:&[u8])->Vec<u8>{
        let mut b=headers(w,h,&[[1,0x11,0]],r,&[0]);b.extend_from_slice(tail);b
    }
    #[test]fn handwritten_constant_and_horizontal_ac_are_distinct(){
        let s=shape(8,8,PixelId::Gray8);
        let a=gray(8,8,None,&[0x3f,255,217]);assert_eq!(decode(&a,s).unwrap(),[128;64]);
        let mut b=headers(8,8,&[[1,0x11,0]],None,&[1,0]);
        // DC code 0, AC code 0 size 1 with +1 (horizontal), EOB 10, pad ones.
        b.extend_from_slice(&[0b00110111,255,217]);
        let pixels=decode(&b,s).unwrap();
        assert_eq!(&pixels[..8],&[129,129,129,128,128,127,127,127]);
        assert!(pixels.chunks_exact(8).all(|row|row==&pixels[..8]));
    }
    #[test]fn interleaved_mcu_clips_odd_geometry_and_requires_matching_subsampling(){
        let mut b=headers(1,1,&[[1,0x22,0],[2,0x11,0],[3,0x11,0]],None,&[0]);
        // One 4:2:0 MCU encodes six DC=0, EOB=0 blocks, including the 3 dummy Y blocks.
        b.extend_from_slice(&[0,0x0f,255,217]);
        assert_eq!(decode(&b,shape(1,1,PixelId::Yuv420p8)).unwrap(),[128;3]);
        assert!(decode(&b,shape(1,1,PixelId::Yuv444p8)).is_err());
        assert!(decode(&b,shape(1,1,PixelId::Gray8)).is_err());
        b.remove(b.len()-3);assert!(decode(&b,shape(1,1,PixelId::Yuv420p8)).is_err());
    }
    #[test]fn restart_sequence_wraparound_and_padding_are_strict(){
        let mut tail=vec![];for i in 0..10{tail.push(0x3f);if i<9{tail.extend_from_slice(&[255,0xd0+(i&7)]);}}
        tail.extend_from_slice(&[255,255,217]);
        let s=shape(80,1,PixelId::Gray8);
        assert_eq!(decode(&gray(80,1,Some(1),&tail),s).unwrap(),[128;80]);
        let mut wrong=tail.clone();wrong[2]=0xd2;assert!(decode(&gray(80,1,Some(1),&wrong),s).is_err());
        let mut wrong=tail;wrong[0]=0x20;assert!(decode(&gray(80,1,Some(1),&wrong),s).is_err());
    }
    #[test]fn truncated_stream_metadata_and_redefined_tables_are_not_ignored(){
        let s=shape(1,1,PixelId::Gray8);
        let good=gray(1,1,None,&[0x3f,255,217]);
        for n in 0..good.len(){assert!(decode(&good[..n],s).is_err());}
        let mut trailing=good.clone();trailing.push(0);assert!(decode(&trailing,s).is_err());
        for (marker,body) in [(0xfe,&b"comment"[..]),(0xe1,b"Exif\0\0"),(0xe0,b"not-jfif")]{
            let mut b=good[..2].to_vec();segment(&mut b,marker,body);b.extend_from_slice(&good[2..]);
            assert!(decode(&b,s).is_err());
        }
        let mut repeat=good[..71].to_vec();repeat.extend_from_slice(&good[2..]);assert!(decode(&repeat,s).is_err());
        let mut zero_q=good;zero_q[7]=0;assert!(decode(&zero_q,s).is_err());
    }
    #[test]fn invalid_huffman_codes_and_runs_fail_before_output(){
        let mut counts=[0;16];counts[0]=2;assert!(Huff::new(counts,&[0,1],false).is_err()); // all-one code
        counts[0]=1;assert!(Huff::new(counts,&[12],false).is_err());assert!(Huff::new(counts,&[0x0b],true).is_err());
        counts[1]=1;assert!(Huff::new(counts,&[1,1],false).is_err());
        let mut b=headers(8,8,&[[1,0x11,0]],None,&[0xf0]);b.extend_from_slice(&[0b00000111,255,217]);
        assert!(decode(&b,shape(8,8,PixelId::Gray8)).is_err()); // fourth ZRL exceeds block
    }
}
