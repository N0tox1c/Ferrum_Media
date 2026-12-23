//! Scalar PCM16 resampling on a zero-origin rational grid. For output k,
//! source position is exactly k * input_rate / output_rate. Linear is the
//! default; the optional finite windowed-sinc mode reduces aliasing when
//! downsampling. Neither mode claims libswresample parity.
use fm_core::cancellation::CancellationToken;
use fm_core::{ErrorKind, MediaError, Result};

/// Upper bound of the draft PCM16 WAV profile.
pub const MAX_SAMPLE_RATE: u32 = 384_000;

/// Deliberate algorithm selection; unsupported ratios never silently fall back.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ResampleMode {
    #[default]
    Linear,
    Bandlimited,
}

// Filter radius measured on the lower-rate sample grid. At most 384 input
// frames of lookahead or history, independent of stream length or chunking.
const LOBES: u32 = 24;
const MAX_DOWNSAMPLE: u32 = 16;
const RING_FRAMES: usize = (2 * LOBES * MAX_DOWNSAMPLE + 1) as usize;

/// Bandlimited supports downsampling at most 16:1; upsampling needs no
/// larger kernel and follows the ordinary rate and output-count limits.
pub fn validate_mode(mode: ResampleMode, input_rate: u32, output_rate: u32) -> Result<()> {
    output_frames(0, input_rate, output_rate)?;
    // Both rates are now <= 384000.
    if mode == ResampleMode::Bandlimited && input_rate > MAX_DOWNSAMPLE * output_rate {
        return Err(MediaError::new(ErrorKind::Unsupported,
            "bandlimited downsampling exceeds 16:1"));
    }
    Ok(())
}

/// Duration is N/input_rate; emit every output grid point strictly before it.
pub fn output_frames(input_frames: u64, input_rate: u32, output_rate: u32) -> Result<u64> {
    if input_rate == 0 || output_rate == 0 {
        return Err(MediaError::new(ErrorKind::InvalidData, "zero audio sample rate"));
    }
    if input_rate > MAX_SAMPLE_RATE || output_rate > MAX_SAMPLE_RATE {
        return Err(MediaError::new(ErrorKind::Unsupported, "audio rate exceeds draft profile"));
    }
    // A u64 count times a u32 rate fits within 96 unsigned bits.
    let product = u128::from(input_frames) * u128::from(output_rate);
    let count = product.div_ceil(u128::from(input_rate));
    u64::try_from(count).map_err(|_| MediaError::new(ErrorKind::Overflow,"resampled frame count exceeds u64"))
}

fn interpolate(left: i16, right: i16, phase: u32, rate: u32) -> i16 {
    // The weighted sum is < 2^48 in magnitude. Round the signed sample
    // value (not the delta) to nearest integer, with ties away from zero.
    let den = i64::from(rate);
    let frac = i64::from(phase);
    let sum = i64::from(left) * (den - frac) + i64::from(right) * frac;
    let magnitude = (sum.abs() + den / 2) / den;
    // Convex combination and rounding preserve the closed i16 range.
    (sum.signum() * magnitude) as i16
}

/// One successful read fills one entire interleaved mono/stereo sample frame;
/// one successful write accepts one frame. On success every declared source
/// frame has been read exactly once, including any downsampling tail. On
/// cancellation or I/O error a prefix may already have been consumed/written.
/// No flush/trailer/rollback or additional read past the declared count.
pub fn resample<F, G>(input_frames: u64, channels: u16, input_rate: u32, output_rate: u32,
                      token: &CancellationToken, mut read: F, mut write: G) -> Result<()>
where F: FnMut(&mut [i16]) -> Result<()>, G: FnMut(&[i16]) -> Result<()> {
    token.check()?;
    if !(1..=2).contains(&channels) {
        return Err(MediaError::new(ErrorKind::Unsupported, "resampling requires mono or stereo"));
    }
    let count = output_frames(input_frames, input_rate, output_rate)?;
    let channels = usize::from(channels);
    let den = u128::from(output_rate);
    let mut ring = [[0i16; 2]; 2];
    let mut consumed = 0u64;
    let mut output = [0i16; 2];
    for k in 0..count {
        let phase = u128::from(k) * u128::from(input_rate);
        // k < ceil(N*out/in) implies k*in/out < N; count > 0 implies N > 0.
        let left = (phase / den) as u64;
        let frac = (phase % den) as u32;
        let right = if frac != 0 && left < input_frames - 1 { left + 1 } else { left };
        while consumed <= right {
            token.check()?;
            read(&mut ring[(consumed & 1) as usize][..channels])?;
            consumed += 1; // right < input_frames <= u64::MAX
        }
        let a = &ring[(left & 1) as usize];
        let b = &ring[(right & 1) as usize];
        for lane in 0..channels {
            output[lane] = if left == right { a[lane] } else { interpolate(a[lane], b[lane], frac, output_rate) };
        }
        token.check()?;
        write(&output[..channels])?;
    }
    while consumed < input_frames {
        token.check()?;
        read(&mut ring[(consumed & 1) as usize][..channels])?;
        consumed += 1;
    }
    token.check()
}

