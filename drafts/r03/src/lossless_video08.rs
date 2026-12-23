//! QuickTime Animation ('rle ') self-contained truecolor samples.
//!
//! Bounded profile: a zero header, every scan line present, pixels written
//! exactly once in raster order and a final zero terminator. No previous
//! frame is retained. Delta frames, partial updates, paletted and 16-bit
//! samples are outside this profile. Wire order is RGB or ARGB; the caller
//! supplies the sample description's depth as a typed RGB24 or RGBA8 shape.
//! Format identification: Apple QuickTime File Format, Video Sample Description.
//! The implementation is independently written; no libavcodec source is used.
use crate::video::VideoShape;
use fm_core::layout::PixelId;
use fm_core::{ErrorKind, MediaError, Result};

fn bad(s: &'static str) -> MediaError {
    MediaError::new(ErrorKind::InvalidData, s)
}
fn unsupported(s: &'static str) -> MediaError {
    MediaError::new(ErrorKind::Unsupported, s)
}
fn limit() -> MediaError {
    MediaError::new(ErrorKind::ResourceLimit, "qtrle frame limit")
}

fn layout(shape: VideoShape) -> Result<(usize, usize, usize)> {
    let c = match shape.format {
        PixelId::Rgb24 => 3,
        PixelId::Rgba8 => 4,
        _ => return Err(unsupported("qtrle supports RGB24/RGBA8 full frames only")),
    };
    Ok((c, shape.width as usize, shape.bytes()?))
}

fn put(out: &mut Vec<u8>, p: &[u8]) {
    if p.len() == 4 {
        out.push(p[3]);
    }
    out.extend_from_slice(&p[..3]);
}
fn unpack(out: &mut Vec<u8>, p: &[u8]) {
    if p.len() == 4 {
        out.extend_from_slice(&p[1..4]);
        out.push(p[0]);
    } else {
        out.extend_from_slice(p);
    }
}

pub fn encode(shape: VideoShape, pixels: &[u8]) -> Result<Vec<u8>> {
    let (c, w, n) = layout(shape)?;
    if pixels.len() != n {
        return Err(bad("qtrle raw extent mismatch"));
    }
    // Even the deliberately loose bound (one opcode per pixel) fits our
    // fixed coded quota for every admissible RGB24/RGBA8 image.
    let bound = 7 + n + n / c + shape.height as usize * 2;
    if bound > crate::MAX_CODED_VIDEO_BYTES {
        return Err(limit());
    }
    let mut out = Vec::new();
    out.try_reserve_exact(bound).map_err(|_| limit())?;
    out.extend_from_slice(&[0; 6]); // big-endian size followed by zero flags
    for row in pixels.chunks_exact(w * c) {
        let pixel = |x: usize| &row[x * c..(x + 1) * c];
        out.push(1); // skip zero pixels
        let mut x = 0;
        while x < w {
            if x + 1 < w && pixel(x) == pixel(x + 1) {
                let mut end = x + 2;
                while end < w && end - x < 128 && pixel(end) == pixel(x) {
                    end += 1;
                }
                out.push((256 - (end - x)) as u8);
                put(&mut out, pixel(x));
                x = end;
            } else {
                let first = x;
                x += 1;
                while x < w && x - first < 127 && !(x + 1 < w && pixel(x) == pixel(x + 1)) {
                    x += 1;
                }
                out.push((x - first) as u8);
                for p in row[first * c..x * c].chunks_exact(c) {
                    put(&mut out, p);
                }
            }
        }
        out.push(255); // end of row
    }
    out.push(0); // end of frame
    let size = (out.len() as u32).to_be_bytes();
    out[..4].copy_from_slice(&size);
    Ok(out)
}

fn take<'a>(input: &mut &'a [u8], n: usize) -> Result<&'a [u8]> {
    let (v, rest) = input
        .split_at_checked(n)
        .ok_or_else(|| bad("qtrle truncated sample"))?;
    *input = rest;
    Ok(v)
}

// Validate the complete envelope before allocating the decoded frame. Each
// run consumes input and emits at least one pixel; no unbounded skip loops.
fn walk(
    mut input: &[u8],
    w: usize,
    h: usize,
    c: usize,
    mut run: impl FnMut(&[u8], usize),
) -> Result<()> {
    for _ in 0..h {
        match take(&mut input, 1)?[0] {
            1 => (),
            0 => return Err(bad("qtrle early frame end")),
            _ => {
                return Err(unsupported(
                    "qtrle nonzero starting skip needs a previous frame",
                ))
            }
        }
        let mut x = 0;
        loop {
            let code = take(&mut input, 1)?[0];
            if code == 255 {
                if x != w {
                    return Err(bad("qtrle incomplete row"));
                }
                break;
            }
            if code == 0 {
                return Err(unsupported("qtrle skip command outside intra profile"));
            }
            let repeated = code >= 128;
            let count = if repeated {
                256 - usize::from(code)
            } else {
                usize::from(code)
            };
            if count > w - x {
                return Err(bad("qtrle run crosses row boundary"));
            }
            if repeated {
                run(take(&mut input, c)?, count);
            } else {
                let bytes = take(&mut input, count * c)?;
                run(bytes, 1);
            }
            x += count;
        }
    }
    if input != [0] {
        return Err(bad("qtrle missing terminator or trailing data"));
    }
    Ok(())
}

