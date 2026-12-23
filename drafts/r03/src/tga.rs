//! Targa 8-bit grayscale, 24-bit BGR and 32-bit BGRA with eight declared
//! attribute bits. Preserve lane bytes without alpha/color conversion. Accept
//! both Y and X origins, uncompressed or byte RLE. Older row-spanning RLE
//! packets are readable; the writer never lets a packet cross a row.
//! Image IDs, colormaps, nonzero placement offsets, row interleaving and
//! extension/developer areas are outside this metadata-free profile. A v1
//! stream may end immediately after pixels; a v2 footer must be the exact
//! zero-offset footer below. Pixel bytes resembling a footer are still pixels.
use crate::{video::VideoShape, MAX_CODED_VIDEO_BYTES};
use fm_core::layout::PixelId;
use fm_core::{ErrorKind, MediaError, Result};

const FOOTER: &[u8;26] = b"\0\0\0\0\0\0\0\0TRUEVISION-XFILE.\0";
fn bad(s:&'static str)->MediaError { MediaError::new(ErrorKind::InvalidData,s) }
fn unsupported(s:&'static str)->MediaError { MediaError::new(ErrorKind::Unsupported,s) }
fn limit(s:&'static str)->MediaError { MediaError::new(ErrorKind::ResourceLimit,s) }
fn buf(n:usize)->Result<Vec<u8>> {
    let mut v=Vec::new();v.try_reserve_exact(n).map_err(|_|limit("TGA allocation failed"))?;Ok(v)
}
fn fmt(shape:VideoShape)->Result<(u8,usize,u8)> {
    match shape.format {
        PixelId::Gray8=>Ok((3,1,0)),PixelId::Bgr24=>Ok((2,3,0)),PixelId::Bgra8=>Ok((2,4,8)),
        _=>Err(unsupported("TGA requires Gray8, Bgr24 or Bgra8")),
    }
}

/// Check and visit exactly the requested number of pixels; return bytes read
/// including packet headers. n is at most 128, never a length inferred from
/// the remaining compressed input. This also handles a short final packet.
fn rle(src:&[u8],pixels:usize,bpp:usize,mut visit:impl FnMut(bool,usize,&[u8]))->Result<usize>{
    let mut p=0;let mut left=pixels;
    while left!=0 {
        let header=*src.get(p).ok_or_else(||bad("truncated TGA RLE header"))?;
        let n=usize::from(header&127)+1;
        if n>left{return Err(bad("TGA RLE packet exceeds raster"));}
        let repeat=header&128!=0;
        p+=1;
        let bytes=if repeat{bpp}else{n*bpp};
        let chunk=src.get(p..p+bytes).ok_or_else(||bad("truncated TGA RLE pixels"))?;
        visit(repeat,n,chunk);
        p+=bytes;left-=n;
    }
    Ok(p)
}

fn check_end(tail:&[u8])->Result<()> {
    if tail.is_empty() || tail==FOOTER {return Ok(());}
    if tail.len()==26 && tail[8..]==FOOTER[8..] {
        return Err(unsupported("TGA extension and developer offsets not represented"));
    }
    Err(bad("extra TGA bytes or invalid footer"))
}

pub fn decode(input:&[u8],shape:VideoShape)->Result<Vec<u8>>{
    let (kind,bpp,attributes)=fmt(shape)?;
    let bytes=shape.bytes()?;
    if input.len()>MAX_CODED_VIDEO_BYTES {return Err(limit("TGA input exceeds limit"));}
    let h=input.get(..18).ok_or_else(||bad("truncated TGA header"))?;
    if h[0]!=0||h[1]!=0||h[3..12].iter().any(|&v|v!=0){
        return Err(unsupported("TGA ID, colormap or placement offset not represented"));
    }
    let encoded=match h[2]{x if x==kind=>false,x if x==kind+8=>true,_=>return Err(unsupported("TGA image type mismatch"))};
    let width=u16::from_le_bytes([h[12],h[13]]);let height=u16::from_le_bytes([h[14],h[15]]);
    if u32::from(width)!=shape.width || u32::from(height)!=shape.height {return Err(bad("TGA dimensions differ from stream"));}
    if usize::from(h[16])!=8*bpp || h[17]&0xcf!=attributes {
        return Err(unsupported("unsupported TGA pixel depth, attribute bits or interleaving"));
    }
    let s=&input[18..];
    let count=bytes/bpp;
    let used=if encoded {rle(s,count,bpp,|_,_,_|{})?} else {
        if s.len()<bytes{return Err(bad("truncated TGA raster"));}bytes
    };
    check_end(&s[used..])?;
    // Only allocate after validating every input packet and the exact suffix.
    let mut out=buf(bytes)?;
    if encoded{
        rle(&s[..used],count,bpp,|repeat,n,data|{
            if repeat{for _ in 0..n{out.extend_from_slice(data);}}
            else{out.extend_from_slice(data);}
        })?;
    }else{out.extend_from_slice(&s[..used]);}
    let row=usize::from(width)*bpp;
    if h[17]&0x10!=0{
        for y in out.chunks_exact_mut(row) {
            for x in 0..usize::from(width)/2 {
                let (l,r)=y.split_at_mut(row-(x+1)*bpp);
                l[x*bpp..(x+1)*bpp].swap_with_slice(&mut r[..bpp]);
            }
        }
    }
    if h[17]&0x20==0 {
        for y in 0..usize::from(height)/2 {
            let (top,bottom)=out.split_at_mut(bytes-(y+1)*row);
            top[y*row..(y+1)*row].swap_with_slice(&mut bottom[..row]);
        }
    }
    Ok(out)
}

// Deterministic greedy RLE: maximal run of >=2 identical pixels, otherwise
// a literal span ending immediately before the next run. All spans <=128.
fn packetize(row:&[u8],bpp:usize,mut emit:impl FnMut(u8,&[u8])){
    let width=row.len()/bpp;
    let pixel=|i:usize|&row[i*bpp..(i+1)*bpp];
    let mut i=0;
    while i<width{
        let start=i;
        let end=(start+128).min(width);
        i+=1;
        if i<end && pixel(start)==pixel(i){
            i+=1;
            while i<end && pixel(start)==pixel(i){i+=1;}
            emit(0x80|((i-start-1) as u8),pixel(start));
        }else{
            while i<end && !(i+1<width && pixel(i)==pixel(i+1)){i+=1;}
            emit((i-start-1) as u8,&row[start*bpp..i*bpp]);
        }
    }
}

pub fn encode(shape:VideoShape,pixels:&[u8])->Result<Vec<u8>> {
    let (kind,bpp,attributes)=fmt(shape)?;
    let bytes=shape.bytes()?;
    if pixels.len()!=bytes{return Err(bad("TGA requires exact tight pixel data"));}
    let row=shape.width as usize*bpp;
    let mut compressed=0usize;
    for y in pixels.chunks_exact(row){
        packetize(y,bpp,|_,data|compressed+=1+data.len());
        // This estimate is monotone. Once raw wins we need not scan more rows.
        if compressed>=bytes{break;}
    }
    let encoded=compressed<bytes;
    let n=18usize.checked_add(if encoded{compressed}else{bytes})
        .and_then(|v|v.checked_add(FOOTER.len())).filter(|&v|v<=MAX_CODED_VIDEO_BYTES)
        .ok_or_else(||limit("TGA coded size limit"))?;
    let mut out=buf(n)?;
    let mut h=[0;18];
    h[2]=kind+if encoded{8}else{0};
    h[12..14].copy_from_slice(&(shape.width as u16).to_le_bytes());
    h[14..16].copy_from_slice(&(shape.height as u16).to_le_bytes());
    h[16]=(8*bpp) as u8;h[17]=0x20|attributes;
    out.extend_from_slice(&h);
    if encoded{
        for y in pixels.chunks_exact(row){packetize(y,bpp,|code,data|{out.push(code);out.extend_from_slice(data);});}
    }else{out.extend_from_slice(pixels);}
    out.extend_from_slice(FOOTER);
    Ok(out)
}

#[cfg(test)]
mod tests{
    use super::*;
    fn shape(width:u32,height:u32,format:PixelId)->VideoShape { VideoShape{width,height,format} }
    fn header(t:u8,bpp:u8,w:u16,h:u16,d:u8)->Vec<u8>{
        let mut v=vec![0;18];v[2]=t;v[12..14].copy_from_slice(&w.to_le_bytes());v[14..16].copy_from_slice(&h.to_le_bytes());
        v[16]=bpp;v[17]=d;v
    }
    #[test]
    fn golden_odd_rectangle_in_all_four_scan_directions(){
        for (dir,stored) in [(0x20,[1,2,3,4,5,6]),(0x30,[3,2,1,6,5,4]),
                             (0x00,[4,5,6,1,2,3]),(0x10,[6,5,4,3,2,1])]{
            for (fmt,kind,bpp,attrs) in [(PixelId::Gray8,3,1,0),(PixelId::Bgr24,2,3,0),(PixelId::Bgra8,2,4,8)]{
                let s=shape(3,2,fmt);
                let lanes=|i:u8|->Vec<u8>{(0..bpp).map(|k|if k==3 {0} else {i+k*36}).collect()};
                let expect:Vec<u8>=(1..=6).flat_map(lanes).collect();
                for encoded in [false,true]{
                    let mut w=header(kind+if encoded{8}else{0},8*bpp,3,2,dir|attrs);
                    if encoded {w.push(5);} // one literal spanning 2 rows
                    for i in stored {w.extend(lanes(i));}
                    assert_eq!(decode(&w,s).unwrap(),expect);
                    w.extend_from_slice(FOOTER);assert_eq!(decode(&w,s).unwrap(),expect);
                }
            }
        }
    }
    #[test]
    fn mixed_run_spanning_bottom_right_scanlines(){
        // Wire order bottom-right first: 3, 9, 9 | 9, 2, 1.
        let mut f=header(11,8,3,2,0x10);
        f.extend_from_slice(&[0x00,3,0x82,9,0x01,2,1]);
        assert_eq!(decode(&f,shape(3,2,PixelId::Gray8)).unwrap(),[1,2,9,9,9,3]);
        f.push(0x00);assert!(decode(&f,shape(3,2,PixelId::Gray8)).is_err());
    }
    #[test]
    fn canonical_packet_boundaries_and_raw_choice(){
        for (fmt,kind,bpp,attrs) in [(PixelId::Gray8,3,1,0),(PixelId::Bgr24,2,3,0),(PixelId::Bgra8,2,4,8)] {
            let s=shape(129,2,fmt);
            let mut px=vec![0x5c;129*2*bpp];px[128*bpp]=42;
            let w=encode(s,&px).unwrap();
            assert_eq!(w[2],kind+8);assert_eq!(w[17],0x20|attrs); assert_eq!(decode(&w,s).unwrap(),px);
            assert_eq!(w[18],0xff);assert_eq!(w[19+bpp],0); // run 128 + one literal in row 0
            assert_eq!(w[20+2*bpp],0xff); // row 1 starts a fresh packet
            assert_eq!(&w[w.len()-26..],FOOTER);
            let s=shape(7,3,fmt);let raw=(0..7*3*bpp).map(|i|(i*41+5) as u8).collect::<Vec<_>>();
            let w=encode(s,&raw).unwrap();assert_eq!(w[2],kind);assert_eq!(&w[18..w.len()-26],raw);
            assert_eq!(decode(&w,s).unwrap(),raw);
        }
    }
    #[test]
    fn strict_suffix_after_raster_not_by_signature_guess(){
        let s=shape(26,1,PixelId::Gray8);
        let mut w=header(3,8,26,1,32);w.extend_from_slice(FOOTER);
        assert_eq!(decode(&w,s).unwrap(),FOOTER);
        w.extend_from_slice(FOOTER);assert_eq!(decode(&w,s).unwrap(),FOOTER);
        for i in [0,4,8,25]{let mut v=w.clone();v[44+i]^=1;assert!(decode(&v,s).is_err());}
        let mut trailing=w.clone();trailing.push(0);assert!(decode(&trailing,s).is_err());
    }
    #[test]
    fn validation_catches_geometry_metadata_truncation_and_packet_overshoot(){
        let s=shape(3,1,PixelId::Bgr24);
        let mut v=header(10,24,3,1,32);v.extend_from_slice(&[0x82,1,2,3]);assert_eq!(decode(&v,s).unwrap(),[1,2,3,1,2,3,1,2,3]);
        for i in 0..v.len(){assert!(decode(&v[..i],s).is_err());}
        for (off,value) in [(0,1),(1,1),(2,9),(3,7),(8,1),(10,1),(12,4),(16,16),(17,64),(17,33),(18,0x83),(18,2)]{
            let mut b=v.clone();b[off]=value;assert!(decode(&b,s).is_err());
        }
        let mut x=header(2,32,1,1,32);x.extend_from_slice(&[1,2,3,4]);
        assert!(decode(&x,shape(1,1,PixelId::Bgra8)).is_err()); // missing declared attribute bits
        assert!(encode(shape(4097,1,PixelId::Gray8),&[0]).is_err());
        assert!(encode(shape(1,1,PixelId::Rgb24),&[0;3]).is_err());assert!(encode(s,&[0;8]).is_err());
    }
}