/// Opt-in filtered path, with the same per-frame callback, consumption and
/// partial-output contract as `resample`. For equal rates both modes pass the
/// input through bit-exactly. Otherwise Bandlimited samples a centered,
/// Blackman-windowed sinc at the rational phase, using a cutoff at 94% of
/// the lower Nyquist frequency. Extend the first/last sample outside the
/// input, normalize each phase to unity DC gain, then round the sample to
/// nearest (ties away from zero) and saturate to i16. The kernel is centered
/// using lookahead, not padded with extra output frames. Only the fractional
/// part of the timestamp enters f64 (no long-stream phase drift).
///
/// Fixed summation order; floating trig is platform dependent. Allow one PCM
/// LSB relative to this scalar kernel, not arbitrary other resamplers.
/// No dither, brick-wall guarantee, SIMD, or libswresample parity claim.
pub fn resample_with_mode<F, G>(mode: ResampleMode, input_frames: u64, channels: u16,
    input_rate: u32, output_rate: u32, token: &CancellationToken, mut read: F, mut write: G,
) -> Result<()>
where F: FnMut(&mut [i16]) -> Result<()>, G: FnMut(&[i16]) -> Result<()> {
    if mode == ResampleMode::Linear || input_rate == output_rate {
        // The linear path checks token, channels, rates and output count.
        return resample(input_frames, channels, input_rate, output_rate, token, read, write);
    }
    token.check()?;
    if !(1..=2).contains(&channels) {
        return Err(MediaError::new(ErrorKind::Unsupported, "resampling requires mono or stereo"));
    }
    validate_mode(mode, input_rate, output_rate)?;
    let count = output_frames(input_frames, input_rate, output_rate)?;
    if count == 0 { return Ok(()); }

    let lanes = usize::from(channels);
    let scale = (f64::from(output_rate) / f64::from(input_rate)).min(1.0);
    // ceil(LOBES / scale), computed in integer arithmetic.
    let radius = (LOBES * input_rate.max(output_rate)).div_ceil(output_rate);
    let last = input_frames - 1;
    let mut ring = [[0_i16; 2]; RING_FRAMES];
    let mut consumed = 0u64;
    let den = u128::from(output_rate);
    for k in 0..count {
        token.check()?;
        let pos = u128::from(k) * u128::from(input_rate);
        let base = (pos / den) as u64; // strictly below input_frames
        let frac = ((pos % den) as u32) as f64 / f64::from(output_rate);
        let through = base.saturating_add(u64::from(radius)).min(last);
        while consumed <= through {
            token.check()?;
            read(&mut ring[(consumed % RING_FRAMES as u64) as usize][..lanes])?;
            consumed += 1; // through <= input_frames - 1 < u64::MAX
        }
        let mut sum = [0.0; 2];
        let mut gain = 0.0;
        // The oldest required index is at least through - 2*radius; the
        // fixed ring keeps it even at maximum downsampling and across wrap.
        let r = i64::from(radius);
        for offset in -r..=r {
            let dist = (offset as f64 - frac) * scale;
            if dist.abs() >= f64::from(LOBES) { continue; }
            let a = std::f64::consts::PI * 0.94 * dist;
            let sinc = if a == 0.0 { 1.0 } else { a.sin() / a };
            let b = std::f64::consts::PI * dist / f64::from(LOBES);
            let weight = sinc * (0.42 + 0.5 * b.cos() + 0.08 * (2.0*b).cos());
            gain += weight;
            let ix = base.saturating_add_signed(offset).min(last);
            let frame = ring[(ix % RING_FRAMES as u64) as usize];
            for lane in 0..lanes { sum[lane] += weight * f64::from(frame[lane]); }
        }
        if !gain.is_finite() || gain <= 0.0 {
            return Err(MediaError::new(ErrorKind::Internal, "invalid resampler gain"));
        }
        let mut y = [0_i16; 2];
        for lane in 0..lanes {
            y[lane] = (sum[lane] / gain).round()
                .clamp(f64::from(i16::MIN), f64::from(i16::MAX)) as i16;
        }
        token.check()?;
        write(&y[..lanes])?;
    }
    while consumed < input_frames {
        token.check()?;
        read(&mut ring[(consumed % RING_FRAMES as u64) as usize][..lanes])?;
        consumed += 1;
    }
    token.check()
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_core::cancellation::CancellationSource;
    fn run(src: &[i16], c: u16, ir: u32, or: u32) -> Vec<i16> {
        let ch=usize::from(c);
        assert_eq!(src.len()%ch,0);
        let mut i=0;
        let mut out=Vec::new();
        resample((src.len()/ch) as u64,c,ir,or,&CancellationSource::new(None).token(),
            |x|{x.copy_from_slice(&src[i..i+ch]); i+=ch; Ok(())},
            |x|{out.extend_from_slice(x); Ok(())}).unwrap();
        assert_eq!(i,src.len()); out
    }
    #[test]
    fn exact_count_and_invalid_or_overflow_rates() {
        assert_eq!(output_frames(0,48000,44100),Ok(0));
        assert_eq!(output_frames(5,3,2),Ok(4));
        assert_eq!(output_frames(u64::MAX,MAX_SAMPLE_RATE,MAX_SAMPLE_RATE),Ok(u64::MAX));
        assert_eq!(output_frames(u64::MAX,1,2).unwrap_err().kind,ErrorKind::Overflow);
        assert_eq!(output_frames(0,0,2).unwrap_err().kind,ErrorKind::InvalidData);
        assert_eq!(output_frames(3,2,0).unwrap_err().kind,ErrorKind::InvalidData);
        assert_eq!(output_frames(0,MAX_SAMPLE_RATE+1,1).unwrap_err().kind,ErrorKind::Unsupported);
        assert_eq!(output_frames(0,1,MAX_SAMPLE_RATE+1).unwrap_err().kind,ErrorKind::Unsupported);
        for c in [0,3] {
            assert_eq!(resample(0,c,1,1,&CancellationSource::new(None).token(),|_|panic!(),|_|panic!()).unwrap_err().kind,ErrorKind::Unsupported);
        }
    }
    #[test]
    fn identity_downsample_and_discarded_tail() {
        let stereo=[i16::MIN,i16::MAX,67,-101,57,-200,111,999];
        assert_eq!(run(&stereo,2,48000,48000).as_slice(),&stereo);
        assert_eq!(run(&stereo,2,16,1),vec![i16::MIN,i16::MAX]);
        assert_eq!(run(&[0,10,20,30,40],1,3,2),vec![0,15,30,40]);
        assert!(run(&[],1,1,2).is_empty());
    }
    #[test]
    fn upsample_stereo_ties_and_endpoint_hold() {
        assert_eq!(run(&[-1,0,0,1],2,1,2),vec![-1,0,-1,1,0,1,0,1]);
        assert_eq!(run(&[i16::MIN,i16::MAX],1,1,2),vec![i16::MIN,-1,i16::MAX,i16::MAX]);
        assert_eq!(run(&[7],1,1,3),vec![7;3]);
    }
    #[test]
    fn cancellation_after_read_prevents_write_and_io_errors_propagate() {
        let s=CancellationSource::new(None); let t=s.token();
        let err=resample(3,1,1,1,&t,|x|{x[0]=1;s.cancel();Ok(())},|_|panic!()).unwrap_err();
        assert_eq!(err.kind,ErrorKind::Cancelled);
        let t=CancellationSource::new(None).token();
        let mut n=0;
        let e=resample(4,1,4,1,&t,|_|{n+=1; if n==3 {Err(MediaError::new(ErrorKind::Io,"tail read"))} else {Ok(())}},|_|Ok(())).unwrap_err();
        assert_eq!(e.message,"tail read"); assert_eq!(n,3);
        let mut n=0;
        let e=resample(4,1,1,1,&t,|_|{n+=1; Ok(())},|_|Err(MediaError::new(ErrorKind::Io,"write"))).unwrap_err();
        assert_eq!(e.message,"write"); assert_eq!(n,1);
    }
}

