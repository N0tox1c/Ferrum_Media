use crate::crc::{self, CRCREF_DEFAULT, CRCREF_EC2};
use crate::error::{Error, Result};
use crate::params::Parameters;
use crate::range::coder::RangeDecoder;
use crate::range::coder::{RangeEncoder, Termination};
use crate::range::state::StateTransition;

pub(crate) fn crcref_for_ec(ec: u32, version: u32) -> u32 {
    if ec == 2 && version >= 4 {
        CRCREF_EC2
    } else {
        CRCREF_DEFAULT
    }
}

pub(crate) fn parse(data: &[u8]) -> Result<Parameters> {
    if data.len() < 4 {
        return Err(Error::Truncated);
    }
    let mut dec = RangeDecoder::new(data, StateTransition::default_tables());
    let params = Parameters::read(&mut dec)?;

    match params.version {
        0 | 1 => {
            return Err(Error::InvalidBitstream(
                "Configuration Record requires version >= 3",
            ));
        }
        2 => return Err(Error::InvalidBitstream("FFV1 version 2 is reserved")),
        3 => {}
        4 => {
            #[cfg(not(feature = "v4"))]
            return Err(Error::Unsupported(
                "FFV1 version 4 (enable the `v4` feature)",
            ));
        }
        _ => return Err(Error::Unsupported("unknown FFV1 version")),
    }

    let crcref = crcref_for_ec(params.ec, params.version);
    if !crc::verify(data, crcref) {
        return Err(Error::CrcMismatch);
    }
    Ok(params)
}

pub(crate) fn write(params: &Parameters) -> Vec<u8> {
    let mut enc = RangeEncoder::new(StateTransition::default_tables());
    params.write(&mut enc);
    let mut bytes = enc.terminate(Termination::Closed);
    let crcref = crcref_for_ec(params.ec, params.version);
    let parity = crc::parity(&bytes, crcref);
    bytes.extend_from_slice(&parity);
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    const FFMPEG_RECORD: [u8; 42] = [
        0x56, 0x2b, 0x84, 0xd1, 0x9c, 0x05, 0x2f, 0x41, 0x3c, 0x60, 0x26, 0xe9, 0x5c, 0x37, 0x6f,
        0x5d, 0x1b, 0x76, 0x97, 0x9d, 0x3a, 0xc9, 0xc4, 0x20, 0x43, 0x1e, 0x8b, 0x9f, 0x55, 0x20,
        0x51, 0x2f, 0x4e, 0xf8, 0xa1, 0x68, 0x3b, 0x9b, 0x17, 0x13, 0x7c, 0x03,
    ];

    #[test]
    fn parses_real_record_and_checks_crc() {
        let p = parse(&FFMPEG_RECORD).expect("parse");
        assert_eq!(p.version, 3);
        assert_eq!(p.num_h_slices * p.num_v_slices, 4);
    }

    #[test]
    fn detects_crc_corruption() {
        let mut bad = FFMPEG_RECORD;
        bad[20] ^= 0x40;
        assert!(parse(&bad).is_err());
    }

    #[test]
    fn write_then_parse_round_trips() {
        let p = parse(&FFMPEG_RECORD).expect("parse");
        let bytes = write(&p);
        let p2 = parse(&bytes).expect("re-parse");
        assert_eq!(p, p2);
        assert!(crc::verify(&bytes, crcref_for_ec(p.ec, p.version)));
    }

    #[test]
    fn rejects_short_record() {
        assert_eq!(parse(&[0u8; 3]), Err(Error::Truncated));
    }
}
