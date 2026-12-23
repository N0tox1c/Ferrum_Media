//! Deterministic qualification fixtures only; this is not a media muxer.
use std::io::{self, ErrorKind};

pub const MAX_FRAMES: u32 = 1_000_000;

/// Canonical RIFF/WAVE PCM16LE fixture. Empty audio (zero frames) is valid.
pub fn pcm_wav(rate: u32, channels: u16, frames: u32) -> io::Result<Vec<u8>> {
    if !(8000..=192000).contains(&rate) {
        return Err(io::Error::new(ErrorKind::InvalidInput, "rate must be 8000..=192000"));
    }
    if !matches!(channels, 1 | 2) {
        return Err(io::Error::new(ErrorKind::InvalidInput, "channels must be 1 or 2"));
    }
    if frames > MAX_FRAMES {
        return Err(io::Error::new(ErrorKind::InvalidInput, "maximum is 1000000 frames"));
    }
    // With these bounds, align <= 4, data_len <= 4_000_000 and byte_rate <= 768_000.
    let align = channels * 2;
    let data_len = frames * u32::from(align);
    let total = usize::try_from(44 + data_len).map_err(|_| io::Error::new(ErrorKind::InvalidInput, "fixture does not fit address space"))?;
    let mut out = Vec::new();
    out.try_reserve_exact(total).map_err(|_| io::Error::new(ErrorKind::OutOfMemory, "fixture allocation failed"))?;
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * u32::from(align)).to_le_bytes());
    out.extend_from_slice(&align.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for i in 0..frames {
        out.extend_from_slice(&((257 * i + 1) as u16).to_le_bytes());
        if channels == 2 {
            out.extend_from_slice(&((911 * i + 1000) as u16).to_le_bytes());
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn golden_stereo_header_and_interleaving() {
        let expected = b"RIFF\x2c\0\0\0WAVEfmt \x10\0\0\0\x01\0\x02\0\x40\x1f\0\0\0\x7d\0\0\x04\0\x10\0data\x08\0\0\0\x01\0\xe8\x03\x02\x01\x77\x07";
        assert_eq!(pcm_wav(8000, 2, 2).unwrap().as_slice(), &expected[..]);
    }
    #[test]
    fn mono_empty_and_sign_transition() {
        let empty = pcm_wav(8000, 1, 0).unwrap();
        assert_eq!(empty.len(), 44);
        assert_eq!(&empty[40..], &[0; 4]);
        let mono = pcm_wav(48000, 1, 129).unwrap();
        assert_eq!(&mono[22..24], &[1, 0]);
        assert_eq!(&mono[32..34], &[2, 0]);
        assert_eq!(mono.len(), 44 + 129 * 2);
        assert_eq!(&mono[44..48], &[1, 0, 2, 1]);
        assert_eq!(&mono[44 + 128 * 2..], &[129, 128]);
    }
    #[test]
    fn rejects_out_of_bounds_before_allocating() {
        for (rate, ch, frames) in [(7999,1,1),(192001,1,1),(8000,0,1),(8000,3,1),(8000,2,MAX_FRAMES+1),(8000,2,u32::MAX)] {
            assert_eq!(pcm_wav(rate,ch,frames).unwrap_err().kind(), ErrorKind::InvalidInput);
        }
        assert_eq!(pcm_wav(192000, 2, MAX_FRAMES).unwrap().len(), 4_000_044);
    }
}