#[cfg(test)]
mod quality_tests {
    use super::*;
    use fm_core::cancellation::CancellationSource;
    use std::cell::Cell;

    // Arbitrary frame-aligned upstream blocks. Expect exactly the declared
    // input consumed and ceil(N*out/in) complete frames delivered.
    fn render(src: &[i16], lanes: usize, ir: u32, or: u32, block: usize) -> Vec<i16> {
        assert_eq!(src.len() % lanes, 0);
        let mut blocks = src.chunks(block * lanes);
        let mut rest = &[][..];
        let mut out = Vec::new();
        resample_with_mode(ResampleMode::Bandlimited, (src.len()/lanes) as u64,
            lanes as u16, ir, or, &CancellationSource::new(None).token(),
            |x| {
                if rest.is_empty() { rest = blocks.next().expect("read past declared input"); }
                let (frame, tail) = rest.split_at(lanes);
                x.copy_from_slice(frame);
                rest = tail;
                Ok(())
            },
            |x| { assert_eq!(x.len(), lanes); out.extend_from_slice(x); Ok(()) }
        ).unwrap();
        assert!(rest.is_empty() && blocks.next().is_none());
        let n = (src.len()/lanes) as u64;
        assert_eq!((out.len()/lanes) as u64, (n * u64::from(or)).div_ceil(u64::from(ir)));
        out
    }

