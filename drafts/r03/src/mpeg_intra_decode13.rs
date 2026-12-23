//! Single progressive I-picture, 8-bit 4:2:0, one slice per macroblock row.
//! Table B.14: EOB, escape, and five short run/level codewords. Other VLCs,
//! inter pictures, scalability, interlace, and alternate scans are not supported.
//! Square-pixel 25 Hz sequences only. MPEG-2 Main Profile Main/High Level.
//! Output consists of cropped-to-coded-extent Y, Cb, Cr bytes without timing metadata.
use crate::video::VideoShape;
use fm_core::{ErrorKind, MediaError, Result};
fn bad() -> MediaError {
    MediaError::new(
        ErrorKind::InvalidData,
        "invalid MPEG intra syntax or geometry",
    )
}
fn uns() -> MediaError {
    MediaError::new(ErrorKind::Unsupported, "outside MPEG intra decoder profile")
}
pub fn supported(s: VideoShape) -> bool {
    crate::mpeg1_encode12::supported(s)
}
struct Bits<'a> {
    d: &'a [u8],
    i: usize,
}
impl Bits<'_> {
    fn get(&mut self, n: usize) -> Result<i32> {
        if self.i + n > self.d.len() * 8 {
            return Err(bad());
        }
        let mut x = 0;
        for _ in 0..n {
            x = (x << 1) | i32::from((self.d[self.i / 8] >> (7 - self.i % 8)) & 1);
            self.i += 1;
        }
        Ok(x)
    }
    fn finish(&mut self) -> Result<()> {
        let left = self.d.len() * 8 - self.i;
        if left > 7 || self.get(left)? != 0 {
            Err(bad())
        } else {
            Ok(())
        }
    }
}
const ZZ: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];
const DEFAULT: [i32; 64] = [
    8, 16, 19, 22, 26, 27, 29, 34, 16, 16, 22, 24, 27, 29, 34, 37, 19, 22, 26, 27, 29, 34, 34, 38,
    22, 22, 26, 27, 29, 34, 37, 40, 22, 26, 27, 29, 32, 35, 40, 48, 26, 27, 29, 32, 35, 40, 48, 58,
    26, 27, 29, 34, 38, 46, 56, 69, 27, 29, 35, 38, 46, 56, 69, 83,
];
fn dc(b: &mut Bits, luma: bool) -> Result<i32> {
    let prefix = b.get(2)?;
    let size = match (luma, prefix) {
        (true, 0) => 1,
        (true, 1) => 2,
        (false, 0..=2) => prefix,
        (true, 2) => {
            if b.get(1)? == 0 {
                0
            } else {
                3
            }
        }
        _ => {
            let mut n = if luma { 4 } else { 3 };
            while b.get(1)? == 1 {
                n += 1;
                if n > 8 {
                    return Err(uns());
                }
            }
            n
        }
    };
    if size == 0 {
        return Ok(0);
    }
    let x = b.get(size as usize)?;
    Ok(if x < 1 << (size - 1) {
        x + 1 - (1 << size)
    } else {
        x
    })
}
fn level(b: &mut Bits, m2: bool) -> Result<Option<(usize, i32)>> {
    let mut code = 0;
    for n in 1..=6 {
        code = (code << 1) | b.get(1)?;
        let (run, v) = match (n, code) {
            (2, 2) => return Ok(None),
            (2, 3) => (0, 1),
            (3, 3) => (1, 1),
            (4, 4) => (0, 2),
            (4, 5) => (2, 1),
            (5, 5) => (0, 3),
            (6, 1) => {
                let r = b.get(6)? as usize;
                let v = if m2 {
                    let x = b.get(12)?;
                    if x == 0 || x == 2048 {
                        return Err(bad());
                    }
                    if x >= 2048 {
                        x - 4096
                    } else {
                        x
                    }
                } else {
                    match b.get(8)? {
                        0 => {
                            let x = b.get(8)?;
                            if x == 0 {
                                return Err(bad());
                            }
                            x
                        }
                        128 => b.get(8)? - 256,
                        x if x >= 128 => x - 256,
                        x => x,
                    }
                };
                return Ok(Some((r, v)));
            }
            _ => continue,
        };
        return Ok(Some((run, if b.get(1)? == 0 { v } else { -v })));
    }
    Err(uns())
}
fn block(
    b: &mut Bits,
    p: &mut i32,
    luma: bool,
    m2: bool,
    q: i32,
    mat: &[i32; 64],
    basis: &[[f64; 8]; 8],
) -> Result<[u8; 64]> {
    *p += dc(b, luma)?;
    if !(0..=255).contains(p) {
        return Err(bad());
    }
    let mut cf = [0i32; 64];
    cf[0] = *p * 8;
    let mut seq = 0;
    while let Some((r, v)) = level(b, m2)? {
        seq += r + 1;
        if seq > 63 {
            return Err(bad());
        }
        let idx = ZZ[seq];
        let mut a = v.abs() * q * mat[idx] / 8;
        if !m2 {
            a = (a - 1).max(0) | 1
        }
        cf[idx] = (a * v.signum()).clamp(-2048, 2047);
    }
    if m2 && cf.iter().sum::<i32>() % 2 == 0 {
        cf[63] ^= 1
    }
    let mut t = [[0.; 8]; 8];
    for v in 0..8 {
        for u in 0..8 {
            let f = f64::from(cf[8 * v + u]);
            for x in 0..8 {
                t[v][x] += f * basis[u][x];
            }
        }
    }
    let mut out = [0; 64];
    for y in 0..8 {
        for x in 0..8 {
            out[y * 8 + x] = (0..8)
                .map(|v| t[v][x] * basis[v][y])
                .sum::<f64>()
                .round()
                .clamp(0., 255.) as u8
        }
    }
    Ok(out)
}
pub fn decode(codec: &str, input: &[u8], shape: VideoShape) -> Result<Vec<u8>> {
    let m2 = match codec {
        "mpeg1video" => false,
        "mpeg2video" => true,
        _ => return Err(uns()),
    };
    if !supported(shape) {
        return Err(uns());
    }
    if input.len() > 512 * 1024 {
        return Err(MediaError::new(
            ErrorKind::ResourceLimit,
            "MPEG intra input cap",
        ));
    }
    let (w, h) = (shape.width as usize, shape.height as usize);
    let mut mat = DEFAULT;
    let mut pic = false;
    let mut sequence = false;
    let mut gop = false;
    let mut ext = false;
    let mut picext = false;
    let mut ended = false;
    let mut rows = 0;
    let mut out = vec![0; shape.bytes()?];
    let mut basis = [[0.; 8]; 8];
    for u in 0..8 {
        for x in 0..8 {
            basis[u][x] = if u == 0 {
                1. / 8f64.sqrt()
            } else {
                0.5 * ((2 * x + 1) as f64 * u as f64 * std::f64::consts::PI / 16.).cos()
            };
        }
    }
    let mut i = 0;
    while i < input.len() {
        if ended || input.get(i..i + 3) != Some(&[0, 0, 1]) {
            return Err(bad());
        }
        let code = *input.get(i + 3).ok_or_else(bad)?;
        let start = i + 4;
        i = input[start..]
            .windows(3)
            .position(|s| s == [0, 0, 1])
            .map_or(input.len(), |p| start + p);
        let mut b = Bits {
            d: &input[start..i],
            i: 0,
        };
        match code {
            0xb3 if !sequence && !pic => {
                if b.get(12)? != w as i32 || b.get(12)? != h as i32 {
                    return Err(bad());
                }
                if b.get(4)? != 1 || b.get(4)? != 3 {
                    return Err(uns());
                }
                if b.get(18)? == 0 {
                    return Err(bad());
                }
                if b.get(1)? != 1 {
                    return Err(bad());
                }
                b.get(10)?;
                b.get(1)?;
                if b.get(1)? == 1 {
                    for j in ZZ {
                        mat[j] = b.get(8)?;
                        if mat[j] == 0 {
                            return Err(bad());
                        }
                    }
                }
                if b.get(1)? == 1 {
                    for _ in 0..64 {
                        if b.get(8)? == 0 {
                            return Err(bad());
                        }
                    }
                }
                sequence = true;
            }
            0xb8 if sequence && !pic && !gop && ext == m2 => {
                gop = true;
                b.get(12)?;
                if b.get(1)? != 1 {
                    return Err(bad());
                }
                b.get(14)?;
            }
            0 if sequence && !pic && ext == m2 => {
                b.get(10)?;
                if b.get(3)? != 1 {
                    return Err(uns());
                }
                b.get(16)?;
                if b.get(1)? != 0 {
                    return Err(uns());
                }
                pic = true;
            }
            0xb5 if m2 && sequence && rows == 0 => match b.get(4)? {
                1 if !ext && !pic => {
                    if !matches!(b.get(8)?, 0x44 | 0x48) {
                        return Err(uns());
                    }
                    if b.get(1)? != 1 || b.get(2)? != 1 || b.get(4)? != 0 {
                        return Err(uns());
                    }
                    b.get(12)?;
                    if b.get(1)? != 1 {
                        return Err(bad());
                    }
                    b.get(8)?;
                    b.get(1)?;
                    if b.get(7)? != 0 {
                        return Err(uns());
                    }
                    ext = true;
                }
                8 if pic && !picext => {
                    b.get(16)?;
                    if b.get(2)? != 0 || b.get(2)? != 3 {
                        return Err(uns());
                    }
                    b.get(1)?;
                    if b.get(1)? != 1 || b.get(5)? != 0 {
                        return Err(uns());
                    }
                    b.get(1)?;
                    if b.get(1)? != 1 || b.get(1)? != 0 {
                        return Err(uns());
                    }
                    picext = true;
                }
                _ => return Err(uns()),
            },
            1..=0xaf if pic && picext == m2 => {
                if usize::from(code) != rows + 1 || rows >= h / 16 {
                    return Err(bad());
                }
                let q = b.get(5)?;
                if q == 0 {
                    return Err(bad());
                }
                if b.get(1)? != 0 {
                    return Err(uns());
                }
                let mut pred = [128; 3];
                for col in 0..w / 16 {
                    if b.get(1)? != 1 || b.get(1)? != 1 {
                        return Err(uns());
                    }
                    for k in 0..6 {
                        let ch = if k < 4 { 0 } else { k - 3 };
                        let tile = block(&mut b, &mut pred[ch], ch == 0, m2, q, &mat, &basis)?;
                        let (base, stride) = if ch == 0 {
                            ((rows * 16 + (k / 2) * 8) * w + col * 16 + (k % 2) * 8, w)
                        } else {
                            (
                                w * h + (ch - 1) * w * h / 4 + rows * 8 * (w / 2) + col * 8,
                                w / 2,
                            )
                        };
                        for y in 0..8 {
                            let a = base + y * stride;
                            out[a..a + 8].copy_from_slice(&tile[y * 8..y * 8 + 8]);
                        }
                    }
                }
                rows += 1;
            }
            0xb7 if rows == h / 16 => {
                ended = true;
            }
            _ => return Err(uns()),
        }
        b.finish()?;
    }
    if rows != h / 16 {
        return Err(bad());
    }
    Ok(out)
}
#[cfg(test)]
mod tests {
    use super::*;
    use fm_core::layout::PixelId;
    fn shape() -> VideoShape {
        VideoShape {
            width: 32,
            height: 32,
            format: PixelId::Yuv420p8,
        }
    }
    const REF1: &[u8] = include_bytes!("../tools/fixtures/wave13-intra-ac.m1v");
    const REF2: &[u8] = include_bytes!("../tools/fixtures/wave13-intra-ac.m2v");
    #[test]
    fn independent_ac() {
        for (c, b) in [("mpeg1video", REF1), ("mpeg2video", REF2)] {
            let p = decode(c, b, shape()).unwrap();
            assert_eq!(p.len(), 1536);
            assert!(p[0] > p[7]);
            assert!(p[1024] > p[0]);
            assert!(p[1280] > p[1024]);
        }
    }
    #[test]
    fn single_picture_shape_and_boundary() {
        for (c, b) in [("mpeg1video", REF1), ("mpeg2video", REF2)] {
            let mut twice = b.to_vec();
            twice.extend(b);
            assert!(decode(c, &twice, shape()).is_err());
            assert!(decode(c, &b[..b.len() - 1], shape()).is_err());
            let mut s = shape();
            s.width = 16;
            assert!(decode(c, b, s).is_err());
        }
    }
    #[test]
    fn unsupported_inter_no_silent_reconstruction() {
        let mut b = REF1.to_vec();
        let i = b.windows(4).position(|x| x == [0, 0, 1, 0]).unwrap();
        b[i + 5] = (b[i + 5] & 0xc7) | 0x10;
        assert!(decode("mpeg1video", &b, shape()).is_err());
    }
    #[test]
    fn sequence_signalling_and_budget() {
        for (c, b) in [("mpeg1video", REF1), ("mpeg2video", REF2)] {
            for id in [0x03, 0x10, 0x14] {
                let mut d = b.to_vec();
                d[7] = id;
                assert!(decode(c, &d, shape()).is_err());
            }
        }
        let d = vec![0; 512 * 1024 + 1];
        assert!(decode("mpeg2video", &d, shape()).is_err());
    }
    #[test]
    fn crossed_profiles() {
        assert!(decode("mpeg1video", REF2, shape()).is_err());
        assert!(decode("mpeg2video", REF1, shape()).is_err());
    }
}
