//! Single-image Alias/Wavefront PIX. Zero origin, row-local byte-counted
//! runs, no palette or implicit color conversions. Gray8 and BGR24.
use crate::video::VideoShape;
use fm_core::layout::PixelId;
use fm_core::{ErrorKind, MediaError, Result};

fn bad() -> MediaError { MediaError::new(ErrorKind::InvalidData, "invalid Alias PIX raster") }
fn limit() -> MediaError { MediaError::new(ErrorKind::ResourceLimit, "Alias PIX buffer limit") }
fn layout(s: VideoShape) -> Result<(usize, usize)> {
    let c = match s.format {
        PixelId::Gray8 => 1,
        PixelId::Bgr24 => 3,
        _ => return Err(MediaError::new(ErrorKind::Unsupported, "Alias PIX needs Gray8 or Bgr24")),
    };
    Ok((s.bytes()?, c))
}
pub fn supported(s: VideoShape) -> bool { layout(s).is_ok() }

pub fn decode(input: &[u8], s: VideoShape) -> Result<Vec<u8>> {
    let (n,c) = layout(s)?;
    if input.len() > crate::MAX_CODED_VIDEO_BYTES {return Err(limit());}
    let hdr = input.get(..10).ok_or_else(bad)?;
    if hdr[..2] != (s.width as u16).to_be_bytes() || hdr[2..4] != (s.height as u16).to_be_bytes()
        || hdr[4..8] != [0;4] || hdr[8..10] != ((8*c) as u16).to_be_bytes() {return Err(bad());}
    let width = s.width as usize;
    let mut rows = 0;
    let mut x = 0;
    let runs = input[10..].chunks_exact(c+1);
    if !runs.remainder().is_empty(){return Err(bad());}
    // Validate the complete packet before allocating its expanded output.
    for run in runs.clone() {
        let count = usize::from(run[0]);
        if rows == s.height || count == 0 || count > width-x {return Err(bad());}
        x += count;
        if x == width {x=0;rows+=1;}
    }
    if rows != s.height || x != 0 {return Err(bad());}
    let mut out=Vec::new();out.try_reserve_exact(n).map_err(|_|limit())?;
    for run in runs { for _ in 0..run[0] {out.extend_from_slice(&run[1..]);} }
    Ok(out)
}

pub fn encode(s: VideoShape, pixels: &[u8]) -> Result<Vec<u8>> {
    let (n,c) = layout(s)?;
    if pixels.len()!=n {return Err(bad());}
    let width=s.width as usize;
    let walk=|visit: &mut dyn FnMut(u8,&[u8])| {
        for row in pixels.chunks_exact(width*c) {
            let mut x=0;
            while x<width {
                let pixel=&row[x*c..(x+1)*c];
                let mut end=x+1;
                while end<width && end-x<255 && &row[end*c..(end+1)*c]==pixel {end+=1;}
                visit((end-x) as u8,pixel);
                x=end;
            }
        }
    };
    let mut size=10;
    walk(&mut |_,_|size+=c+1);
    if size>crate::MAX_CODED_VIDEO_BYTES {return Err(limit());}
    let mut out=Vec::new();out.try_reserve_exact(size).map_err(|_|limit())?;
    out.extend_from_slice(&(s.width as u16).to_be_bytes());out.extend_from_slice(&(s.height as u16).to_be_bytes());
    out.extend_from_slice(&[0;4]);out.extend_from_slice(&((c*8) as u16).to_be_bytes());
    walk(&mut |count,pixel| {out.push(count);out.extend_from_slice(pixel);});
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn s(w:u32,h:u32,format:PixelId)->VideoShape { VideoShape{width:w,height:h,format} }
    #[test] fn split_at_255_and_row_edges() {
        let shape=s(256,2,PixelId::Gray8);
        let mut wire=vec![1,0,0,2,0,0,0,0,0,8];wire.extend([255,37,1,37,255,37,1,37]);
        assert_eq!(encode(shape,&[37;512]).unwrap(),wire);
        assert_eq!(decode(&wire,shape).unwrap(),[37;512]);
    }
    #[test] fn strict_packet_boundary_and_scope() {
        let shape=s(2,1,PixelId::Bgr24);
        let wire=encode(shape,&[3,2,1,3,2,1]).unwrap();assert_eq!(&wire[10..],&[2,3,2,1]);
        for i in 0..wire.len(){assert!(decode(&wire[..i],shape).is_err());}
        for (off,v) in [(1,3),(3,2),(4,1),(6,2),(9,8),(10,0),(10,1),(10,3)] {
            let mut b=wire.clone();b[off]=v;assert!(decode(&b,shape).is_err());
        }
        let mut b=wire.clone();b.extend([1,0,0,0]);assert!(decode(&b,shape).is_err());
        assert!(!supported(s(1,1,PixelId::Rgb24)));assert!(encode(shape,&[1,2,3]).is_err());
    }
}
