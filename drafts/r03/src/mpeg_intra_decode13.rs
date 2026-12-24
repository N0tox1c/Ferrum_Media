//! Single frame I-picture, 8-bit 4:2:0, one slice per macroblock row.
//! Tables B.14/B.15: EOB, escape, and all 111 signed run/level codewords each.
//! Single-picture provider excludes inter pictures, scalability and field pictures.
//! Separate bounded sequence helper supports progressive I/P with uncoded forward
//! motion and no residuals; it is not a persistent packet provider.
//! Square-pixel 25 Hz sequences only. MPEG-2 Main Profile Main/High Level.
//! MPEG-2 linear/nonlinear quantiser scales, intra MB quantiser updates, and
//! normal/alternate vertical scan plus frame-picture frame/field DCT.
//! Interlaced frame geometry must contain full 32-line macroblock row pairs.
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
// Inverted scan index of H.262 Figure 7-3 (vertical alternate scan).
const ALT_SCAN: [usize; 64] = [0, 8, 16, 24, 1, 9, 2, 10, 17, 25, 32, 40, 48, 56, 57, 49, 41, 33, 26, 18, 3, 11, 4, 12, 19, 27, 34, 42, 50, 58, 35, 43, 51, 59, 20, 28, 5, 13, 6, 14, 21, 29, 36, 44, 52, 60, 37, 45, 53, 61, 22, 30, 7, 15, 23, 31, 38, 46, 54, 62, 39, 47, 55, 63];
// H.262, Table 7-6: nonlinear quantiser_scale values indexed by code.
const NONLINEAR_Q: [i32; 32] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 10, 12, 14, 16, 18, 20, 22,
    24, 28, 32, 36, 40, 44, 48, 52, 56, 64, 72, 80, 88, 96, 104, 112,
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
    // Normative mapping: ITU-T H.262 (02/2000), Annex B, Table B.14.
    // Intra AC starts after the dedicated intra DC field: never use the
    // special first non-intra coefficient code. At most 16 bits before sign.
    for n in 1..=16 {
        code = (code << 1) | b.get(1)?;
        let (run, v) = match (n, code) {
            (2, 2) => return Ok(None),
            (2, 3) => (0, 1),
            (3, 3) => (1, 1),
            (4, 4) => (0, 2),
            (4, 5) => (2, 1),
            (5, 5) => (0, 3),
            (5, 7) => (3, 1),
            (5, 6) => (4, 1),
            (6, 6) => (1, 2),
            (6, 7) => (5, 1),
            (6, 5) => (6, 1),
            (6, 4) => (7, 1),
            (7, 6) => (0, 4),
            (7, 4) => (2, 2),
            (7, 7) => (8, 1),
            (7, 5) => (9, 1),
            (8, 38) => (0, 5),
            (8, 33) => (0, 6),
            (8, 37) => (1, 3),
            (8, 36) => (3, 2),
            (8, 39) => (10, 1),
            (8, 35) => (11, 1),
            (8, 34) => (12, 1),
            (8, 32) => (13, 1),
            (10, 10) => (0, 7),
            (10, 12) => (1, 4),
            (10, 11) => (2, 3),
            (10, 15) => (4, 2),
            (10, 9) => (5, 2),
            (10, 14) => (14, 1),
            (10, 13) => (15, 1),
            (10, 8) => (16, 1),
            (12, 29) => (0, 8),
            (12, 24) => (0, 9),
            (12, 19) => (0, 10),
            (12, 16) => (0, 11),
            (12, 27) => (1, 5),
            (12, 20) => (2, 4),
            (12, 28) => (3, 3),
            (12, 18) => (4, 3),
            (12, 30) => (6, 2),
            (12, 21) => (7, 2),
            (12, 17) => (8, 2),
            (12, 31) => (17, 1),
            (12, 26) => (18, 1),
            (12, 25) => (19, 1),
            (12, 23) => (20, 1),
            (12, 22) => (21, 1),
            (13, 26) => (0, 12),
            (13, 25) => (0, 13),
            (13, 24) => (0, 14),
            (13, 23) => (0, 15),
            (13, 22) => (1, 6),
            (13, 21) => (1, 7),
            (13, 20) => (2, 5),
            (13, 19) => (3, 4),
            (13, 18) => (5, 3),
            (13, 17) => (9, 2),
            (13, 16) => (10, 2),
            (13, 31) => (22, 1),
            (13, 30) => (23, 1),
            (13, 29) => (24, 1),
            (13, 28) => (25, 1),
            (13, 27) => (26, 1),
            (14, 31) => (0, 16),
            (14, 30) => (0, 17),
            (14, 29) => (0, 18),
            (14, 28) => (0, 19),
            (14, 27) => (0, 20),
            (14, 26) => (0, 21),
            (14, 25) => (0, 22),
            (14, 24) => (0, 23),
            (14, 23) => (0, 24),
            (14, 22) => (0, 25),
            (14, 21) => (0, 26),
            (14, 20) => (0, 27),
            (14, 19) => (0, 28),
            (14, 18) => (0, 29),
            (14, 17) => (0, 30),
            (14, 16) => (0, 31),
            (15, 24) => (0, 32),
            (15, 23) => (0, 33),
            (15, 22) => (0, 34),
            (15, 21) => (0, 35),
            (15, 20) => (0, 36),
            (15, 19) => (0, 37),
            (15, 18) => (0, 38),
            (15, 17) => (0, 39),
            (15, 16) => (0, 40),
            (15, 31) => (1, 8),
            (15, 30) => (1, 9),
            (15, 29) => (1, 10),
            (15, 28) => (1, 11),
            (15, 27) => (1, 12),
            (15, 26) => (1, 13),
            (15, 25) => (1, 14),
            (16, 19) => (1, 15),
            (16, 18) => (1, 16),
            (16, 17) => (1, 17),
            (16, 16) => (1, 18),
            (16, 20) => (6, 3),
            (16, 26) => (11, 2),
            (16, 25) => (12, 2),
            (16, 24) => (13, 2),
            (16, 23) => (14, 2),
            (16, 22) => (15, 2),
            (16, 21) => (16, 2),
            (16, 31) => (27, 1),
            (16, 30) => (28, 1),
            (16, 29) => (29, 1),
            (16, 28) => (30, 1),
            (16, 27) => (31, 1),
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
// Normative table-one mapping: ITU-T H.262 (02/2000), Annex B, Table B.15.
fn level_one(b: &mut Bits) -> Result<Option<(usize, i32)>> {
    let mut code = 0;
    for n in 1..=16 {
        code = (code << 1) | b.get(1)?;
        let (run, v) = match (n, code) {
            (4, 6) => return Ok(None),
            (2, 2) => (0, 1),
            (3, 2) => (1, 1),
            (3, 6) => (0, 2),
            (5, 5) => (2, 1),
            (4, 7) => (0, 3),
            (5, 7) => (3, 1),
            (6, 6) => (4, 1),
            (5, 6) => (1, 2),
            (6, 7) => (5, 1),
            (7, 6) => (6, 1),
            (7, 4) => (7, 1),
            (5, 28) => (0, 4),
            (7, 7) => (2, 2),
            (7, 5) => (8, 1),
            (7, 120) => (9, 1),
            (5, 29) => (0, 5),
            (6, 5) => (0, 6),
            (7, 121) => (1, 3),
            (8, 38) => (3, 2),
            (7, 122) => (10, 1),
            (8, 33) => (11, 1),
            (8, 37) => (12, 1),
            (8, 36) => (13, 1),
            (6, 4) => (0, 7),
            (8, 39) => (1, 4),
            (8, 252) => (2, 3),
            (8, 253) => (4, 2),
            (9, 4) => (5, 2),
            (9, 5) => (14, 1),
            (9, 7) => (15, 1),
            (10, 13) => (16, 1),
            (7, 123) => (0, 8),
            (7, 124) => (0, 9),
            (8, 35) => (0, 10),
            (8, 34) => (0, 11),
            (8, 32) => (1, 5),
            (10, 12) => (2, 4),
            (12, 28) => (3, 3),
            (12, 18) => (4, 3),
            (12, 30) => (6, 2),
            (12, 21) => (7, 2),
            (12, 17) => (8, 2),
            (12, 31) => (17, 1),
            (12, 26) => (18, 1),
            (12, 25) => (19, 1),
            (12, 23) => (20, 1),
            (12, 22) => (21, 1),
            (8, 250) => (0, 12),
            (8, 251) => (0, 13),
            (8, 254) => (0, 14),
            (8, 255) => (0, 15),
            (13, 22) => (1, 6),
            (13, 21) => (1, 7),
            (13, 20) => (2, 5),
            (13, 19) => (3, 4),
            (13, 18) => (5, 3),
            (13, 17) => (9, 2),
            (13, 16) => (10, 2),
            (13, 31) => (22, 1),
            (13, 30) => (23, 1),
            (13, 29) => (24, 1),
            (13, 28) => (25, 1),
            (13, 27) => (26, 1),
            (14, 31) => (0, 16),
            (14, 30) => (0, 17),
            (14, 29) => (0, 18),
            (14, 28) => (0, 19),
            (14, 27) => (0, 20),
            (14, 26) => (0, 21),
            (14, 25) => (0, 22),
            (14, 24) => (0, 23),
            (14, 23) => (0, 24),
            (14, 22) => (0, 25),
            (14, 21) => (0, 26),
            (14, 20) => (0, 27),
            (14, 19) => (0, 28),
            (14, 18) => (0, 29),
            (14, 17) => (0, 30),
            (14, 16) => (0, 31),
            (15, 24) => (0, 32),
            (15, 23) => (0, 33),
            (15, 22) => (0, 34),
            (15, 21) => (0, 35),
            (15, 20) => (0, 36),
            (15, 19) => (0, 37),
            (15, 18) => (0, 38),
            (15, 17) => (0, 39),
            (15, 16) => (0, 40),
            (15, 31) => (1, 8),
            (15, 30) => (1, 9),
            (15, 29) => (1, 10),
            (15, 28) => (1, 11),
            (15, 27) => (1, 12),
            (15, 26) => (1, 13),
            (15, 25) => (1, 14),
            (16, 19) => (1, 15),
            (16, 18) => (1, 16),
            (16, 17) => (1, 17),
            (16, 16) => (1, 18),
            (16, 20) => (6, 3),
            (16, 26) => (11, 2),
            (16, 25) => (12, 2),
            (16, 24) => (13, 2),
            (16, 23) => (14, 2),
            (16, 22) => (15, 2),
            (16, 21) => (16, 2),
            (16, 31) => (27, 1),
            (16, 30) => (28, 1),
            (16, 29) => (29, 1),
            (16, 28) => (30, 1),
            (16, 27) => (31, 1),
            (6, 1) => {
                let run = b.get(6)? as usize;
                let x = b.get(12)?;
                if x == 0 || x == 2048 { return Err(bad()); }
                return Ok(Some((run, if x >= 2048 { x - 4096 } else { x })));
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
    table_one: bool,
    alternate_scan: bool,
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
    while let Some((r, v)) = if table_one { level_one(b)? } else { level(b, m2)? } {
        seq += r + 1;
        if seq > 63 {
            return Err(bad());
        }
        let idx = if alternate_scan { ALT_SCAN[seq] } else { ZZ[seq] };
        let mut a = v.abs() * q * mat[idx] / 16;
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
    let mut table_one = false;
    let mut nonlinear_q = false;
    let mut alternate_scan = false;
    let mut progressive_sequence = true;
    let mut frame_pred_frame_dct = true;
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
                    progressive_sequence = b.get(1)? != 0;
                    if (!progressive_sequence && h % 32 != 0) || b.get(2)? != 1 || b.get(4)? != 0 {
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
                    frame_pred_frame_dct = b.get(1)? != 0;
                    if (progressive_sequence && !frame_pred_frame_dct) || b.get(1)? != 0 {
                        return Err(uns());
                    }
                    nonlinear_q = b.get(1)? != 0;
                    table_one = b.get(1)? != 0;
                    alternate_scan = b.get(1)? != 0;
                    if b.get(1)? != 0 { return Err(uns()); }
                    let chroma_420_type = b.get(1)? != 0;
                    let progressive_frame = b.get(1)? != 0;
                    if chroma_420_type != progressive_frame || (progressive_sequence && !progressive_frame) || (progressive_frame && !frame_pred_frame_dct) || b.get(1)? != 0 {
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
                let scale = |q: i32| if nonlinear_q { NONLINEAR_Q[q as usize] } else { q * 2 };
                let mut q = scale(q);
                let mut pred = [128; 3];
                for col in 0..w / 16 {
                    if b.get(1)? != 1 { return Err(uns()); }
                    let mb_quant = b.get(1)? == 0;
                    if mb_quant && (!m2 || b.get(1)? != 1) { return Err(uns()); }
                    let field_dct = !frame_pred_frame_dct && b.get(1)? != 0;
                    if mb_quant {
                        let next = b.get(5)?;
                        if next == 0 { return Err(bad()); }
                        q = scale(next);
                    }
                    for k in 0..6 {
                        let ch = if k < 4 { 0 } else { k - 3 };
                        let tile = block(&mut b, &mut pred[ch], ch == 0, m2, table_one, alternate_scan, q, &mat, &basis)?;
                        let (base, stride) = if ch == 0 && field_dct {
                            ((rows * 16 + k / 2) * w + col * 16 + (k % 2) * 8, 2 * w)
                        } else if ch == 0 {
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
// Bounded one-GOP progressive I/P sequence, forward-only uncoded-motion
// macroblocks and skipped macroblocks. No coded residuals, intra refresh,
// reordered B frames, full-pel MPEG1 vectors or edge extension.
pub fn decode_sequence(codec: &str, data: &[u8], shape: VideoShape, count: usize) -> Result<Vec<u8>> {
    let m2 = match codec { "mpeg1video" => false, "mpeg2video" => true, _ => return Err(uns()) };
    if !supported(shape) || !(1..=32).contains(&count) || data.len() > 2 * 1024 * 1024 {
        return Err(uns());
    }
    let frame_bytes = shape.bytes()?;
    if data.get(..4) != Some(&[0,0,1,0xb3]) { return Err(bad()); }
    let starts = sequence_starts(data)?;
    let pictures: Vec<_> = starts.iter().enumerate().filter(|(_, (_, code, _))| *code == 0).map(|(i, _)| i).collect();
    if pictures.len() != count { return Err(bad()); }
    // I picture must start sequence and be progressive, temporal_reference=0.
    let first = pictures[0];
    let mut first_header = Bits{d:starts[first].2,i:0};
    if first_header.get(10)? != 0 || first_header.get(3)? != 1 { return Err(uns()); }
    if m2 {
        let sequence_ext = starts[..first].iter().find(|(_,code,d)| *code==0xb5 && d.first().map_or(false, |x| x>>4 == 1)).ok_or_else(bad)?;
        if sequence_ext.2.get(1).map_or(true, |v| v&8==0) { return Err(uns()); }
    }
    let next = if count > 1 {
        if starts[..pictures[1]].iter().any(|(_,code,_)| *code==0xb7) { return Err(bad()); }
        starts[pictures[1]].0
    } else { data.len() };
    let mut previous = decode(codec, &data[..next], shape)?;
    let mut output = Vec::with_capacity(frame_bytes*count);
    output.extend_from_slice(&previous);
    // Each subsequent picture uses the immediately preceding reconstructed picture.
    for number in 1..pictures.len() {
        let first = pictures[number];
        let last = pictures.get(number+1).copied().unwrap_or(starts.len());
        let frame = reconstruct_p(m2, shape, &starts[first..last], number, &previous, number+1==count)?;
        output.extend_from_slice(&frame);
        previous=frame;
    }
    Ok(output)
}
type StartUnit<'a> = (usize, u8, &'a [u8]);
fn sequence_starts(data: &[u8]) -> Result<Vec<StartUnit<'_>>> {
    let mut starts = Vec::new();
    let mut at = 0;
    while at < data.len() {
        if starts.len() >= 2048 || data.get(at..at+3) != Some(&[0,0,1]) {
            return Err(bad());
        }
        let code = *data.get(at+3).ok_or_else(bad)?;
        let from = at + 4;
        let end = data[from..].windows(3).position(|x| x == [0,0,1]).map_or(data.len(), |i| from+i);
        starts.push((at,code,&data[from..end]));
        at = end;
    }
    Ok(starts)
}
fn reconstruct_p(m2: bool, shape: VideoShape, starts: &[StartUnit<'_>], number: usize, previous: &[u8], allow_end: bool) -> Result<Vec<u8>> {
    if starts.first().map(|unit|unit.1) != Some(0) || previous.len()!=shape.bytes()? {return Err(bad());}
    let (w,h)=(shape.width as usize,shape.height as usize);
        let mut b = Bits{d:starts[0].2,i:0};
        if b.get(10)? != number as i32 || b.get(3)? != 2 { return Err(uns()); }
        b.get(16)?;
        if b.get(1)? != 0 || b.get(3)? != if m2 { 7 } else { 1 } || b.get(1)? != 0 { return Err(uns()); }
        b.finish()?;
        let mut picext = false;
        let mut rows = 0;
        let mut ended = false;
        let mut frame = previous.to_vec(); // skipped MBs are zero-motion copies
        for (_, code, payload) in &starts[1..] {
            if ended { return Err(bad()); }
            let mut b = Bits{d:payload,i:0};
            match *code {
                0xb5 if m2 && !picext && rows==0 => {
                    if b.get(4)? != 8 || b.get(4)? != 1 || b.get(4)? != 1 || b.get(8)? != 255 ||
                       b.get(2)? != 0 || b.get(2)? != 3 { return Err(uns()); }
                    b.get(1)?; // top field first, not used in progressive samples
                    if b.get(1)? != 1 || b.get(1)? != 0 { return Err(uns()); }
                    b.get(3)?; // quantizer, VLC, scan are unused (no residual)
                    if b.get(1)? != 0 || b.get(1)? != 1 || b.get(1)? != 1 || b.get(1)? != 0 { return Err(uns()); }
                    picext = true;
                }
                1..=0xaf if picext == m2 => {
                    if *code as usize != rows+1 || rows>=h/16 || b.get(5)?==0 || b.get(1)?!=0 { return Err(bad()); }
                    let mut col = 0;
                    let mut motion = [0i32;2];
                    while col<w/16 {
                        let inc = mb_increment(&mut b)?;
                        if (col==0 && inc!=1) || inc > w/16-col { return Err(bad()); }
                        if inc>1 { motion=[0,0]; }
                        col += inc-1;
                        // Table B.3 forward motion, not coded (no residual).
                        if b.get(3)? != 1 { return Err(uns()); }
                        for mv in &mut motion {
                            let delta = motion_delta(&mut b)?;
                            *mv = (*mv + delta + 16).rem_euclid(32)-16;
                        }
                        copy_motion(previous, &mut frame, w,h,col,rows,motion)?;
                        col+=1;
                    }
                    rows+=1;
                }
                0xb7 if rows==h/16 && allow_end => { ended=true; }
                _ => return Err(uns()),
            }
            b.finish()?;
        }
        if rows != h/16 { return Err(bad()); }
    Ok(frame)
}
/// Exactly one first progressive I picture (sequence configuration in-band).
pub(crate) fn initial_packet(codec:&str, input:&[u8], shape:VideoShape) -> Result<(Vec<u8>,bool)> {
    if input.len()>512*1024 || !supported(shape) {return Err(uns());}
    let starts=sequence_starts(input)?;
    let end=starts.last().map(|unit|unit.1)==Some(0xb7);
    Ok((decode_sequence(codec,input,shape,1)?,end))
}
/// Exactly one progressive P picture referencing only the prior decoded frame.
pub(crate) fn inter_packet(codec:&str,input:&[u8],shape:VideoShape,number:usize,previous:&[u8]) -> Result<(Vec<u8>,bool)> {
    let m2=match codec {"mpeg1video"=>false,"mpeg2video"=>true,_=>return Err(uns())};
    if input.len()>512*1024 || !supported(shape) || !(1..32).contains(&number) {return Err(uns());}
    let starts=sequence_starts(input)?;
    let end=starts.last().map(|unit|unit.1)==Some(0xb7);
    Ok((reconstruct_p(m2,shape,&starts,number,previous,true)?,end))
}
// H.262 Annex B.1; geometry bounds mean increments above sixteen are unnecessary.
fn mb_increment(b: &mut Bits<'_>) -> Result<usize> {
    let mut code=0;
    for n in 1..=10 {
        code=(code<<1)|b.get(1)?;
        match (n,code) {
            (1,1)=>return Ok(1), (3,3)=>return Ok(2), (3,2)=>return Ok(3),
            (4,3)=>return Ok(4), (4,2)=>return Ok(5), (5,3)=>return Ok(6),
            (5,2)=>return Ok(7), (7,7)=>return Ok(8),(7,6)=>return Ok(9),
            (8,11)=>return Ok(10),(8,10)=>return Ok(11),(8,9)=>return Ok(12),
            (8,8)=>return Ok(13),(8,7)=>return Ok(14),(8,6)=>return Ok(15),
            (10,23)=>return Ok(16),_=>{}
        }
    }
    Err(uns())
}
// H.262 Annex B.10. f_code=1 implies no residual motion bits.
fn motion_delta(b: &mut Bits<'_>) -> Result<i32> {
    let mut code=0;
    for n in 1..=11 {
        code=(code<<1)|b.get(1)?;
        let mag=match (n,code) {
            (1,1)=>return Ok(0),
            (2,1)=>1,(3,1)=>2,(4,1)=>3,(6,3)=>4,(7,5)=>5,(7,4)=>6,(7,3)=>7,
            (9,11)=>8,(9,10)=>9,(9,9)=>10,(10,17)=>11,(10,16)=>12,
            (10,15)=>13,(10,14)=>14,(10,13)=>15,(10,12)=>16,
            _=>continue,
        };
        return Ok(if b.get(1)?==0 { mag } else { -mag });
    }
    Err(uns())
}
fn copy_motion(prev:&[u8], dst:&mut[u8],w:usize,h:usize,col:usize,row:usize,mv:[i32;2]) -> Result<()> {
    for ch in 0..3 {
        let (width,height,block,off,dx,dy)=if ch==0 {
            (w,h,16,0,mv[0],mv[1])
        } else {
            (w/2,h/2,8,w*h+(ch-1)*w*h/4,mv[0]/2,mv[1]/2)
        };
        let x=(col*block) as i32+dx.div_euclid(2);
        let y=(row*block) as i32+dy.div_euclid(2);
        let fx=dx.rem_euclid(2) as usize;
        let fy=dy.rem_euclid(2) as usize;
        if x<0 || y<0 || x as usize+block+fx>width || y as usize+block+fy>height {
            return Err(uns()); // no edge extension in this profile
        }
        for r in 0..block { for c in 0..block {
            let at=off+(y as usize+r)*width+x as usize+c;
            let v=if fx==1 && fy==1 {
                (u16::from(prev[at])+u16::from(prev[at+1])+u16::from(prev[at+width])+u16::from(prev[at+width+1])+2)/4
            } else if fx==1 || fy==1 {
                (u16::from(prev[at])+u16::from(prev[at+fx+fy*width])+1)/2
            } else { u16::from(prev[at]) };
            dst[off+(row*block+r)*width+col*block+c]=v as u8;
        }}
    }
    Ok(())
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
    fn bounded_sequence_first_i_and_count() {
        for (c,b) in [("mpeg1video",REF1),("mpeg2video",REF2)] {
            assert_eq!(decode_sequence(c,b,shape(),1).unwrap(),decode(c,b,shape()).unwrap());
            assert!(decode_sequence(c,b,shape(),0).is_err());
            assert!(decode_sequence(c,b,shape(),33).is_err());
            assert!(decode_sequence(c,b,shape(),2).is_err());
        }
    }
    #[test]
    fn halfpel_motion_rounding_and_edge_bounds() {
        let w=48; let h=48;
        let y:Vec<u8> = (0..h).flat_map(|r| (0..w).map(move |c| (r+c) as u8)).collect();
        let mut src=y; src.extend(vec![128;w*h/2]);
        let mut dst=src.clone();
        copy_motion(&src,&mut dst,w,h,1,1,[1,1]).unwrap();
        assert_eq!(dst[w*16+16],33);
        assert!(copy_motion(&src,&mut dst,w,h,0,0,[-1,0]).is_err());
    }
    #[test]
    fn alternate_scan_is_permutation_and_vertical_first() {
        let mut counts = [0; 64];
        for idx in ALT_SCAN { counts[idx] += 1; }
        assert!(counts.iter().all(|&n| n == 1));
        assert_eq!(&ALT_SCAN[..6], &[0, 8, 16, 24, 1, 9]);
        assert_eq!(ALT_SCAN[63], 63);
    }
    #[test]
    fn nonlinear_quantiser_table_and_bounds() {
        assert_eq!(NONLINEAR_Q[0], 0);
        assert!(NONLINEAR_Q.windows(2).all(|p| p[0] < p[1]));
        for (code, scale) in [(1, 1), (8, 8), (9, 10), (16, 24), (25, 64), (31, 112)] {
            assert_eq!(NONLINEAR_Q[code], scale);
        }
    }
    #[test]
    fn table_one_sign_and_eob_are_distinct_from_table_zero() {
        // B.15 prefix 10 represents (0,1); unlike B.14 it is not EOB.
        for (byte, value) in [(0x8c, 1), (0xac, -1)] {
            let data = [byte];
            let mut b = Bits { d: &data, i: 0 };
            assert_eq!(level_one(&mut b).unwrap(), Some((0, value)));
            assert_eq!(b.i, 3);
            assert_eq!(level_one(&mut b).unwrap(), None);
            assert_eq!(b.i, 7);
        }
        let mut b = Bits { d: &[0, 0x13], i: 0 };
        assert!(level_one(&mut b).is_err()); // missing sign
    }
    #[test]
    fn long_table_zero_code_takes_exactly_one_sign_bit() {
        // B.14: sixteen-bit 0x0013 is (run 1, level 15).
        for (byte, level_value) in [(0x40, 15), (0xc0, -15)] {
            let data = [0x00, 0x13, byte];
            let mut bits = Bits { d: &data, i: 0 };
            assert_eq!(level(&mut bits, true).unwrap(), Some((1, level_value)));
            assert_eq!(bits.i, 17);
            assert_eq!(level(&mut bits, true).unwrap(), None);
            assert_eq!(bits.i, 19);
        }
        let mut no_sign = Bits { d: &[0, 0x13], i: 0 };
        assert!(level(&mut no_sign, true).is_err());
        let mut impossible = Bits { d: &[0, 0, 0xff], i: 0 };
        assert!(level(&mut impossible, false).is_err());
    }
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
