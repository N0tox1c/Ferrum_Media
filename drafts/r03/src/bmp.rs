//! Windows BMP file header + BITMAPINFOHEADER, BI_RGB, 24-bit BGR or 8-bit grayscale identity palette.
//! The logical frame is top-down and tightly packed. File padding has no pixel
//! meaning and may contain arbitrary bytes; it is always zeroed by the encoder.
//! Indexed BI_RGB (1/4/8 bits) and dense BI_RLE8 decode into BGR24 by exact
//! palette lookup, no alpha or color conversion. Extension headers, density, gaps
//! and trailers remain unsupported. The explicit indexed encoder preserves exact
//! colors when BI_RGB or dense BI_RLE8 is smaller than the 24-bit representation.
//! The original encode() retains its canonical 24-bit BGR or Gray8 profile.
use crate::video::VideoShape;
use fm_core::layout::PixelId;
use fm_core::{ErrorKind, MediaError, Result};

const HEADER: usize = 14 + 40;

fn bad(msg: &'static str) -> MediaError { MediaError::new(ErrorKind::InvalidData, msg) }
fn unsupported(msg: &'static str) -> MediaError { MediaError::new(ErrorKind::Unsupported, msg) }
fn limit(msg: &'static str) -> MediaError { MediaError::new(ErrorKind::ResourceLimit, msg) }

// These offsets are used only on a complete HEADER-sized prefix checked by decode().
fn u16le(h: &[u8], i: usize) -> u16 { u16::from_le_bytes([h[i], h[i+1]]) }
fn u32le(h: &[u8], i: usize) -> u32 { u32::from_le_bytes([h[i], h[i+1], h[i+2], h[i+3]]) }
fn i32le(h: &[u8], i: usize) -> i32 { i32::from_le_bytes([h[i], h[i+1], h[i+2], h[i+3]]) }

struct Layout { row: usize, stride: usize, height: usize, pixels: usize, image: usize, file: usize, offset:usize, bits:u16 }

fn layout(shape: VideoShape) -> Result<Layout> {
    let (bpp,bits,offset) = match shape.format {PixelId::Bgr24=>(3,24,HEADER),PixelId::Gray8=>(1,8,HEADER+1024),_=>return Err(unsupported("BMP requires BGR24 or Gray8 identity palette"))};
    let pixels = shape.bytes()?;
    let width = usize::try_from(shape.width).map_err(|_| limit("BMP host width"))?;
    let height = usize::try_from(shape.height).map_err(|_| limit("BMP host height"))?;
    let row = width.checked_mul(bpp).ok_or_else(|| limit("BMP row size"))?;
    let stride = row.checked_add(3).ok_or_else(|| limit("BMP row alignment"))? & !3;
    let image = stride.checked_mul(height).ok_or_else(|| limit("BMP raster length"))?;
    let file = offset.checked_add(image).ok_or_else(|| limit("BMP file length"))?;
    if file > crate::MAX_CODED_VIDEO_BYTES || u32::try_from(file).is_err() {
        return Err(limit("BMP coded byte limit"));
    }
    Ok(Layout { row, stride, height, pixels, image, file, offset,bits })
}

fn zeroed(n: usize) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    out.try_reserve_exact(n).map_err(|_| limit("BMP allocation"))?;
    out.resize(n, 0);
    Ok(out)
}

fn indexed_decode(input:&[u8],h:&[u8],s:VideoShape,l:&Layout)->Result<Vec<u8>> {
    let bits=u16le(h,28);let compression=u32le(h,30);let width=s.width as usize;let height=s.height as usize;
    if !matches!(bits,1|4|8)||!matches!((bits,compression),(_,0)|(8,1)){
        return Err(unsupported("BMP indexed compression or bits"));
    }
    let signed_h=i32le(h,22);
    if i32le(h,18)!=s.width as i32||signed_h==0||signed_h.unsigned_abs()!=s.height||
       u16le(h,26)!=1||h[38..46]!=[0;8]||u32le(h,50)!=0{
        return Err(bad("BMP indexed geometry or metadata"));
    }
    if compression==1&&signed_h<0{return Err(unsupported("top-down RLE BMP"));}
    let used=u32le(h,46);let capacity=1usize<<bits;
    let entries=if used==0{capacity}else{usize::try_from(used).map_err(|_|bad("palette count"))?};
    if entries==0||entries>capacity{return Err(bad("BMP palette extent"));}
    let offset=HEADER+entries*4;
    if u32le(h,10) as usize!=offset{return Err(bad("BMP indexed raster offset"));}
    let table=input.get(HEADER..offset).ok_or_else(||bad("truncated BMP palette"))?;
    if table.chunks_exact(4).any(|p|p[3]!=0){return Err(unsupported("BMP nonzero RGBQUAD reserved byte"))}
    let raster=input.get(offset..).ok_or_else(||bad("truncated BMP indexed raster"))?;
    let declared=u32le(h,34);
    if declared!=0&&declared as usize!=raster.len(){return Err(bad("BMP indexed declared length"));}
    let mut out=zeroed(l.pixels)?;
    let mut put=|stored:usize,x:usize,idx:u8|->Result<()>{
        if stored>=height||x>=width||usize::from(idx)>=entries{return Err(bad("BMP indexed position or palette index"));}
        let y=if signed_h<0{stored}else{height-1-stored};let p=3*(y*width+x);
        let i=usize::from(idx)*4;out[p..p+3].copy_from_slice(&table[i..i+3]);Ok(())
    };
    if compression==0{
        let stride=(width*usize::from(bits)).div_ceil(32)*4;
        if raster.len()!=stride*height{return Err(bad("BMP indexed raster length"));}
        for (row,data) in raster.chunks_exact(stride).enumerate(){
            for x in 0..width{
                let idx=match bits {8=>data[x],4=>if x%2==0{data[x/2]>>4}else{data[x/2]&15},1=>(data[x/8]>>(7-x%8))&1,_=>unreachable!()};
                put(row,x,idx)?;
            }
        }
    }else{
        // Dense RLE8 only: no skipped positions or delta commands. Each run
        // is row-bounded; only exact complete rows and a terminal EOB accepted.
        let (mut row,mut x,mut pos)=(0usize,0usize,0usize);
        loop {
            let code=raster.get(pos..pos+2).ok_or_else(||bad("truncated BMP RLE8 command"))?;
            pos+=2;let n=usize::from(code[0]);let v=code[1];
            if n>0{
                if row>=height||n>width-x{return Err(bad("BMP RLE8 run overflows row"));}
                for _ in 0..n{put(row,x,v)?;x+=1;}
            }else{
                match v {
                    0=>{if x!=width||row>=height{return Err(bad("BMP RLE8 incomplete row"))}row+=1;x=0;}
                    1=>{if !((row==height&&x==0)||(row==height-1&&x==width))||pos!=raster.len(){return Err(bad("BMP RLE8 incomplete raster or trailing bytes"))}break;}
                    2=>return Err(unsupported("BMP RLE8 delta not in dense profile")),
                    _=>{
                        let n=usize::from(v);
                        if row>=height||n>width-x{return Err(bad("BMP RLE8 absolute run overflows row"));}
                        let bytes=raster.get(pos..pos+n).ok_or_else(||bad("truncated BMP RLE8 absolute run"))?;
                        for &v in bytes{put(row,x,v)?;x+=1;}
                        pos+=n+(n&1);
                        if pos>raster.len(){return Err(bad("missing BMP RLE8 padding"));}
                    }
                }
            }
        }
    }
    Ok(out)
}

pub fn decode(input: &[u8], shape: VideoShape) -> Result<Vec<u8>> {
    let l = layout(shape)?;
    if input.len() > crate::MAX_CODED_VIDEO_BYTES { return Err(limit("BMP input limit")); }
    let h = input.get(..HEADER).ok_or_else(|| bad("truncated BMP header"))?;
    if &h[..2] != b"BM" { return Err(bad("BMP file signature")); }
    if u64::from(u32le(h, 2)) != input.len() as u64 { return Err(bad("BMP file length mismatch")); }
    if h[6..10] != [0; 4] { return Err(bad("reserved BMP file-header fields")); }
    if u32le(h, 14) != 40 { return Err(unsupported("requires BITMAPINFOHEADER")); }
    if shape.format==PixelId::Bgr24&&matches!(u16le(h,28),1|4|8){return indexed_decode(input,h,shape,&l);}
    let offset = u32le(h, 10);
    if offset < HEADER as u32 || u64::from(offset) > input.len() as u64 {
        return Err(bad("BMP pixel offset outside valid region"));
    }
    if offset != l.offset as u32 { return Err(unsupported("BMP gap or unexpected table before pixels")); }
    if u16le(h, 26) != 1 { return Err(bad("BMP plane count must be one")); }
    if u16le(h, 28) != l.bits || u32le(h, 30) != 0 { return Err(unsupported("requires uncompressed selected BMP profile")); }
    if h[38..46] != [0; 8] { return Err(unsupported("BMP pixel-density metadata unsupported")); }
    let used=u32le(h,46);let important=u32le(h,50);
    if l.bits==8 {
        if !matches!(used,0|256)||important!=0{return Err(unsupported("BMP requires full identity grayscale table"))}
        let palette=input.get(HEADER..l.offset).ok_or_else(||bad("truncated BMP palette"))?;
        for (i,p) in palette.chunks_exact(4).enumerate(){
            let v=i as u8;if p!=[v,v,v,0]{return Err(unsupported("BMP nonidentity grayscale palette"));}
        }
    }else if used!=0||important!=0{return Err(unsupported("BMP palette or important colors unsupported"))}
    let width = i32le(h, 18);
    let height = i32le(h, 22);
    if width <= 0 || height == 0 { return Err(bad("invalid BMP dimensions")); }
    if width as u32 != shape.width || height.unsigned_abs() != shape.height {
        return Err(bad("BMP dimensions differ from stream"));
    }
    let declared = u32le(h, 34);
    if declared != 0 && declared as usize != l.image { return Err(bad("BMP raster size mismatch")); }
    if input.len() != l.file { return Err(bad("BMP raster truncated or unexpected trailing bytes")); }
    let mut pixels = zeroed(l.pixels)?;
    for (stored, scanline) in input[l.offset..].chunks_exact(l.stride).enumerate() {
        let y = if height < 0 { stored } else { l.height - 1 - stored };
        let start = y * l.row;
        pixels[start..start+l.row].copy_from_slice(&scanline[..l.row]);
    }
    Ok(pixels)
}

// Deterministic dense RLE8 packets. Repeats of three or more are coded
// runs; literals 1/2 use individual count-1 packets (absolute mode reserved).
// Each packet stays in the row; complete rows end with EOL and frame with EOB.
fn visit_bmp_rle8(row:&[u8],mut emit:impl FnMut(&[u8])){
    let mut i=0;
    while i<row.len(){
        let start=i;
        let mut run=1usize;
        while run<255&&i+run<row.len()&&row[i+run]==row[i]{run+=1;}
        if run>=3 {emit(&[run as u8,row[i]]);i+=run;continue;}
        i+=run;
        while i<row.len()&&i-start<255 {
            if i+2<row.len()&&row[i]==row[i+1]&&row[i]==row[i+2]{break;}
            i+=1;
        }
        let count=i-start;
        if count<=2{
            for &v in &row[start..i]{emit(&[1,v]);}
        }else{
            emit(&[0,count as u8]);emit(&row[start..i]);if count&1!=0{emit(&[0]);}
        }
    }
    emit(&[0,0]);
}

fn try_indexed_encode(s:VideoShape,l:&Layout,pixels:&[u8])->Result<Option<Vec<u8>>>{
    use std::collections::HashMap;
    // The palette order is deterministic first occurrence, independent of
    // randomized hash iteration; no quantizer or approximated colors.
    let mut map=HashMap::<[u8;3],u8>::new();
    map.try_reserve(256).map_err(|_|limit("BMP palette map allocation"))?;
    let mut palette=[[0u8;4];256];let mut entries=0usize;
    for triplet in pixels.chunks_exact(3){
        let key=[triplet[0],triplet[1],triplet[2]];
        if !map.contains_key(&key){
            if entries==256{return Ok(None);}
            map.insert(key,entries as u8);palette[entries]=[key[0],key[1],key[2],0];entries+=1;
        }
    }
    let bits=if entries<=2{1usize}else if entries<=16{4}else{8};
    let width=s.width as usize;let height=s.height as usize;
    let offset=HEADER+entries*4;
    let stride=(width*bits).div_ceil(32)*4;
    let raw_len=stride*height;
    // Even if raw indexed would not win, a dense RLE8 representation can.
    let mut indices=Vec::new();indices.try_reserve_exact(width*height).map_err(|_|limit("BMP palette indices allocation"))?;
    for p in pixels.chunks_exact(3){indices.push(map[&[p[0],p[1],p[2]]]);}
    let mut rle_len=2;
    for row in indices.chunks_exact(width){visit_bmp_rle8(row,|p|rle_len+=p.len());if rle_len>=raw_len{break;}}
    let compress=rle_len<raw_len;
    let bits=if compress{8}else{bits};
    let image=if compress{rle_len}else{raw_len};
    let file=offset+image;
    // Strictly smaller than lossless 24-bit, ties preserve existing encoding.
    if file>=l.file{return Ok(None);}
    let mut out=zeroed(file)?;
    out[..2].copy_from_slice(b"BM");out[2..6].copy_from_slice(&(file as u32).to_le_bytes());
    out[10..14].copy_from_slice(&(offset as u32).to_le_bytes());out[14..18].copy_from_slice(&40u32.to_le_bytes());
    out[18..22].copy_from_slice(&s.width.to_le_bytes());out[22..26].copy_from_slice(&s.height.to_le_bytes());
    out[26..28].copy_from_slice(&1u16.to_le_bytes());out[28..30].copy_from_slice(&(bits as u16).to_le_bytes());
    out[30..34].copy_from_slice(&u32::from(compress).to_le_bytes());out[34..38].copy_from_slice(&(image as u32).to_le_bytes());
    out[46..50].copy_from_slice(&(entries as u32).to_le_bytes());
    for (p,dst) in palette[..entries].iter().zip(out[HEADER..offset].chunks_exact_mut(4)){dst.copy_from_slice(p);}
    if compress{
        let mut pos=offset;
        for row in indices.chunks_exact(width).rev(){visit_bmp_rle8(row,|b|{out[pos..pos+b.len()].copy_from_slice(b);pos+=b.len();});}
        out[pos..pos+2].copy_from_slice(&[0,1]);
    }else{
        for (row,dst) in indices.chunks_exact(width).rev().zip(out[offset..].chunks_exact_mut(stride)){
            for (x,&v) in row.iter().enumerate(){dst[x*bits/8]|=v<<(8-bits-x*bits%8);}
        }
    }
    Ok(Some(out))
}

/// Explicit adaptive indexed encoder; never quantizes, falls back to
/// canonical 24-bit if indexing cannot be smaller or >256 colors exist.
pub fn encode_indexed(shape:VideoShape,pixels:&[u8])->Result<Vec<u8>>{
    if shape.format!=PixelId::Bgr24{return Err(unsupported("BMP indexed encoder requires Bgr24"));}
    let l=layout(shape)?;
    if pixels.len()!=l.pixels{return Err(bad("BMP packed frame size mismatch"));}
    if let Some(indexed)=try_indexed_encode(shape,&l,pixels)?{return Ok(indexed);}
    encode(shape,pixels)
}

pub fn encode(shape: VideoShape, pixels: &[u8]) -> Result<Vec<u8>> {
    let l = layout(shape)?;
    if pixels.len() != l.pixels { return Err(bad("BMP packed frame size mismatch")); }

    let mut out = zeroed(l.file)?;
    out[..2].copy_from_slice(b"BM");
    out[2..6].copy_from_slice(&(l.file as u32).to_le_bytes());
    out[10..14].copy_from_slice(&(l.offset as u32).to_le_bytes());
    out[14..18].copy_from_slice(&40u32.to_le_bytes());
    out[18..22].copy_from_slice(&shape.width.to_le_bytes());
    out[22..26].copy_from_slice(&shape.height.to_le_bytes());
    out[26..28].copy_from_slice(&1u16.to_le_bytes());
    out[28..30].copy_from_slice(&l.bits.to_le_bytes());
    out[34..38].copy_from_slice(&(l.image as u32).to_le_bytes());
    if l.bits==8 {
        for (i,p) in out[HEADER..l.offset].chunks_exact_mut(4).enumerate(){let v=i as u8;p.copy_from_slice(&[v,v,v,0]);}
    }
    for (src, dst) in pixels.chunks_exact(l.row).rev().zip(out[l.offset..].chunks_exact_mut(l.stride)) {
        dst[..l.row].copy_from_slice(src);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn shape(w:u32,h:u32)->VideoShape { VideoShape { width:w, height:h, format:PixelId::Bgr24 } }

    // Independently laid-out 1x2 BMP, bottom-up, biSizeImage=0 (legal for BI_RGB).
    const F: [u8;62] = [
        0x42,0x4d,62,0,0,0,0,0,0,0,54,0,0,0,40,0,0,0,
        1,0,0,0,2,0,0,0,1,0,24,0,0,0,0,0,0,0,0,0,
        0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,
        1,2,3,0xba, 9,8,7,0xdc,
    ];
    fn indexed_fixture(bits:u16,compression:u32,width:u32,height:i32,palette:&[[u8;4]],raster:&[u8])->Vec<u8>{
        let offset=54+palette.len()*4;let mut f=vec![0;54];f[..2].copy_from_slice(b"BM");
        f[2..6].copy_from_slice(&((offset+raster.len()) as u32).to_le_bytes());
        f[10..14].copy_from_slice(&(offset as u32).to_le_bytes());f[14..18].copy_from_slice(&40u32.to_le_bytes());
        f[18..22].copy_from_slice(&width.to_le_bytes());f[22..26].copy_from_slice(&height.to_le_bytes());
        f[26..28].copy_from_slice(&1u16.to_le_bytes());f[28..30].copy_from_slice(&bits.to_le_bytes());
        f[30..34].copy_from_slice(&compression.to_le_bytes());f[34..38].copy_from_slice(&(raster.len() as u32).to_le_bytes());
        f[46..50].copy_from_slice(&(palette.len() as u32).to_le_bytes());
        for v in palette{f.extend_from_slice(v);}f.extend_from_slice(raster);f
    }
    #[test]
    fn adaptive_indexed_encode_exact_no_quantization(){
      for (w,h,colors,expected_bits,compression) in [(129,3,2,1,0),(129,3,9,4,0),(129,3,40,8,0),(129,3,1,8,1),(257,2,257,24,0)]{
        let s=shape(w,h);
        let raw:Vec<u8>=(0..w*h).flat_map(|i|{let v=i%colors;[(v%256)as u8,(v/256)as u8,(v*13%256)as u8]}).collect();
        let b=encode_indexed(s,&raw).unwrap();assert_eq!(u16le(&b,28),expected_bits);assert_eq!(u32le(&b,30),compression);
        assert_eq!(decode(&b,s).unwrap(),raw);assert_eq!(encode_indexed(s,&raw).unwrap(),b);assert_eq!(u16le(&encode(s,&raw).unwrap(),28),24);
      }
    }
    #[test]
    fn indexed_exact_palette_and_dense_rle(){
        let pal=[[1,2,3,0],[4,5,6,0]];
        let expected=[4,5,6,1,2,3,4,5,6];
        for (bits,raster) in [(1,[0xa0,0,0,0]),(4,[0x10,0x10,0,0]),(8,[1,0,1,0])]{let f=indexed_fixture(bits,0,3,-1,&pal,&raster);assert_eq!(decode(&f,shape(3,1)).unwrap(),expected);}
        let f=indexed_fixture(8,1,3,1,&pal,&[0,3,1,0,1,0,0,1]);assert_eq!(decode(&f,shape(3,1)).unwrap(),expected);
        for bad in [&[0,3,1,0,2,0,0,1][..],&[4,0,0,1],&[2,0,0,1],&[0,2,1,1,0,1],&[3,1,0,1,0]]{
            let f=indexed_fixture(8,1,3,1,&pal,bad);assert!(decode(&f,shape(3,1)).is_err());
        }
    }
    #[test]
    fn grayscale_exact_identity_table_and_both_origins(){
      let s=VideoShape{width:3,height:2,format:PixelId::Gray8};let raw=[0,255,1,128,64,127];
      let mut wire=encode(s,&raw).unwrap();
      assert_eq!(decode(&wire,s).unwrap(),raw);
      wire[22..26].copy_from_slice(&(-2i32).to_le_bytes());
      wire[1078..1082].copy_from_slice(&[0,255,1,0]);
      wire[1082..1086].copy_from_slice(&[128,64,127,0]);
      assert_eq!(decode(&wire,s).unwrap(),raw);
      wire[46..50].copy_from_slice(&256u32.to_le_bytes());assert_eq!(decode(&wire,s).unwrap(),raw);
      wire[54+4]^=1;assert!(decode(&wire,s).is_err());
    }
    #[test]
    fn exact_bottom_up_input_and_canonical_encoding() {
        let s=shape(1,2);
        let pixels=[9,8,7,1,2,3];
        assert_eq!(decode(&F,s).unwrap(),pixels);
        let mut canonical=F;
        canonical[34]=8;
        canonical[57]=0;
        canonical[61]=0;
        assert_eq!(encode(s,&pixels).unwrap(),canonical);
    }
    #[test]
    fn top_down_reorders_once_and_extreme_height_never_overflows() {
        let mut top=F;
        top[22..26].copy_from_slice(&(-2i32).to_le_bytes());
        assert_eq!(decode(&top,shape(1,2)).unwrap(),[1,2,3,9,8,7]);
        top[22..26].copy_from_slice(&i32::MIN.to_le_bytes());
        assert!(decode(&top,shape(1,2)).is_err());
    }
    #[test]
    fn all_four_padding_widths_preserve_channels_and_rows() {
        for w in 1..=4 {
            let s=shape(w,3);
            let pixels=(0..w*3*3).map(|v|v as u8).collect::<Vec<_>>();
            let coded=encode(s,&pixels).unwrap();
            let row=w as usize*3; let stride=(row+3)&!3;
            assert_eq!(coded.len(),54+3*stride);
            for (y,r) in coded[54..].chunks_exact(stride).enumerate() {
                assert_eq!(&r[..row],&pixels[(2-y)*row..(3-y)*row]);
                assert!(r[row..].iter().all(|&b|b==0));
            }
            assert_eq!(decode(&coded,s).unwrap(),pixels);
        }
    }
    #[test]
    fn unsupported_headers_metadata_and_reserved_fields_are_never_ignored() {
        for (off,val) in [(0,0),(2,0),(6,3),(8,1),(10,53),(10,55),(10,63),(14,108),
                          (18,0),(22,0),(26,2),(28,32),(30,1),(34,6),
                          (38,1),(42,1),(46,1),(50,1)] {
            let mut f=F; f[off]=val;
            assert!(decode(&f,shape(1,2)).is_err(),"field {off}");
        }
        let mut f=F; f[18..22].copy_from_slice(&(-1i32).to_le_bytes());
        assert!(decode(&f,shape(1,2)).is_err());
        assert!(decode(&F,shape(2,1)).is_err());
    }
    #[test]
    fn all_extents_and_declared_shape_are_checked_before_allocating() {
        for n in 0..F.len() { assert!(decode(&F[..n],shape(1,2)).is_err()); }
        for n in [61,63] {
            let mut f=F.to_vec(); f.resize(n,0); f[2..6].copy_from_slice(&(n as u32).to_le_bytes());
            assert!(decode(&f,shape(1,2)).is_err());
        }
        for s in [shape(0,1),shape(1,4097),shape(4096,4096),
                  VideoShape{format:PixelId::Rgba8,..shape(1,2)}] {
            assert!(decode(&F,s).is_err()); assert!(encode(s,&[]).is_err());
        }
        for p in [&[0;5][..], &[0;7][..]] { assert!(encode(shape(1,2),p).is_err()); }
    }
}
