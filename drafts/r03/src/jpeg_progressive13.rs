//! Wave13: SOF2 grayscale, 8-bit Huffman DCT with complete successive approximation.
//! Existing SOF0 path is unchanged. No EXIF/ICC, arithmetic coding or restart intervals.
use crate::{video::VideoShape, MAX_CODED_VIDEO_BYTES};
use fm_core::{layout::PixelId, ErrorKind, MediaError, Result};

fn bad() -> MediaError {MediaError::new(ErrorKind::InvalidData,"invalid progressive JPEG structure")}
fn unsupported() -> MediaError {MediaError::new(ErrorKind::Unsupported,"unsupported progressive JPEG profile")}
fn limit() -> MediaError {MediaError::new(ErrorKind::ResourceLimit,"progressive JPEG work budget")}
fn take<'a>(s:&mut &'a [u8], n:usize)->Result<&'a [u8]>{
    let (a,b)=s.split_at_checked(n).ok_or_else(bad)?; *s=b; Ok(a)
}
fn marker(s:&mut &[u8])->Result<u8>{
    if take(s,1)? != [255] {return Err(bad());}
    loop {let m=take(s,1)?[0]; if m!=255{return Ok(m);}}
}
fn segment<'a>(s:&mut &'a [u8])->Result<&'a [u8]>{
    let p=take(s,2)?; let len=usize::from(u16::from_be_bytes([p[0],p[1]]));
    take(s,len.checked_sub(2).ok_or_else(bad)?)
}
fn entropy(s:&mut &[u8])->Result<()> {
    let before=s.len();
    loop {
        let i=s.iter().position(|&b|b==255).ok_or_else(bad)?;
        *s=&s[i..];
        if s.get(1)==Some(&0){*s=&s[2..];continue;}
        if s.len()==before{return Err(bad());}
        return Ok(());
    }
}
pub fn decode_or_baseline(input:&[u8], shape:VideoShape)->Result<Vec<u8>>{
    if input.len()>MAX_CODED_VIDEO_BYTES{return Err(limit());}
    let mut s=input;
    if take(&mut s,2)? != [255,216] {return Err(bad());}
    let mut prefix_count=0;
    loop {
        prefix_count+=1;if prefix_count>256{return Err(limit());}
        match marker(&mut s)?{
            0xc2=>break,
            0xc0=>return crate::jpeg_decode::decode(input,shape),
            0xc4|0xdb|0xdd|0xe0..=0xef|0xfe=>{segment(&mut s)?;}
            _=>return Err(unsupported()),
        }
    }
    let extent=shape.bytes()?;
    if shape.format!=PixelId::Gray8{return Err(unsupported());}
    // Bounds coefficient storage (~2 bytes/pixel), padded blocks, scan work and output.
    // 0.3.2 uses a native MPSC worker above 128×128 even with Rayon disabled.
    // Stay below that threshold to honor the single-thread provider contract.
    if extent>128*128{return Err(limit());}
    s=&input[2..];
    let mut frame=false;let mut scan=0;let mut coeff=[255u8;64];let mut component=0;
    let mut qmask=0u8;let mut qsel=0;let mut hmask=0u8;let mut jfif=false;let mut markers=0;
    loop{
        markers+=1;if markers>256{return Err(limit());}
        match marker(&mut s)?{
            0xd9=>{if !frame||!s.is_empty()||coeff!=[0;64]{return Err(bad());}break;}
            0xc2=>{
                let p=segment(&mut s)?;
                if frame || p.len()!=9 || p[0]!=8 || p[5]!=1 || p[7]!=0x11 || p[8]>3{return Err(unsupported());}
                if u32::from(u16::from_be_bytes([p[1],p[2]]))!=shape.height ||
                   u32::from(u16::from_be_bytes([p[3],p[4]]))!=shape.width{return Err(bad());}
                frame=true;component=p[6];qsel=p[8];
            }
            0xdb=>{
                let mut p=segment(&mut s)?;if p.is_empty(){return Err(bad());}
                while !p.is_empty(){
                    let spec=take(&mut p,1)?[0];if spec>3{return Err(unsupported());}
                    let bit=1<<spec;
                    if qmask&bit!=0||take(&mut p,64)?.contains(&0){return Err(bad());}
                    qmask|=bit;
                }
            }
            0xc4=>{
                let mut p=segment(&mut s)?;if p.is_empty(){return Err(bad());}
                while !p.is_empty(){
                    let spec=take(&mut p,1)?[0];let table=spec&15;let class=spec>>4;
                    if table>3||class>1{return Err(bad());}
                    let counts=take(&mut p,16)?;
                    let mut slots=1i32; let mut total=0usize;
                    for &n in counts {slots=slots*2-i32::from(n);if slots<=0{return Err(bad());}total+=usize::from(n);}
                    if total==0||total>256{return Err(bad());}
                    let symbols=take(&mut p,total)?;let mut seen=[false;256];
                    for &sym in symbols{
                        if seen[sym as usize]||(class==0&&sym>11)||(class==1&&(sym&15)>10){return Err(bad());}
                        seen[sym as usize]=true;
                    }
                    hmask|=1<<(class*4+table);
                }
            }
            0xe0=>{
                let p=segment(&mut s)?;
                if jfif||frame||p.len()!=14||!p.starts_with(b"JFIF\0")||p[5]!=1||p[6]>2||p[7]!=0||p[8..10]!=p[10..12]||p[8..10]==[0,0]||p[12..]!=[0,0]{return Err(unsupported());}
                jfif=true;
            }
            0xda=>{
                scan+=1;if scan>32{return Err(limit());}
                let p=segment(&mut s)?;
                if !frame||qmask&(1<<qsel)==0||p.len()!=6||p[0]!=1||p[1]!=component||p[2]&0xcc!=0{return Err(bad());}
                let (lo,hi)=(p[3] as usize,p[4] as usize);
                let (ah,al)=(p[5]>>4,p[5]&15);
                if lo>hi||hi>63||(lo==0&&hi!=0)||al>13||ah>13||(ah!=0&&ah!=al+1)||(lo>0&&coeff[0]==255){return Err(bad());}
                if lo==0 {
                    if p[2]&15!=0||(ah==0&&hmask&(1<<(p[2]>>4))==0){return Err(bad());}
                } else if p[2]>>4!=0||hmask&(1<<(4+(p[2]&15)))==0{return Err(bad());}
                for c in &mut coeff[lo..=hi]{
                    if *c!=if ah==0{255}else{ah}{return Err(bad());}*c=al;
                }
                entropy(&mut s)?;
            }
            _=>return Err(unsupported()),
        }
    }
    let mut d=jpeg_decoder::Decoder::new(input);
    d.set_max_decoding_buffer_size(extent);
    let bytes=d.decode().map_err(|_|bad())?;
    if bytes.len()!=extent || d.info().map(|i|i.pixel_format)!=Some(jpeg_decoder::PixelFormat::L8){return Err(bad());}
    Ok(bytes)
}
#[cfg(test)]
mod tests {
    use super::*;
    const JPG:&[u8]=include_bytes!("../tests/fixtures/jpeg13/gray17x19.jpg");
    fn shape()->VideoShape{VideoShape{width:17,height:19,format:PixelId::Gray8}}
    #[test]fn real_six_scan_odd(){assert_eq!(decode_or_baseline(JPG,shape()).unwrap().len(),323);}
    #[test]fn geometry_and_full_precision_required(){
        assert!(decode_or_baseline(JPG,VideoShape{height:20,..shape()}).is_err());
        assert!(decode_or_baseline(JPG,VideoShape{width:129,height:129,..shape()}).is_err());
        let pos=JPG.windows(2).rposition(|p|p==[255,218]).unwrap();
        let mut partial=JPG[..pos].to_vec();partial.extend([255,217]);
        assert!(decode_or_baseline(&partial,shape()).is_err());
    }
    #[test]fn trailing_and_color_rejected(){
        let mut v=JPG.to_vec();v.push(0);assert!(decode_or_baseline(&v,shape()).is_err());
        assert!(decode_or_baseline(JPG,VideoShape{format:PixelId::Yuv420p8,..shape()}).is_err());
    }
}
