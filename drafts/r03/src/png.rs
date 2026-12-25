//! Strict one-image PNG: non-interlaced, 8- or 16-bit grayscale, RGB or straight RGBA.
//! Pixel bytes are in native PNG order; no transfer function, compositing,
//! color management or transparency-key inference. Indexed 8-bit PNG may
//! decode to exact straight RGBA8 using PLTE and optional tRNS; no indexed encode.
//! The only other ancillary chunk admitted is a single pre-IDAT pHYs with unknown units and
//! equal, nonzero axes: it declares only square pixels, not a physical density.
//! Other metadata-bearing images are refused rather than silently stripped.
//! All chunk CRCs and the zlib stream are checked; concatenation is forbidden.

use crate::video::VideoShape;
use crate::MAX_CODED_VIDEO_BYTES;
use fm_core::layout::PixelId;
use fm_core::{ErrorKind, MediaError, Result};

const SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
const MAX_CHUNKS: usize = 65_536;
fn bad(msg: &'static str) -> MediaError { MediaError::new(ErrorKind::InvalidData, msg) }
fn limit(msg: &'static str) -> MediaError { MediaError::new(ErrorKind::ResourceLimit, msg) }
fn unsupported(msg: &'static str) -> MediaError { MediaError::new(ErrorKind::Unsupported, msg) }
fn allocated(n: usize) -> Result<Vec<u8>> {
    let mut v = Vec::new();
    v.try_reserve_exact(n).map_err(|_|limit("PNG allocation failed"))?;
    Ok(v)
}
fn format(shape: VideoShape) -> Result<(u8,usize,u8,bool)> {
    match shape.format {
        PixelId::Gray8 => Ok((0,1,8,false)),
        PixelId::Rgb24 => Ok((2,3,8,false)),
        PixelId::Rgba8 => Ok((6,4,8,false)),
        PixelId::Gray16Be => Ok((0,2,16,false)),
        PixelId::Gray16Le => Ok((0,2,16,true)),
        PixelId::Rgb48Be => Ok((2,6,16,false)),
        PixelId::Rgb48Le => Ok((2,6,16,true)),
        PixelId::Rgba64Be => Ok((6,8,16,false)),
        PixelId::Rgba64Le => Ok((6,8,16,true)),
        _ => Err(unsupported("PNG profile requires packed grayscale/RGB/RGBA 8/16 bit")),
    }
}

const fn crc_table() -> [u32;256] {
    let mut t=[0;256];
    let mut n=0;
    while n<256 {
        let mut v=n as u32;
        let mut bit=0;
        while bit<8 {
            v=if v&1==0 {v>>1} else {(v>>1)^0xedb88320};
            bit+=1;
        }
        t[n]=v;n+=1;
    }
    t
}
const CRC:[u32;256]=crc_table();
pub(crate) fn crc(data:&[u8])->u32 {
    let mut v=u32::MAX;
    for &b in data {v=(v>>8)^CRC[usize::from(v as u8 ^ b)];}
    !v
}

// Caller has already checked that at least four bytes are present.
fn be32(s:&[u8])->u32 {u32::from_be_bytes([s[0],s[1],s[2],s[3]])}
struct Chunk<'a> { kind:&'a [u8], data:&'a [u8], end:usize }
fn chunk(input:&[u8], pos:usize)->Result<Chunk<'_>> {
    let s=input.get(pos..).ok_or_else(||bad("PNG chunk offset invalid"))?;
    if s.len()<12 {return Err(bad("truncated PNG chunk"));}
    let n=be32(s) as usize;
    if n>s.len()-12 {return Err(bad("PNG chunk exceeds remaining input"));}
    let kind=&s[4..8];
    if !kind.iter().all(u8::is_ascii_alphabetic) || !kind[2].is_ascii_uppercase() {
        return Err(bad("illegal PNG chunk type"));
    }
    if crc(&s[4..8+n])!=be32(&s[8+n..]) {return Err(bad("PNG chunk CRC mismatch"));}
    Ok(Chunk{kind,data:&s[8..8+n],end:pos+12+n})
}
fn paeth(a:u8,b:u8,c:u8)->u8 {
    let p=i32::from(a)+i32::from(b)-i32::from(c);
    let da=(p-i32::from(a)).abs();let db=(p-i32::from(b)).abs();let dc=(p-i32::from(c)).abs();
    if da<=db && da<=dc {a} else if db<=dc {b} else {c}
}
fn predictors(a:u8,b:u8,c:u8)->[u8;5] {
    [0,a,b,((u16::from(a)+u16::from(b))/2) as u8,paeth(a,b,c)]
}
fn unfilter(scan:&mut Vec<u8>,row:usize,height:usize,bpp:usize)->Result<()> {
    for y in 0..height {
        let dst=y*row;
        let src=y*(row+1);
        let tag=scan[src];
        if tag>4 {return Err(bad("invalid PNG row filter"));}
        for x in 0..row {
            let at=dst+x;
            let a=if x>=bpp {scan[at-bpp]} else {0};
            let b=if y!=0 {scan[at-row]} else {0};
            let c=if x>=bpp && y!=0 {scan[at-row-bpp]} else {0};
            // Writes are strictly behind the unread filtered byte stream.
            scan[at]=scan[src+1+x].wrapping_add(predictors(a,b,c)[usize::from(tag)]);
        }
    }
    scan.truncate(row*height);
    Ok(())
}

pub fn decode(input:&[u8],shape:VideoShape)->Result<Vec<u8>> {
    let (color,mut bpp,depth,little)=format(shape)?;
    let pixels=shape.bytes()?;
    if input.len()>MAX_CODED_VIDEO_BYTES {return Err(limit("coded PNG exceeds size limit"));}
    if !input.starts_with(SIGNATURE) {return Err(bad("incorrect PNG signature"));}
    let h=chunk(input,SIGNATURE.len())?;
    if h.kind!=b"IHDR" || h.data.len()!=13 {return Err(bad("IHDR must be the first PNG chunk and have 13 bytes"));}
    if be32(h.data)!=shape.width || be32(&h.data[4..])!=shape.height {return Err(bad("PNG geometry disagrees with stream"));}
    let indexed=h.data[9]==3 && shape.format==PixelId::Rgba8;
    if h.data[8]!=depth || (!matches!(h.data[9],0|2|6) && !indexed) || h.data[10..13]!=[0,0,0] {
        return Err(unsupported("PNG depth, color, compression, filter or interlace outside profile"));
    }
    if !indexed && h.data[9]!=color { return Err(bad("PNG pixel format differs from stream")); }
    if indexed {bpp=1;}

    // First pass: verify framing, ordering and CRCs before allocating. Save
    // only the byte extent of the consecutive IDAT run, not a list of chunks.
    let mut pos=h.end;
    let mut chunks=1usize;
    let mut phys=false;
    let mut palette:Option<&[u8]>=None;
    let mut alpha:Option<&[u8]>=None;
    let mut first=None;
    let mut run_end=0;
    let mut compressed=0;
    let mut count=0usize;
    loop {
        if chunks==MAX_CHUNKS {return Err(limit("PNG chunk count limit"));}
        let c=chunk(input,pos)?;chunks+=1;
        match c.kind {
            b"IDAT"=>{
                if indexed && palette.is_none(){return Err(bad("indexed PNG requires PLTE before IDAT"));}
                first.get_or_insert(pos);
                compressed+=c.data.len(); // subset of already bounded input
                run_end=c.end;count+=1;
            }
            b"PLTE" if indexed=>{
                if first.is_some()||palette.is_some()||alpha.is_some()||c.data.is_empty()||c.data.len()%3!=0||c.data.len()>768{
                    return Err(bad("indexed PNG invalid PLTE"));
                }
                palette=Some(c.data);
            }
            b"tRNS" if indexed=>{
                let entries=palette.ok_or_else(||bad("indexed PNG tRNS requires PLTE"))?.len()/3;
                if first.is_some()||alpha.is_some()||c.data.is_empty()||c.data.len()>entries{
                    return Err(bad("indexed PNG invalid tRNS"));
                }
                alpha=Some(c.data);
            }
            b"pHYs"=>{
                if phys || first.is_some() || c.data.len()!=9 {return Err(bad("invalid PNG pHYs order, duplication or size"));}
                if c.data[8]!=0 || be32(c.data)==0 || be32(c.data)!=be32(&c.data[4..]) {
                    return Err(unsupported("PNG physical density or nonsquare pixels cannot be retained"));
                }
                phys=true;
            }
            b"IEND"=>{
                if first.is_none() || compressed==0 || !c.data.is_empty() || c.end!=input.len() {
                    return Err(bad("missing PNG data, invalid IEND or trailing bytes"));
                }
                break;
            }
            b"IHDR"=>return Err(bad("duplicate PNG IHDR")),
            _=>return Err(unsupported("unhandled PNG chunk; metadata is not silently discarded")),
        }
        pos=c.end;
    }
    let first=first.ok_or_else(||bad("missing PNG IDAT"))?;
    let height=shape.height as usize;
    let row=if indexed {shape.width as usize}else{pixels/height}; // checked geometry
    let expected=(row*height).checked_add(height).ok_or_else(||limit("PNG scanline extent overflow"))?;
    let owned;
    let idat=if count==1 {
        &input[first+8..run_end-4]
    } else {
        let mut joined=allocated(compressed)?;
        let mut cursor=first;
        while cursor<run_end {
            // Immutable input and all offsets/lengths verified in the first pass.
            let n=be32(&input[cursor..]) as usize;
            joined.extend_from_slice(&input[cursor+8..cursor+8+n]);
            cursor+=12+n;
        }
        owned=joined;
        owned.as_slice()
    };
    let mut scan=crate::zlib::inflate(idat,expected)?;
    if scan.len()!=expected {return Err(bad("PNG inflated length mismatch"));}
    unfilter(&mut scan,row,height,bpp)?;
    if indexed {
        let pal=palette.ok_or_else(||bad("missing indexed PNG palette"))?;
        let mut out=allocated(pixels)?;
        for idx in scan {
            let i=usize::from(idx);
            let rgb=pal.get(i*3..i*3+3).ok_or_else(||bad("indexed PNG palette index out of bounds"))?;
            out.extend_from_slice(rgb);
            out.push(alpha.and_then(|a|a.get(i)).copied().unwrap_or(255));
        }
        return Ok(out);
    }
    if little {for x in scan.chunks_exact_mut(2){x.swap(0,1);}}
    Ok(scan)
}

fn emit(out:&mut Vec<u8>,kind:&[u8;4],data:&[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start=out.len();
    out.extend_from_slice(kind);out.extend_from_slice(data);
    let sum=crc(&out[start..]);
    out.extend_from_slice(&sum.to_be_bytes());
}

pub fn encode(shape:VideoShape,pixels:&[u8])->Result<Vec<u8>> {
    let (color,bpp,depth,little)=format(shape)?;
    let n=shape.bytes()?;
    if pixels.len()!=n {return Err(bad("PNG encoder expected a tightly packed complete frame"));}
    let height=shape.height as usize;let row=n/height;
    // Access canonical big-endian wire bytes without an extra full-frame copy.
    let wire=|i:usize| pixels[if little {i^1}else{i}];
    let mut scan=allocated(n.checked_add(height).ok_or_else(||limit("PNG scanline extent overflow"))?)?;
    // Deterministic heuristic: smallest sum of signed residual magnitudes.
    // Ties use the lower filter ID. No arithmetic affects stored samples.
    for y in 0..height {
        let neighbors=|x:usize| {
            let i=y*row+x;
            predictors(if x>=bpp {wire(i-bpp)}else{0},if y!=0{wire(i-row)}else{0},
                       if y!=0 && x>=bpp{wire(i-row-bpp)}else{0})
        };
        let mut scores=[0u32;5]; // at most 4096*8*128 per score
        for x in 0..row {
            let v=wire(y*row+x);
            for (s,p) in scores.iter_mut().zip(neighbors(x)) { *s+=u32::from((v.wrapping_sub(p) as i8).unsigned_abs()); }
        }
        let mut tag=0;
        for i in 1..5 {if scores[i]<scores[tag]{tag=i;}}
        scan.push(tag as u8);
        for x in 0..row {scan.push(wire(y*row+x).wrapping_sub(neighbors(x)[tag]));}
    }
    let z=crate::zlib::encode(&scan)?;
    let size=z.len().checked_add(8+12*3+13).filter(|&v|v<=MAX_CODED_VIDEO_BYTES)
        .ok_or_else(||limit("coded PNG exceeds size limit"))?;
    let mut out=allocated(size)?;
    out.extend_from_slice(SIGNATURE);
    let mut h=[0;13];h[..4].copy_from_slice(&shape.width.to_be_bytes());h[4..8].copy_from_slice(&shape.height.to_be_bytes());
    h[8]=depth;h[9]=color;
    emit(&mut out,b"IHDR",&h);emit(&mut out,b"IDAT",&z);emit(&mut out,b"IEND",&[]);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    // Independent zlib-9 stream + canonical PNG CRCs; filters 0,1,2,3,4 in
    // order, with the compressed stream split inside a DEFLATE block.
    const GOLD:&[u8]=&[137,80,78,71,13,10,26,10,0,0,0,13,73,72,68,82,0,0,0,4,0,0,0,5,8,0,0,0,0,71,198,18,7,0,0,0,5,73,68,65,84,120,218,99,224,18,43,145,92,231,0,0,0,29,73,68,65,84,145,211,96,76,89,24,186,148,233,120,151,218,73,230,39,174,127,191,179,176,255,103,58,15,0,98,228,9,162,83,216,228,204,0,0,0,0,73,69,78,68,174,66,96,130];
    const PIX:&[u8]=&[10,20,30,40,100,5,90,255,43,143,128,200,249,9,65,123,0,255,1,16];
    fn gray()->VideoShape { VideoShape {width:4,height:5,format:PixelId::Gray8} }
    fn with_chunk(at:usize,kind:&[u8;4],data:&[u8])->Vec<u8>{
        let mut v=GOLD[..at].to_vec();emit(&mut v,kind,data);v.extend_from_slice(&GOLD[at..]);v
    }
    fn indexed_fixture(indices:&[u8],pal:&[u8],alpha:Option<&[u8]>)->Vec<u8>{
        let mut v=SIGNATURE.to_vec();let mut h=[0;13];h[3]=3;h[7]=1;h[8]=8;h[9]=3;
        emit(&mut v,b"IHDR",&h);emit(&mut v,b"PLTE",pal);
        if let Some(a)=alpha{emit(&mut v,b"tRNS",a);}
        let mut scan=vec![0];scan.extend_from_slice(indices);
        emit(&mut v,b"IDAT",&crate::zlib::encode(&scan).unwrap());emit(&mut v,b"IEND",&[]);v
    }
    #[test]
    fn indexed_palette_expands_without_compositing(){
        let s=VideoShape{width:3,height:1,format:PixelId::Rgba8};let pal=[100,30,20,1,2,3];
        let f=indexed_fixture(&[0,1,0],&pal,Some(&[0]));
        assert_eq!(decode(&f,s).unwrap(),[100,30,20,0,1,2,3,255,100,30,20,0]);
        for bad in [indexed_fixture(&[0,2,0],&pal,None),indexed_fixture(&[0,1,0],&pal[..5],None),
            indexed_fixture(&[0,1,0],&pal,Some(&[1,2,3])),indexed_fixture(&[0,1,0],&pal,Some(&[]))]{
            assert!(decode(&bad,s).is_err());
        }
        assert!(decode(&f,VideoShape{format:PixelId::Rgb24,..s}).is_err());
    }
    #[test]
    fn sixteen_bit_endian_and_channels(){
        for (le,be) in [(PixelId::Gray16Le,PixelId::Gray16Be),(PixelId::Rgb48Le,PixelId::Rgb48Be),(PixelId::Rgba64Le,PixelId::Rgba64Be)]{
            let l=VideoShape{width:7,height:5,format:le};let b=VideoShape{format:be,..l};
            let raw:Vec<u8>=(0..l.bytes().unwrap()).map(|i| (i*37+10) as u8).collect();
            let wire=encode(l,&raw).unwrap();assert_eq!(wire[24],16);
            let mut swapped=raw.clone();for x in swapped.chunks_exact_mut(2){x.swap(0,1);}
            assert_eq!(wire,encode(b,&swapped).unwrap());
            assert_eq!(decode(&wire,l).unwrap(),raw);assert_eq!(decode(&wire,b).unwrap(),swapped);
            assert!(decode(&wire[..wire.len()-1],l).is_err());
        }
    }
    #[test]
    fn golden_all_filters_split_idat_and_square_pixel_profile() {
        let shape=gray();
        assert_eq!(decode(GOLD,shape).unwrap(),PIX);
        assert_eq!(decode(&with_chunk(33,b"IDAT",&[]),shape).unwrap(),PIX);
        let square=[0,0,0,9,0,0,0,9,0];
        assert_eq!(decode(&with_chunk(33,b"pHYs",&square),shape).unwrap(),PIX);
        assert!(decode(&with_chunk(50,b"pHYs",&square),shape).is_err());
        for v in [[0,0,0,1,0,0,0,2,0],[0,0,0,1,0,0,0,1,1],[0;9]] {
            assert_eq!(decode(&with_chunk(33,b"pHYs",&v),shape).unwrap_err().kind,ErrorKind::Unsupported);
        }
    }
    #[test]
    fn crc_order_truncation_and_unrepresented_metadata_never_accepted() {
        for i in 0..GOLD.len(){assert!(decode(&GOLD[..i],gray()).is_err());}
        for i in 0..GOLD.len(){let mut v=GOLD.to_vec(); v[i]^=1; assert!(decode(&v,gray()).is_err(),"byte {i}");}
        let mut v=GOLD.to_vec(); v.push(0);assert!(decode(&v,gray()).is_err());
        for tag in [b"PLTE",b"tRNS",b"sRGB",b"gAMA",b"tEXt",b"acTL",b"ABCD"] {
            assert_eq!(decode(&with_chunk(33,tag,&[]),gray()).unwrap_err().kind,ErrorKind::Unsupported);
        }
        assert!(decode(&with_chunk(33,b"IHDR",&GOLD[16..29]),gray()).is_err());
        assert!(decode(&with_chunk(33,b"IEND",&[]),gray()).is_err());
        assert!(decode(&with_chunk(33,b"abcd",&[]),gray()).is_err()); // invalid reserved bit
        for (off,value) in [(8,16),(9,3),(10,1),(11,1),(12,1)] {
            let mut v=SIGNATURE.to_vec();let mut h=GOLD[16..29].to_vec();h[off]=value;
            emit(&mut v,b"IHDR",&h); v.extend_from_slice(&GOLD[33..]);assert!(decode(&v,gray()).is_err());
        }
    }
    #[test]
    fn filter_exact_extent_and_chunk_bound_checked_with_valid_checksums() {
        for scan in [vec![0;24],vec![0;26],vec![6;25]]{
            let z=crate::zlib::encode(&scan).unwrap();let mut v=GOLD[..33].to_vec();
            emit(&mut v,b"IDAT",&z); emit(&mut v,b"IEND",&[]);assert!(decode(&v,gray()).is_err());
        }
        let mut v=GOLD[..33].to_vec();
        for _ in 0..MAX_CHUNKS {emit(&mut v,b"IDAT",&[]);}
        v.extend_from_slice(&GOLD[33..]);
        assert_eq!(decode(&v,gray()).unwrap_err().kind,ErrorKind::ResourceLimit);
    }
    #[test]
    fn all_admitted_formats_roundtrip_without_losing_invisible_rgb() {
        for (format,bpp) in [(PixelId::Gray8,1),(PixelId::Rgb24,3),(PixelId::Rgba8,4)] {
            let shape=VideoShape{width:7,height:9,format};
            let mut pixels=(0..7*9*bpp).map(|i|(i*41+234) as u8).collect::<Vec<_>>();
            if bpp==4 {pixels[3]=0;} // Color lanes remain present even for zero alpha.
            let wire=encode(shape,&pixels).unwrap(); assert_eq!(decode(&wire,shape).unwrap(),pixels);
            assert_eq!(encode(shape,&pixels).unwrap(),wire);
            assert!(encode(shape,&pixels[1..]).is_err());
        }
        assert!(decode(GOLD,VideoShape{width:5,..gray()}).is_err());
        assert!(decode(GOLD,VideoShape{format:PixelId::Rgb24,..gray()}).is_err());
        assert!(encode(VideoShape{format:PixelId::Bgr24,..gray()},&[0;60]).is_err());
    }
}
