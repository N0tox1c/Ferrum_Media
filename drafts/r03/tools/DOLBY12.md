# A/52 packet profiles (Wave12)

All four operations use native Rust through the Ferrum registry. FFmpeg and
ffprobe are external test programs only.

| Operation | Exact profile |
|---|---|
| AC-3 decode | bsid 8; mono 1/0 or stereo 2/0, no LFE; one aligned complete syncframe, 48 kHz, strict CRC1/CRC2 |
| E-AC-3 decode | bsid 16; independent substream ID 0, six audio blocks, mono or stereo, no LFE; complete syncframe, 48 kHz, strict CRC2 |
| AC-3 encode | 48 kHz **mono only**, fixed 384 kbit/s S16LE, standard AC-3 |
| E-AC-3 encode | 48 kHz mono/stereo, fixed 384 kbit/s S16LE, six blocks with Adaptive Hybrid Transform enabled |

Inputs contain no extradata. A coded PCM block is always 1,536 samples per
channel. Decoder output uses interleaved F32LE converted from S16 precision.
Unsupported channel configurations, switched sample rates, concatenated frames,
truncation, CRC failure and unsupported timestamps do not silently fall back.
No transport discovery, AC-3 stereo encoding, 5.1/7.1, Atmos rendering,
decoder downmix or general Dolby certification is claimed.

Encoder submissions require full, continuous, timestamped PCM blocks. The
first coded PTS is 256 samples before the input PTS. Draining emits a final
syncframe with 1,280 samples of trailing padding. SkipSamplesV1 communicates
both bounds. Decoder frames retain this metadata without silently trimming or
changing their coded PTS/duration; an audible player must apply it once.

## Quality and regression

Run `check_dolby12.py --help` for the required binary paths and SHA-256
pins. The checker uses FFmpeg 9.1 in both directions. Each active channel
must meet the fixed SNR floor (40 dB for differential decoding, 25 dB for
cross-decoded encoding, using actual source-signal RMS rather than peak
full-scale). Only the declared delay/trim is used; there is no best-lag,
gain fitting, discarded onset, or deletion of a failing stereo lane.
The encoder's coded duration, PTS, trim, raw packet boundaries and channel
count are checked independently. The scope is finite and corpus-specific.

The original base encoder clipped reused exponent groups. The bounded
backport and source provenance are documented under `patches/oxideav-ac3`.
The patched stereo candidate still failed the stereo chirp case; stereo
base AC-3 encoding therefore remains disabled. E-AC-3 is a different
bitstream and uses the separately verified AHT route.
