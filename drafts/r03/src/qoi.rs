//! Native QOI image payload (sRGB with linear alpha). No channel conversion,
//! colorspace conversion, concatenation, stride inference or hidden trailing
//! bytes. Integers in the header are big-endian; color deltas wrap modulo 256.
use crate::video::VideoShape;
use fm_core::layout::PixelId;
use fm_core::{ErrorKind, MediaError, Result};

type Pixel = [u8; 4];
const START: Pixel = [0, 0, 0, 255];
const END: [u8; 8] = [0, 0, 0, 0, 0, 0, 0, 1];
const HEADER: usize = 14;

fn invalid(m: &'static str) -> MediaError { MediaError::new(ErrorKind::InvalidData, m) }
fn unsupported(m: &'static str) -> MediaError { MediaError::new(ErrorKind::Unsupported, m) }
fn limit(m: &'static str) -> MediaError { MediaError::new(ErrorKind::ResourceLimit, m) }

fn channels(shape: VideoShape) -> Result<usize> {
    match shape.format {
        PixelId::Rgb24 => Ok(3),
        PixelId::Rgba8 => Ok(4),
        _ => Err(unsupported("QOI requires exact RGB24 or RGBA8")),
    }
}

fn slot([r, g, b, a]: Pixel) -> usize {
    (3 * usize::from(r) + 5 * usize::from(g) + 7 * usize::from(b) + 11 * usize::from(a)) & 63
}

fn next(input: &mut std::slice::Iter<'_, u8>) -> Result<u8> {
    input.next().copied().ok_or_else(|| invalid("truncated QOI opcode"))
}

/// Parse each opcode once per group, including runs. Tracking the number of
/// pixels separately from the input cursor prevents a short packet from
/// borrowing opcode data from the end marker or a run spilling past the image.
fn walk(body: &[u8], count: usize, ch: usize, mut emit: impl FnMut(Pixel, usize)) -> Result<()> {
    let mut table = [[0; 4]; 64];
    let mut p = START;
    let mut left = count;
    let mut it = body.iter();
    let mut prev_index = None;
    while left != 0 {
        let op = next(&mut it)?;
        // The QOI specification requires a valid encoder to use RUN rather
        // than repeat the same INDEX in two immediately adjacent opcodes.
        if prev_index == Some(op) { return Err(invalid("consecutive identical QOI index")); }
        prev_index = (op < 64).then_some(op);
        let mut repeat = 1;
        match op {
            0xfe => { p[0] = next(&mut it)?; p[1] = next(&mut it)?; p[2] = next(&mut it)?; }
            0xff => { p = [next(&mut it)?, next(&mut it)?, next(&mut it)?, next(&mut it)?]; }
            0x00..=0x3f => p = table[usize::from(op)],
            0x40..=0x7f => {
                for (i, shift) in [4, 2, 0].into_iter().enumerate() {
                    p[i] = p[i].wrapping_add((op >> shift) & 3).wrapping_sub(2);
                }
            }
            0x80..=0xbf => {
                let more = next(&mut it)?;
                let dg = (op & 63).wrapping_sub(32);
                p[0] = p[0].wrapping_add(dg).wrapping_add(more >> 4).wrapping_sub(8);
                p[1] = p[1].wrapping_add(dg);
                p[2] = p[2].wrapping_add(dg).wrapping_add(more & 15).wrapping_sub(8);
            }
            0xc0..=0xfd => repeat = usize::from(op & 63) + 1,
        }
        if repeat > left { return Err(invalid("QOI run exceeds declared pixel count")); }
        if ch == 3 && p[3] != 255 { return Err(unsupported("QOI RGB profile would discard alpha")); }
        table[slot(p)] = p;
        emit(p, repeat);
        left -= repeat;
    }
    if it.len() != 0 { return Err(invalid("extra QOI opcodes after final pixel")); }
    Ok(())
}

pub fn decode(input: &[u8], shape: VideoShape) -> Result<Vec<u8>> {
    let ch = channels(shape)?;
    let bytes = shape.bytes()?;
    let count = bytes / ch;
    if input.len() > crate::MAX_CODED_VIDEO_BYTES { return Err(limit("QOI input exceeds byte limit")); }
    if input.len() < HEADER + END.len() { return Err(invalid("short QOI header or end marker")); }
    if &input[..4] != b"qoif" { return Err(invalid("not a QOI image")); }
    let dimensions = |i| u32::from_be_bytes([input[i], input[i + 1], input[i + 2], input[i + 3]]);
    if dimensions(4) != shape.width || dimensions(8) != shape.height {
        return Err(invalid("QOI dimensions disagree with selected shape"));
    }
    if usize::from(input[12]) != ch { return Err(unsupported("QOI channels do not match selected format")); }
    if input[13] != 0 { return Err(unsupported("QOI requires sRGB with linear alpha")); }
    let end = input.len() - END.len();
    if input[end..] != END { return Err(invalid("missing QOI end marker")); }
    let body = &input[HEADER..end];
    if body.len() < count.div_ceil(62) || body.len() > count * 5 {
        return Err(invalid("QOI body size cannot represent declared image"));
    }
    // Validate the entire packet before allocating its declared output.
    walk(body, count, ch, |_, _| {})?;
    let mut out = Vec::new();
    out.try_reserve_exact(bytes).map_err(|_| limit("QOI pixel allocation"))?;
    walk(body, count, ch, |p, repeat| {
        for _ in 0..repeat { out.extend_from_slice(&p[..ch]); }
    })?;
    Ok(out)
}

pub fn encode(shape: VideoShape, pixels: &[u8]) -> Result<Vec<u8>> {
    let ch = channels(shape)?;
    let bytes = shape.bytes()?;
    if bytes != pixels.len() { return Err(invalid("QOI input is not exactly one packed image")); }
    // Ch+1 is the largest opcode that the RGB/RGBA encoder emits for one
    // pixel. With the profile limits even worst-case packets fit the coded cap.
    let bound = (bytes / ch).checked_mul(ch + 1).and_then(|n| n.checked_add(HEADER + END.len()))
        .filter(|&n| n <= crate::MAX_CODED_VIDEO_BYTES).ok_or_else(|| limit("QOI coded output limit"))?;
    let mut out = Vec::new();
    out.try_reserve_exact(bound).map_err(|_| limit("QOI coded output allocation"))?;
    out.extend_from_slice(b"qoif");
    out.extend_from_slice(&shape.width.to_be_bytes());
    out.extend_from_slice(&shape.height.to_be_bytes());
    out.extend_from_slice(&[ch as u8, 0]);

    let mut prev = START;
    let mut table = [[0; 4]; 64];
    let mut run: u8 = 0;
    for raw in pixels.chunks_exact(ch) {
        let p = [raw[0], raw[1], raw[2], if ch == 4 { raw[3] } else { 255 }];
        if p == prev {
            run += 1;
            if run == 62 { out.push(0xfd); run = 0; }
            continue;
        }
        if run != 0 { out.push(0xc0 | (run - 1)); run = 0; }
        let idx = slot(p);
        if table[idx] == p {
            out.push(idx as u8);
        } else {
            table[idx] = p;
            if p[3] != prev[3] {
                out.push(0xff); out.extend_from_slice(&p);
            } else {
                let delta = |i: usize| i16::from(p[i].wrapping_sub(prev[i]) as i8);
                let (r, g, b) = (delta(0), delta(1), delta(2));
                if [r, g, b].iter().all(|v| (-2..=1).contains(v)) {
                    out.push(0x40 | (((r + 2) as u8) << 4) | (((g + 2) as u8) << 2) | ((b + 2) as u8));
                } else if (-32..=31).contains(&g) && (-8..=7).contains(&(r-g)) && (-8..=7).contains(&(b-g)) {
                    out.push(0x80 | (g+32) as u8);
                    out.push((((r-g+8) as u8) << 4) | ((b-g+8) as u8));
                } else {
                    out.push(0xfe); out.extend_from_slice(&p[..3]);
                }
            }
        }
        prev = p;
    }
    if run != 0 { out.push(0xc0 | (run-1)); }
    out.extend_from_slice(&END);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn shape(n: u32, format: PixelId) -> VideoShape { VideoShape {width:n, height:1, format} }
    fn stream(n: u32, ch: u8, body:&[u8]) -> Vec<u8> {
        let mut v=b"qoif".to_vec(); v.extend_from_slice(&n.to_be_bytes());
        v.extend_from_slice(&1u32.to_be_bytes()); v.extend_from_slice(&[ch,0]);
        v.extend_from_slice(body); v.extend_from_slice(&END); v
    }

    #[test]
    fn golden_rgb_black_run_and_literal_header() {
        let q = b"qoif\x00\x00\x00\x01\x00\x00\x00\x01\x03\x00\xc0\x00\x00\x00\x00\x00\x00\x00\x01";
        let s=shape(1,PixelId::Rgb24);
        assert_eq!(decode(q,s).unwrap(), [0;3]);
        assert_eq!(encode(s,&[0;3]).unwrap(), q);
    }
    #[test]
    fn golden_opcode_families_signed_wrap_and_alpha_retention() {
        // RUN, DIFF (-1,0,+1), LUMA (dg=10, dr-dg=-2, db-dg=3),
        // RGBA, RGB (keeps alpha), then INDEX.
        let a=[8,42,99,7]; let b=[20,80,5,7];
        let index=((8*3+42*5+99*7+7*11)%64) as u8;
        let body=[0xc0,0x5b,0xaa,0x6b,0xff,8,42,99,7,0xfe,20,80,5,index];
        let pixels=[[0,0,0,255],[255,0,1,255],[7,10,14,255],a,b,a].concat();
        let q=stream(6,4,&body); let s=shape(6,PixelId::Rgba8);
        assert_eq!(decode(&q,s).unwrap(),pixels);
        assert_eq!(encode(s,&pixels).unwrap(),q);
    }
    #[test]
    fn initial_index_transparency_and_run_indexes_are_defined() {
        let s=shape(1,PixelId::Rgba8);
        assert_eq!(decode(&stream(1,4,&[0]),s).unwrap(),[0,0,0,0]);
        assert_eq!(encode(s,&[0,0,0,0]).unwrap(),stream(1,4,&[0]));
        // Initial RUN emits opaque black, so hash(0,0,0,255)=53 now stores it.
        let s=shape(3,PixelId::Rgba8);
        assert_eq!(decode(&stream(3,4,&[0xc0,0,53]),s).unwrap(), [[0,0,0,255],[0;4],[0,0,0,255]].concat());
    }
    #[test]
    fn runs_split_at_62_and_may_cross_rows() {
        for (n,ops) in [(1,&[0xc0][..]),(61,&[0xfc]),(62,&[0xfd]),(63,&[0xfd,0xc0]),(124,&[0xfd,0xfd])] {
            let s=shape(n,PixelId::Rgb24); let pixels=vec![0;n as usize*3];
            assert_eq!(encode(s,&pixels).unwrap(),stream(n,3,ops));
            assert_eq!(decode(&stream(n,3,ops),s).unwrap(),pixels);
        }
        let s=VideoShape {width:9,height:7,format:PixelId::Rgba8};
        let rgba=START.repeat(63);
        assert_eq!(decode(&encode(s,&rgba).unwrap(),s).unwrap(),rgba);
    }
    #[test]
    fn malformed_profiles_sizes_truncations_and_trailers_fail_without_conversion() {
        let s=shape(1,PixelId::Rgb24);
        for b in [&[][..], &[0xfe,1,2], &[0xff,1,2,3], &[0x80], &[0xc1], &[0xc0,0xc0]] {
            assert!(decode(&stream(1,3,b),s).is_err(),"body {b:?}");
        }
        for b in [&[0xff,1,2,3,7][..], &[0x01]] {
            assert_eq!(decode(&stream(1,3,b),s).unwrap_err().kind,ErrorKind::Unsupported);
        }
        assert_eq!(decode(&stream(1,3,&[0xff,1,2,3,255]),s).unwrap(),[1,2,3]);
        let q=stream(1,3,&[0xc0]);
        for i in 0..q.len() {assert!(decode(&q[..i],s).is_err());}
        let mut padded=q.clone(); padded.push(0); assert!(decode(&padded,s).is_err());
        let mut insert=q.clone(); insert.insert(HEADER+1, 0x23); assert!(decode(&insert,s).is_err());
        let mut bad_end=q.clone(); *bad_end.last_mut().unwrap()=2; assert!(decode(&bad_end,s).is_err());
        for (i,v) in [(0,0),(7,0),(7,2),(11,2),(12,4),(12,0),(13,1),(13,255)] {
            let mut mutated=q.clone(); mutated[i]=v; assert!(decode(&mutated,s).is_err(),"{i}/{v}");
        }
        assert!(decode(&stream(2,4,&[0,0]),shape(2,PixelId::Rgba8)).is_err());
        for forbidden in [PixelId::Bgr24,PixelId::Gray8,PixelId::Bgra8] {
            assert!(encode(shape(1,forbidden),&[0;4]).is_err());
            assert!(decode(&q,shape(1,forbidden)).is_err());
        }
        assert!(encode(s,&[0;4]).is_err());
        assert!(encode(shape(0,PixelId::Rgb24),&[]).is_err());
        assert!(decode(&q,shape(u32::MAX,PixelId::Rgb24)).is_err());
        assert!(decode(&q,VideoShape {width:4096,height:4096,format:PixelId::Rgba8}).is_err());
    }
    #[test]
    fn deterministic_roundtrip_handles_hash_collision_and_mixed_alpha() {
        // Pixels 1 and 2 have identical hash, so old index must be evicted.
        let mut rgba=[[16,0,0,255],[80,0,0,255],[16,0,0,255]].concat();
        let mut x=17u32;
        for i in 0..1021 {
            x=x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let mut p=x.to_le_bytes(); if i%7!=0 {p[3]=255;}
            rgba.extend_from_slice(&p);
        }
        let rgb:Vec<_>=rgba.chunks_exact(4).flat_map(|p|p[..3].iter().copied()).collect();
        for (id,pixels) in [(PixelId::Rgb24,&rgb),(PixelId::Rgba8,&rgba)] {
            let s=VideoShape {width:32,height:32,format:id};
            let q=encode(s,pixels).unwrap();
            assert_eq!(&decode(&q,s).unwrap(),pixels); assert_eq!(encode(s,pixels).unwrap(),q);
        }
    }
}