pub fn decode(input: &[u8], shape: VideoShape) -> Result<Vec<u8>> {
    let (c, w, n) = layout(shape)?;
    if input.len() > crate::MAX_CODED_VIDEO_BYTES {
        return Err(limit());
    }
    let header = input
        .get(..6)
        .ok_or_else(|| bad("qtrle incomplete header"))?;
    let size = u32::from_be_bytes([header[0], header[1], header[2], header[3]]) as usize;
    if size != input.len() {
        return Err(bad("qtrle declared size mismatch"));
    }
    if header[4..] != [0, 0] {
        return Err(unsupported("qtrle partial frame or unsupported header"));
    }
    let h = shape.height as usize;
    walk(&input[6..], w, h, c, |_, _| ())?;
    let mut out = Vec::new();
    out.try_reserve_exact(n).map_err(|_| limit())?;
    walk(&input[6..], w, h, c, |bytes, copies| {
        if copies == 1 && c == 3 {
            out.extend_from_slice(bytes);
        } else {
            for _ in 0..copies {
                for p in bytes.chunks_exact(c) {
                    unpack(&mut out, p);
                }
            }
        }
    })?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn s(w: u32, h: u32, format: PixelId) -> VideoShape {
        VideoShape {
            width: w,
            height: h,
            format,
        }
    }
    fn study(body: &[u8]) -> Vec<u8> {
        let mut v = (body.len() as u32 + 6).to_be_bytes().to_vec();
        v.extend_from_slice(&[0, 0]);
        v.extend_from_slice(body);
        v
    }

    #[test]
    fn exact_argb_wire_and_preserved_transparent_rgb() {
        let shape = s(3, 1, PixelId::Rgba8);
        let input = [8, 9, 10, 0, 8, 9, 10, 0, 1, 2, 3, 200];
        let wire = study(&[1, 254, 0, 8, 9, 10, 1, 200, 1, 2, 3, 255, 0]);
        assert_eq!(encode(shape, &input).unwrap(), wire);
        assert_eq!(decode(&wire, shape).unwrap(), input);
    }

    #[test]
    fn long_literals_and_negative_128_repeat() {
        let shape = s(257, 2, PixelId::Rgb24);
        let mut p = vec![7u8; 257 * 3];
        for i in 0..257 {
            p.extend_from_slice(&[i as u8, 0, 31]);
        }
        let wire = encode(shape, &p).unwrap();
        assert_eq!(&wire[6..16], &[1, 128, 7, 7, 7, 128, 7, 7, 7, 1]);
        assert_eq!(decode(&wire, shape).unwrap(), p);
    }

    #[test]
    fn reject_bad_extent_early_end_skip_delta_and_trailers() {
        let shape = s(2, 1, PixelId::Rgb24);
        for body in [
            &[0][..],
            &[1, 3, 1, 2, 3],
            &[1, 1, 1, 2],
            &[1, 255, 0],
            &[1, 254, 1, 2, 3, 255],
            &[1, 254, 1, 2, 3, 255, 0, 0],
        ] {
            assert_eq!(
                decode(&study(body), shape).unwrap_err().kind,
                ErrorKind::InvalidData
            );
        }
        for body in [&[2, 1, 1, 2, 3, 255, 0][..], &[1, 0, 2, 255, 0]] {
            assert_eq!(
                decode(&study(body), shape).unwrap_err().kind,
                ErrorKind::Unsupported
            );
        }
        let mut wire = encode(shape, &[0; 6]).unwrap();
        wire[5] = 8;
        assert_eq!(
            decode(&wire, shape).unwrap_err().kind,
            ErrorKind::Unsupported
        );
        wire[5] = 0;
        wire[3] ^= 1;
        assert_eq!(
            decode(&wire, shape).unwrap_err().kind,
            ErrorKind::InvalidData
        );
    }

    #[test]
    fn tight_shape_only_and_no_truncated_prefix_decodes() {
        let shape = s(1, 1, PixelId::Rgb24);
        assert!(encode(shape, &[1; 4]).is_err());
        assert!(encode(s(1, 1, PixelId::Gray8), &[1]).is_err());
        assert!(encode(s(0, 1, PixelId::Rgb24), &[]).is_err());
        let wire = encode(shape, &[5, 6, 7]).unwrap();
        for n in 6..wire.len() {
            let mut p = wire[..n].to_vec();
            p[..4].copy_from_slice(&(n as u32).to_be_bytes());
            assert!(decode(&p, shape).is_err());
        }
    }
}
