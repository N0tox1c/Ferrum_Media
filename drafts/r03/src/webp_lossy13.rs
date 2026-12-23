//! Simple, single-chunk lossy WebP → native Y, Cb, Cr planes. The decoder
//! returns the actual VP8 samples (no RGB conversion or chroma resampling).
//! Extended/animated WebP, alpha, metadata and interframes are not supported.
use crate::video::VideoShape;
use fm_core::{ErrorKind, MediaError, Result};

pub fn supported(shape: VideoShape) -> bool {
    crate::vp8_decode11::supported(shape)
}

fn packet(data: &[u8]) -> Result<&[u8]> {
    let bad = |msg| MediaError::new(ErrorKind::InvalidData, msg);
    if data.len() > (4 << 20) + 20 {
        return Err(MediaError::new(
            ErrorKind::ResourceLimit,
            "WebP VP8 input limit",
        ));
    }
    let header = data
        .get(..20)
        .ok_or_else(|| bad("WebP short RIFF header"))?;
    if &header[..4] != b"RIFF" || &header[8..12] != b"WEBP" {
        return Err(bad("WebP RIFF signature"));
    }
    let le = |p: &[u8]| u32::from_le_bytes([p[0], p[1], p[2], p[3]]) as usize;
    if le(&header[4..8]) != data.len() - 8 {
        return Err(bad("WebP RIFF size mismatch"));
    }
    if &header[12..16] != b"VP8 " {
        return Err(MediaError::new(
            ErrorKind::Unsupported,
            "WebP simple lossy VP8 only",
        ));
    }
    let n = le(&header[16..20]);
    if n < 10 || n.checked_add(n & 1) != Some(data.len() - 20) {
        return Err(bad("WebP VP8 chunk extent mismatch"));
    }
    if n & 1 != 0 && data.last() != Some(&0) {
        return Err(bad("WebP nonzero padding"));
    }
    // The first keyframe Boolean (color_space) splits the initial range at
    // 128. Reject its reserved value rather than attaching BT.601 to it.
    if n > 10 && data[30] & 128 != 0 {
        return Err(MediaError::new(
            ErrorKind::Unsupported,
            "WebP reserved VP8 color space",
        ));
    }
    Ok(&data[20..20 + n])
}

pub fn decode(data: &[u8], shape: VideoShape) -> Result<Vec<u8>> {
    crate::vp8_decode11::decode(packet(data)?, shape)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn wrap(n: usize) -> Vec<u8> {
        let mut b = b"RIFF\0\0\0\0WEBPVP8 \0\0\0\0".to_vec();
        b.resize(20 + n + n % 2, 0);
        let size = (b.len() - 8) as u32;
        b[4..8].copy_from_slice(&size.to_le_bytes());
        b[16..20].copy_from_slice(&(n as u32).to_le_bytes());
        b
    }
    #[test]
    fn one_padded_chunk_only() {
        for n in [10, 11, 100] {
            let b = wrap(n);
            assert_eq!(packet(&b).unwrap().len(), n);
            for i in 0..b.len() {
                assert!(packet(&b[..i]).is_err());
            }
        }
        let mut odd = wrap(11);
        *odd.last_mut().unwrap() = 1;
        assert!(packet(&odd).is_err());
        let mut huge = wrap(12);
        huge[16..20].fill(255);
        assert!(packet(&huge).is_err());
        let mut reserved = wrap(12);
        reserved[30] = 128;
        assert!(packet(&reserved).is_err());
        let mut ext = wrap(12);
        ext[12..16].copy_from_slice(b"VP8X");
        assert!(packet(&ext).is_err());
    }
}
