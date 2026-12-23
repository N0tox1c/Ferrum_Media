//! PC Paintbrush v5, eight bits per plane, row-bounded RLE. Three planes
//! carry RGB; one plane indexes an explicit 256-entry VGA palette at EOF.
//! Gray8 is allowed only for a neutral palette and returns its *intensities*,
//! not its indexes. Request RGB24 to expand other palettes losslessly to
//! displayed colors. Neither unused palette entries nor padding are pixels.
//! Each plane row must be even-sized, with at most 63 bytes of padding. The
//! unused header palette must be absent (all zero) or repeat the VGA prefix.
//! No display offsets, physical resolution, display-size hints, private header
//! data or third-party trailers. The (0,1) unknown-density sentinel in FFmpeg
//! files is accepted in addition to (0,0); no physical DPI is inferred.
use crate::{video::VideoShape, MAX_CODED_VIDEO_BYTES};
use fm_core::layout::PixelId;
use fm_core::{ErrorKind, MediaError, Result};

const HEADER:usize=128;
const VGA:usize=769; // marker followed by 256 RGB triples
fn invalid(m:&'static str)->MediaError {MediaError::new(ErrorKind::InvalidData,m)}
fn unsupported(m:&'static str)->MediaError {MediaError::new(ErrorKind::Unsupported,m)}
fn limit(m:&'static str)->MediaError {MediaError::new(ErrorKind::ResourceLimit,m)}
fn space(n:usize)->Result<Vec<u8>> {
    let mut v=Vec::new();v.try_reserve_exact(n).map_err(|_|limit("PCX allocation failed"))?;Ok(v)
}
fn format(shape:VideoShape)->Result<(usize,usize)> {
    let bytes=shape.bytes()?;
    match shape.format{
        PixelId::Gray8=>Ok((bytes,1)),PixelId::Rgb24=>Ok((bytes,3)),
        _=>Err(unsupported("PCX profile requires Gray8 or RGB24")),
    }
}
fn le(v:&[u8],i:usize)->usize{usize::from(u16::from_le_bytes([v[i],v[i+1]]))}
fn set(v:&mut[u8],i:usize,n:usize){v[i..i+2].copy_from_slice(&(n as u16).to_le_bytes());}

fn read_line(src:&mut &[u8],line:&mut[u8])->Result<()> {
    let mut at=0;
    while at<line.len(){
        let (&lead,rest)=src.split_first().ok_or_else(||invalid("truncated PCX scanline"))?;
        let (count,value,after)=if lead&0xc0==0xc0{
            let count=usize::from(lead&0x3f);
            if count==0{return Err(invalid("zero PCX run length"));}
            let (&value,r)=rest.split_first().ok_or_else(||invalid("truncated PCX run value"))?;
            (count,value,r)
        }else{(1,lead,rest)};
        if count>line.len()-at{return Err(invalid("PCX run crosses scanline boundary"));}
        line[at..at+count].fill(value);at+=count;*src=after;
    }
    Ok(())
}
pub fn decode(input:&[u8],shape:VideoShape)->Result<Vec<u8>> {
    let (n,bpp)=format(shape)?;
    if input.len()>MAX_CODED_VIDEO_BYTES{return Err(limit("PCX coded extent exceeds ceiling"));}
    let (h,data)=input.split_at_checked(HEADER).ok_or_else(||invalid("truncated PCX header"))?;
    if h[0]!=10{return Err(invalid("not a PCX image"));}
    if h[1]!=5 || h[2]!=1 || h[3]!=8{return Err(unsupported("PCX profile requires v5 RLE and 8 bits per plane"));}
    if le(h,4)!=0 || le(h,6)!=0{return Err(unsupported("nonzero PCX origin cannot be represented"));}
    let w=le(h,8)+1;let ht=le(h,10)+1;
    if w!=shape.width as usize || ht!=shape.height as usize{return Err(invalid("PCX dimensions differ from selected shape"));}
    if !matches!((le(h,12),le(h,14)),(0,0)|(0,1)){
        return Err(unsupported("PCX density cannot be preserved"));
    }
    if h[64]!=0 || h[74..128].iter().any(|&v|v!=0){
        return Err(unsupported("PCX private or reserved header bytes unsupported"));
    }
    if le(h,70)!=0 || le(h,72)!=0{return Err(unsupported("PCX screen size hint cannot be preserved"));}
    let planes=usize::from(h[65]);let stride=le(h,66);
    if planes!=1 && planes!=3{return Err(unsupported("PCX unsupported plane count"));}
    if planes==3 && bpp!=3{return Err(unsupported("PCX RGB to Gray8 would convert color"));}
    if stride<w || stride&1!=0{return Err(invalid("PCX bytes-per-line must fit a complete even plane"));}
    if stride-w>63{return Err(limit("PCX scanline padding exceeds bounded alignment profile"));}
    let hint=le(h,68);
    if hint>2 || (planes==3 && hint==2){return Err(unsupported("unsupported PCX palette interpretation"));}
    let (mut src,palette)=if planes==1{
        if data.len()<VGA{return Err(invalid("PCX indexed image lacks trailing VGA palette"));}
        let (compressed,vga)=data.split_at(data.len()-VGA);
        if vga[0]!=0x0c{return Err(invalid("invalid PCX VGA palette marker"));}
        let palette=&vga[1..];
        if (bpp==1 || hint==2) && palette.chunks_exact(3).any(|p|p[0]!=p[1] || p[0]!=p[2]){
            return Err(unsupported("PCX color palette cannot be interpreted as grayscale"));
        }
        if h[16..64].iter().any(|&v|v!=0) && h[16..64]!=palette[..48]{
            return Err(unsupported("extra legacy PCX palette differs from active palette"));
        }
        (compressed,Some(palette))
    }else{
        if h[16..64].iter().any(|&v|v!=0){return Err(unsupported("ancillary palette on truecolor PCX unsupported"));}
        (data,None)
    };
    let mut out=space(n)?;
    // Padding is bounded even on very narrow rasters; only one row of working
    // storage is ever allocated, not a fully padded image.
    let mut line=space(stride*planes)?;line.resize(stride*planes,0);
    for _ in 0..ht{
        read_line(&mut src,&mut line)?;
        match palette{
            Some(pal)=>for &index in &line[..w]{
                let i=usize::from(index)*3;
                if bpp==1{out.push(pal[i]);}else{out.extend_from_slice(&pal[i..i+3]);}
            },
            None=>for x in 0..w{out.extend_from_slice(&[line[x],line[stride+x],line[2*stride+x]]);},
        }
    }
    if !src.is_empty(){return Err(invalid("extra bytes after PCX scanlines"));}
    Ok(out)
}

// Runs stop at each plane for broad reader interoperability. The decoder also
// accepts a run crossing a plane boundary inside the same complete scanline.
fn visit<F:FnMut(usize,u8)->Result<()>>(pixels:&[u8],width:usize,planes:usize,mut emit:F)->Result<()> {
    let stride=width.next_multiple_of(2);
    for row in pixels.chunks_exact(width*planes){
        for plane in 0..planes{
            let lane=|x:usize| if x<width{row[x*planes+plane]}else{0};
            let mut x=0;
            while x<stride{
                let value=lane(x);let mut len=1;
                while len<63 && x+len<stride && lane(x+len)==value{len+=1;}
                emit(len,value)?;x+=len;
            }
        }
    }
    Ok(())
}
pub fn encode(shape:VideoShape,pixels:&[u8])->Result<Vec<u8>> {
    let (n,planes)=format(shape)?;
    if pixels.len()!=n{return Err(invalid("PCX input length differs from selected shape"));}
    let (w,h)=(shape.width as usize,shape.height as usize);
    let mut total=HEADER+if planes==1{VGA}else{0};
    // Exact two-pass sizing: noisy escaped data may exceed the coded ceiling;
    // compressible full-size rasters remain eligible. No unbounded Vec growth.
    visit(pixels,w,planes,|len,value|{
        total+=if len==1 && value<0xc0{1}else{2};
        if total>MAX_CODED_VIDEO_BYTES{return Err(limit("encoded PCX exceeds coded ceiling"));}Ok(())
    })?;
    let mut out=space(total)?;out.resize(HEADER,0);
    out[..4].copy_from_slice(&[10,5,1,8]);set(&mut out,8,w-1);set(&mut out,10,h-1);
    out[65]=planes as u8;set(&mut out,66,w.next_multiple_of(2));set(&mut out,68,if planes==1{2}else{1});
    visit(pixels,w,planes,|len,value|{
        if len!=1 || value>=0xc0{out.push(0xc0|len as u8);}
        out.push(value);Ok(())
    })?;
    if planes==1{out.push(0x0c);for v in 0..=255{out.extend_from_slice(&[v,v,v]);}}
    Ok(out)
}

#[cfg(test)]mod tests{
    use super::*;
    fn s(w:u32,h:u32,format:PixelId)->VideoShape {VideoShape{width:w,height:h,format}}
    fn header(w:usize,h:usize,planes:u8,stride:usize)->Vec<u8>{
        let mut b=vec![0;128];b[..4].copy_from_slice(&[10,5,1,8]);set(&mut b,8,w-1);set(&mut b,10,h-1);
        b[65]=planes;set(&mut b,66,stride);b
    }
    fn indexed(w:usize,line:&[u8],pal:impl Fn(u8)->[u8;3])->Vec<u8>{
        let mut b=header(w,1,1,w.next_multiple_of(2));b.extend_from_slice(line);b.push(12);
        for i in 0..=255 {b.extend_from_slice(&pal(i));}b
    }
    #[test]fn indexed_lookup_is_not_an_index_copy_or_implicit_grayscale_conversion(){
        let one=indexed(3,&[1,2,7,0],|i|[255-i;3]);
        assert_eq!(decode(&one,s(3,1,PixelId::Gray8)).unwrap(),[254,253,248]);
        let color=indexed(3,&[1,2,7,0],|i|[i,255-i,i^0xaa]);
        assert_eq!(decode(&color,s(3,1,PixelId::Gray8)).unwrap_err().kind,ErrorKind::Unsupported);
        assert_eq!(decode(&color,s(3,1,PixelId::Rgb24)).unwrap(),[1,254,0xab,2,253,0xa8,7,248,0xad]);
        let mut meta=color;set(&mut meta,68,2);
        assert!(decode(&meta,s(3,1,PixelId::Rgb24)).is_err());
    }
    #[test]fn row_decoder_handles_odd_width_padding_cross_plane_runs_and_escape_literals(){
        let mut b=header(3,1,3,4);
        // R = [1,2,3], padding 6 matches start of G; B ends with escaped ff.
        b.extend_from_slice(&[1,2,3,0xc3,6,9,92,8,7,0xc1,255,37]);
        assert_eq!(decode(&b,s(3,1,PixelId::Rgb24)).unwrap(),[1,6,8,2,6,7,3,9,255]);
        let mut b=header(2,2,3,2);b.extend_from_slice(&[0xc6,8,0xc6,9]);
        let mut exact=vec![8;6];exact.extend_from_slice(&[9;6]);assert_eq!(decode(&b,s(2,2,PixelId::Rgb24)).unwrap(),exact);
        // Same total decoded length, but an invalid packet crossing scanlines.
        b[128]=0xc7;b[130]=0xc5;assert!(decode(&b,s(2,2,PixelId::Rgb24)).is_err());
    }
    #[test]fn canonical_writer_splits_long_runs_and_escapes_ambiguous_values(){
        for n in [1,2,3,62,63,64,126,127,128,255,256,4095,4096]{
            let shape=s(n,1,PixelId::Gray8);let raw=vec![250;n as usize];let b=encode(shape,&raw).unwrap();
            assert_eq!(decode(&b,shape).unwrap(),raw);
            assert_eq!(decode(&b,s(n,1,PixelId::Rgb24)).unwrap(),vec![250;3*n as usize]);
            assert_eq!(le(&b,66),(n as usize).next_multiple_of(2));assert_eq!(b[b.len()-769],12);
            assert_eq!(b[128],0xc0|n.min(63) as u8);
            assert_eq!(b[129],250);
        }
        let s=s(3,1,PixelId::Rgb24);let src=[1,4,0xc0,2,5,0xc1,3,6,0xff];
        let b=encode(s,&src).unwrap();assert_eq!(&b[128..],&[1,2,3,0,4,5,6,0,0xc1,0xc0,0xc1,0xc1,0xc1,255,0]);
        assert_eq!(decode(&b,s).unwrap(),src);
    }
    #[test]fn strict_metadata_header_and_palette_boundaries(){
        let mut b=indexed(2,&[1,2],|i|[i;3]);let s=s(2,1,PixelId::Gray8);
        for (off,value) in [(12,72),(14,2),(4,1),(6,1),(64,1),(70,2),(72,2),(74,1),(127,9),(68,255),(65,4),(1,3),(2,0),(3,4)] {
            let mut x=b.clone();x[off]=value;assert!(decode(&x,s).is_err(),"accepted {off}");
        }
        let mut x=b.clone();x[16]=42;assert!(decode(&x,s).is_err());
        let index=b.len()-768;
        let mut x=b.clone();x[16..64].copy_from_slice(&b[index..index+48]);assert_eq!(decode(&x,s).unwrap(),[1,2]);
        let mut x=b.clone();x[index-1]=0;assert!(decode(&x,s).is_err());
        b[14]=1;assert!(decode(&b,s).is_ok());
    }
    #[test]fn reject_truncation_overrun_trailing_bytes_and_storage_amplification(){
        let base=header(2,1,3,2);let selected=s(2,1,PixelId::Rgb24);let mut good=base.clone();good.extend_from_slice(&[0xc6,42]);
        for n in 0..good.len(){assert!(decode(&good[..n],selected).is_err(),"accepted prefix {n}");}
        for data in [&[0xc0,4][..],&[0xc7,3],&[0xc6,1,0],&[0xc5,4,0xc1]] {
            let mut b=base.clone();b.extend_from_slice(data);assert!(decode(&b,selected).is_err());}
        let mut b=good.clone();set(&mut b,66,1);assert!(decode(&b,selected).is_err());
        set(&mut b,66,65_534);assert_eq!(decode(&b,selected).unwrap_err().kind,ErrorKind::ResourceLimit);
        b=good;set(&mut b,8,2);assert!(decode(&b,selected).is_err());
        assert_eq!(encode(s(4097,1,PixelId::Gray8),&[]).unwrap_err().kind,ErrorKind::ResourceLimit);
    }
}
