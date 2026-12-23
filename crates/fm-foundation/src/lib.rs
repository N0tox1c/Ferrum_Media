#![forbid(unsafe_code)]
use std::{fmt, str::FromStr};

/// Expected/observed SHA256 digest of reference data, not a signature.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct Digest([u8; 32]);
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct InvalidDigest;

fn nibble(x: u8) -> Option<u8> {
    match x {
        b'0'..=b'9' => Some(x - b'0'),
        b'a'..=b'f' => Some(x - b'a' + 10),
        b'A'..=b'F' => Some(x - b'A' + 10),
        _ => None,
    }
}
impl FromStr for Digest {
    type Err = InvalidDigest;
    fn from_str(s: &str) -> Result<Self, InvalidDigest> {
        if s.len() != 64 {
            return Err(InvalidDigest);
        }
        let mut bytes = [0; 32];
        for (dst, b) in bytes.iter_mut().zip(s.as_bytes().chunks_exact(2)) {
            *dst = (nibble(b[0]).ok_or(InvalidDigest)? << 4)
                | nibble(b[1]).ok_or(InvalidDigest)?;
        }
        Ok(Self(bytes))
    }
}
impl fmt::Display for Digest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for b in self.0 {
            write!(f, "{b:02x}")?;
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn normalizes() {
        let s = "A0B1".repeat(16);
        assert_eq!(s.parse::<Digest>().unwrap().to_string(), s.to_ascii_lowercase());
    }
    #[test]
    fn rejects_bad() {
        for s in [String::new(), "0".repeat(63), "0".repeat(65), "g".repeat(64), "é".repeat(32)] {
            assert_eq!(s.parse::<Digest>(), Err(InvalidDigest));
        }
    }
}

pub mod fixture;
