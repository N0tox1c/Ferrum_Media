//! Three exact packet profiles, not generic rawvideo tag aliases.
//!
//! v210 follows Apple's TN2162: little-endian 3x10-bit words on 128-byte
//! scanline boundaries. Only even widths, heights >=4 and 10-bit component codes 4..1019
//! are admitted. Reserved codes are rejected, not clipped. Padding must be
//! zero and non-standard strides are not autodetected.
//!
//! libquicktime yuv4 uses 2x2 luma blocks with signed 8-bit chroma. The
//! supported shape is even in both directions. No matrix/range conversion.
//! bitpacked uses RFC4175 Cb,Y0,Cr,Y1 10-bit groups, five bytes per pair, even width, no row padding.
use crate::video::VideoShape;
use fm_core::layout::PixelId;
use fm_core::{ErrorKind, MediaError, Result};

fn bad(s: &'static str) -> MediaError { MediaError::new(ErrorKind::InvalidData, s) }
fn unsupported(s: &'static str) -> MediaError { MediaError::new(ErrorKind::Unsupported, s) }
fn limit(s: &'static str) -> MediaError { MediaError::new(ErrorKind::ResourceLimit, s) }
fn zeroed(n: usize) -> Result<Vec<u8>> {
    let mut v = Vec::new();
    v.try_reserve_exact(n).map_err(|_| limit("packed video allocation"))?;
    v.resize(n, 0);
    Ok(v)
}

#[derive(Clone,Copy,PartialEq,Eq)]
enum Kind { V210, Yuv4, Bitpacked }
struct Layout { kind: Kind, w: usize, h: usize, row: usize, raw: usize, coded: usize }
impl Layout {
    fn new(codec: &str, s: VideoShape) -> Result<Self> {
        let raw = s.bytes()?; // dimensions 1..4096, tight payload <= 16 MiB
        let (w,h) = (s.width as usize,s.height as usize);
        let (kind,row,coded) = match (codec,s.format) {
            ("v210",PixelId::Yuv422p10Le) if w % 2 == 0 && h >= 4 => {
                let row = w.div_ceil(48) * 128;
                (Kind::V210,row,row*h)
            }
            ("yuv4",PixelId::Yuv420p8) if w % 2 == 0 && h % 2 == 0 =>
                (Kind::Yuv4,0,raw),
            ("bitpacked",PixelId::Yuv422p10Le) if w%2==0 => (Kind::Bitpacked,0,w*h/2*5),
            _ => return Err(unsupported("unsupported packed video format or alignment"))
        };
        if coded > crate::MAX_CODED_VIDEO_BYTES { return Err(limit("packed video output limit")); }
        Ok(Self { kind,w,h,row,raw,coded })
    }
}
pub fn supports(codec: &str, s: VideoShape) -> bool { Layout::new(codec,s).is_ok() }

/// Map the 4 component lanes per pair (Cb,Y0,Cr,Y1) to planar samples.
fn sample_index(l: &Layout, y: usize, lane: usize) -> usize {
    let pair = lane / 4;
    let n = l.w*l.h;
    match lane % 4 {
        0 => n + y*(l.w/2) + pair,
        2 => n + n/2 + y*(l.w/2) + pair,
        k => y*l.w + 2*pair + k/2,
    }
}

pub fn encode(codec: &str, shape: VideoShape, src: &[u8]) -> Result<Vec<u8>> {
    let l = Layout::new(codec,shape)?;
    if src.len()!=l.raw { return Err(bad("packed video raw extent")); }
    let mut dst = zeroed(l.coded)?;
    match l.kind {
        Kind::V210 => for (y,row) in dst.chunks_exact_mut(l.row).enumerate() {
            for lane in 0..2*l.w {
                let i = 2*sample_index(&l,y,lane);
                let sample = u16::from_le_bytes([src[i],src[i+1]]);
                if !(4..=1019).contains(&sample) { return Err(bad("v210 reserved/out-of-range component")); }
                let at=4*(lane/3);
                let word=u32::from_le_bytes([row[at],row[at+1],row[at+2],row[at+3]])
                    | (u32::from(sample) << (10*(lane%3)));
                row[at..at+4].copy_from_slice(&word.to_le_bytes());
            }
        },
        Kind::Bitpacked => {
            for y in 0..l.h {for pair in 0..l.w/2 {
                let mut word=0u64;
                for lane in 0..4 {
                    let i=2*sample_index(&l,y,4*pair+lane);
                    let sample=u16::from_le_bytes([src[i],src[i+1]]);
                    if sample>1023{return Err(bad("bitpacked sample exceeds 10 bits"))}
                    word=(word<<10)|u64::from(sample);
                }
                let offset=(y*l.w/2+pair)*5;
                dst[offset..offset+5].copy_from_slice(&word.to_be_bytes()[3..]);
            }}
        },
        Kind::Yuv4 => {
            let n=l.w*l.h; let chroma=n/4;
            for (p,block) in dst.chunks_exact_mut(6).enumerate() {
                let at=(p/(l.w/2))*2*l.w + (p%(l.w/2))*2;
                block.copy_from_slice(&[src[n+p]^128,src[n+chroma+p]^128,
                    src[at],src[at+1],src[at+l.w],src[at+l.w+1]]);
            }
        }
    }
    Ok(dst)
}

pub fn decode(codec: &str, src: &[u8], shape: VideoShape) -> Result<Vec<u8>> {
    let l=Layout::new(codec,shape)?;
    if src.len()!=l.coded { return Err(bad("packed video packet extent")); }
    let mut dst=zeroed(l.raw)?;
    match l.kind {
        Kind::V210 => for (y,row) in src.chunks_exact(l.row).enumerate() {
            for (word,bytes) in row.chunks_exact(4).enumerate() {
                let v=u32::from_le_bytes([bytes[0],bytes[1],bytes[2],bytes[3]]);
                if v>>30!=0 { return Err(bad("v210 nonzero reserved word bits")); }
                for k in 0..3 {
                    let lane=3*word+k; let sample=((v>>(10*k))&1023) as u16;
                    if lane>=2*l.w {
                        if sample!=0 { return Err(bad("v210 nonzero row padding")); }
                    } else {
                        if !(4..=1019).contains(&sample) { return Err(bad("v210 reserved component")); }
                        let i=2*sample_index(&l,y,lane);
                        dst[i..i+2].copy_from_slice(&sample.to_le_bytes());
                    }
                }
            }
        },
        Kind::Bitpacked => {
            for y in 0..l.h {for pair in 0..l.w/2 {
                let offset=(y*l.w/2+pair)*5;
                let b=&src[offset..offset+5];
                let word=u64::from_be_bytes([0,0,0,b[0],b[1],b[2],b[3],b[4]]);
                for lane in 0..4 {
                    let val=((word>>(30-10*lane))&1023) as u16;
                    let i=2*sample_index(&l,y,4*pair+lane);
                    dst[i..i+2].copy_from_slice(&val.to_le_bytes());
                }
            }}
        },
        Kind::Yuv4 => {
            let n=l.w*l.h; let chroma=n/4;
            for (p,block) in src.chunks_exact(6).enumerate() {
                let at=(p/(l.w/2))*2*l.w+(p%(l.w/2))*2;
                dst[n+p]=block[0]^128;dst[n+chroma+p]=block[1]^128;
                dst[at..at+2].copy_from_slice(&block[2..4]);
                dst[at+l.w..at+l.w+2].copy_from_slice(&block[4..6]);
            }
        }
    }
    Ok(dst)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn s(w:u32,h:u32,fmt:PixelId)->VideoShape { VideoShape{width:w,height:h,format:fmt} }
    #[test] fn bitpacked_exact_geometry_and_extent() {
        let shape=s(2,1,PixelId::Yuv422p10Le);
        let raw:Vec<u8>=[10u16,20,30,40].iter().flat_map(|x|x.to_le_bytes()).collect();
        let wire=[0x07,0x80,0xa0,0xa0,0x14];
        assert_eq!(encode("bitpacked",shape,&raw).unwrap(),wire);
        assert_eq!(decode("bitpacked",&wire,shape).unwrap(),raw);
        assert!(decode("bitpacked",&wire[..4],shape).is_err());
        assert!(!supports("bitpacked",s(3,1,PixelId::Yuv422p10Le)));
        let mut bad=raw.clone();bad[1]=4;
        assert!(encode("bitpacked",shape,&bad).is_err());
    }
    #[test] fn v210_component_order_and_reset_at_each_row() {
        let shape=s(4,4,PixelId::Yuv422p10Le);
        let samples=[4u16,15,209,1019,98,105,6,270,4,15,209,1019,98,105,6,270,555,44,906,170,555,44,906,170,690,842,12,22,690,842,12,22];
        let raw:Vec<u8>=samples.iter().flat_map(|x|x.to_le_bytes()).collect();
        let out=encode("v210",shape,&raw).unwrap();
        assert_eq!(out.len(),512);
        let mut wanted=vec![0u8;512];
        for (start,lanes) in [(0,[555u32,4,690,15,44,209,842,1019,0]),(128,[906,98,12,105,170,6,22,270,0])] {
            for (at,g) in lanes.chunks_exact(3).enumerate() {
                let off=start+4*at;
                wanted[off..off+4].copy_from_slice(&(g[0]|(g[1]<<10)|(g[2]<<20)).to_le_bytes());
            }
        }
        wanted.copy_within(0..256,256);
        assert_eq!(out,wanted);assert_eq!(decode("v210",&wanted,shape).unwrap(),raw);
    }
    #[test] fn v210_strict_range_padding_extent_and_48_pixel_alignment() {
        for w in [2,6,46,48,50,94,96,98] {
            let shape=s(w,5,PixelId::Yuv422p10Le);
            let mut raw=vec![0;shape.bytes().unwrap()];
            for (i,p) in raw.chunks_exact_mut(2).enumerate(){p.copy_from_slice(&(4+(i%1016) as u16).to_le_bytes());}
            let valid=encode("v210",shape,&raw).unwrap();
            assert_eq!(valid.len(),(w as usize).div_ceil(48)*128*5);
            assert_eq!(decode("v210",&valid,shape).unwrap(),raw);
            assert!(decode("v210",&valid[1..],shape).is_err());
            let mut padded=valid.clone();padded.push(0);assert!(decode("v210",&padded,shape).is_err());
            let mut hi=valid.clone();hi[3]|=0x40;assert!(decode("v210",&hi,shape).is_err());
            if w%48!=0 {
                let mut tail=valid.clone();let slot=2*w as usize;let bit=10*(slot%3);tail[(slot/3)*4+bit/8]|=1<<(bit%8);
                assert!(decode("v210",&tail,shape).is_err());
            }
            let mut reserved=valid.clone();reserved[0]=0;reserved[1]&=!3;assert!(decode("v210",&reserved,shape).is_err());
            for v in [0u16,3,1020,1023,1024,65535] {
                raw[..2].copy_from_slice(&v.to_le_bytes());assert!(encode("v210",shape,&raw).is_err());
            }
        }
    }
    #[test] fn yuv4_four_quadrants_and_signed_chroma() {
        let shape=s(4,4,PixelId::Yuv420p8);
        let raw:Vec<u8>=(0..16).chain([0,127,128,255,255,128,127,0]).collect();
        let packet=[128,127,0,1,4,5,255,0,2,3,6,7,0,255,8,9,12,13,127,128,10,11,14,15];
        assert_eq!(encode("yuv4",shape,&raw).unwrap(),packet);
        assert_eq!(decode("yuv4",&packet,shape).unwrap(),raw);
        assert!(encode("yuv4",shape,&raw[1..]).is_err());assert!(decode("yuv4",&packet[1..],shape).is_err());
    }
    #[test] fn shapes_fail_closed() {
        assert!(!supports("v210",s(3,4,PixelId::Yuv422p10Le)));
        assert!(!supports("v210",s(2,3,PixelId::Yuv422p10Le)));
        assert!(!supports("v210",s(2,2,PixelId::Yuv422p10Be)));
        assert!(!supports("yuv4",s(2,3,PixelId::Yuv420p8)));
        assert!(!supports("yuv4",s(4096,4096,PixelId::Yuv420p8)));
        assert!(!supports("v210",s(4097,4096,PixelId::Yuv422p10Le)));
        assert!(!supports("other",s(4,2,PixelId::Yuv420p8)));
    }
}