    #[test]
    fn preflight_ratio_rate_count_and_empty() {
        let q = ResampleMode::Bandlimited;
        assert_eq!(ResampleMode::default(), ResampleMode::Linear);
        assert!(validate_mode(q, 384000, 24000).is_ok());
        assert_eq!(validate_mode(q, 384000, 23999).unwrap_err().kind, ErrorKind::Unsupported);
        assert!(validate_mode(ResampleMode::Linear, 384000, 1).is_ok());
        assert!(validate_mode(q, 1, 384000).is_ok());
        for (n, ch, ir, or, expected) in [(0,1,16,0,ErrorKind::InvalidData),
            (0,1,17,1,ErrorKind::Unsupported), (1,3,2,1,ErrorKind::Unsupported),
            (u64::MAX,1,1,2,ErrorKind::Overflow), (1,1,384001,32000,ErrorKind::Unsupported)] {
            let r = resample_with_mode(q,n,ch,ir,or,&CancellationSource::new(None).token(),
                |_| panic!("unexpected read"), |_| panic!("unexpected write"));
            assert_eq!(r.unwrap_err().kind, expected);
        }
        assert!(render(&[], 2, 44100, 48000, 1).is_empty());
    }

    #[test]
    fn normalized_dc_at_both_boundaries_and_extreme_lanes() {
        for (ir, or) in [(48000,44100),(44100,48000),(16,1),(3,7)] {
            for n in [1,3,67,513] {
                let src = [i16::MIN, i16::MAX].repeat(n);
                let out = render(&src,2,ir,or,7);
                assert!(out.chunks_exact(2).all(|s| s == [i16::MIN, i16::MAX]));
                let src = [-8133,1726].repeat(n);
                let out = render(&src,2,ir,or,19);
                assert!(out.chunks_exact(2).all(|s| s == [-8133,1726]));
            }
        }
    }

    #[test]
    fn variable_blocks_and_identity_are_bit_exact() {
        let src: Vec<_> = (0_i64..3106).map(|i| (i*22807+28573) as i16).collect();
        assert_eq!(render(&src,2,48000,48000,11), src);
        for (ir,or) in [(48000,44100),(44100,48000),(384000,24000)] {
            let baseline=render(&src,2,ir,or,1);
            for block in [7,20,129,480] {
                assert_eq!(render(&src,2,ir,or,block), baseline);
            }
        }
    }

    #[test]
    fn passband_and_folded_stopband_are_separate() {
        use std::f64::consts::TAU;
        // A 12 kHz tone sampled naively at 16 kHz folds to a loud 4 kHz
        // signal. Verify attenuation without muting the independent 1 kHz lane.
        // Include nonintegral phases and the supported maximum decimation.
        for (ir,or) in [(48000,16000),(44100,16000),(256000,16000)] {
            let tone = |i: u32, rate: u32, freq: u32| {
                (16000.0 * (TAU * f64::from(freq) * f64::from(i) / f64::from(rate)).sin())
                    .round() as i16
            };
            let src: Vec<_> = (0..ir/8).flat_map(|i| [tone(i,ir,1000),tone(i,ir,12000)]).collect();
            let out=render(&src,2,ir,or,23);
            let mut max_err = 0;
            let mut max_alias = 0;
            for k in 32..out.len()/2-32 {
                max_err=max_err.max((i32::from(out[k*2])-i32::from(tone(k as u32,or,1000))).abs());
                max_alias=max_alias.max(i32::from(out[k*2+1]).abs());
            }
            assert!(max_err<=4 && max_alias<=4, "{ir}->{or}: error={max_err}, alias={max_alias}");
        }
    }

    #[test]
    fn read_ahead_is_bounded_and_cancel_propagates_on_read_or_write() {
        let source = CancellationSource::new(None);
        let n = Cell::new(0);
        let err=resample_with_mode(ResampleMode::Bandlimited,10000,1,384000,24000,&source.token(),
            |_| { n.set(n.get()+1); Ok(()) },
            |_| { assert_eq!(n.get(),385); source.cancel(); Ok(()) }).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Cancelled);
        assert_eq!(n.get(),385);
        let source = CancellationSource::new(None);
        let mut read = 0;
        let err=resample_with_mode(ResampleMode::Bandlimited,300,1,44100,48000,&source.token(),
            |_| { read+=1; if read == 8 {source.cancel();} Ok(()) },
            |_| panic!("unexpected write after cancelled read")).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Cancelled);
        assert_eq!(read,8);
    }
}
