# Ferrum Media R03 — isolated native codec wave 01

Separate development workspace, ADR-013. The production workspace and
R00–R12 gate graph are unchanged. Existing R01/R02 evidence is preserved.
The user-requested FULL R03 is much larger than this first wave.

## Actual implementation scope

* Seven direct packed mono/stereo PCM formats: U8, S16LE, S16BE, S24LE,
  S32LE, F32LE, F64LE. Native typed encode/decode, exact lane bits and
  explicit timestamp/count, zero-copy immutable decode, bounded encode copy.
  Native 24-bit lanes are intentional rather than FFmpeg's intermediate
  32-bit sample layout. No implicit PCM format conversion.
* G.711 A-law and μ-law native encode/decode with explicit quantization
  policy, not an external wrapper.
* Native IMA ADPCM WAV block **decoder only**, mono/stereo, one complete
  4-bit WAV block per packet, initial predictor and correct channel groups.
* Bounded fixed-size packed PCM parser with partial-byte staging,
  exact durations/optional PTS anchor, explicit backpressure/reset.
* MPEG-4 AAC-LC ADTS (CRC absent, one raw_data_block, mono/stereo)
  framing and executable aac_adtstoasc BSF, preserves payload bytes and
  returns explicit ASC on first configuration of each epoch.
  No AAC audio decode/encode, CRC/PCE/multiple blocks or implicit resync.

The native codec catalog contains 19 executable directions. BSF is separate
from codec factories; raw PCM framing is an SDK function, not an invented
FFmpeg registration. AAC parser/BSF are a narrow operation subset.

## Qualification

Use installed pinned Rust 1.85.1, no network:
```sh
cargo test --locked --offline
cargo build --locked --offline --bins
```

`fm-codec-fixture` is a one-block qualification driver, not a released
ffmpeg CLI. It invokes the actual shared native registry and typed guards.
Examples:
```sh
fm-codec-fixture catalog
fm-codec-fixture decode pcm_s24le 48000 2 < block.s24le > lanes.s24le
fm-codec-fixture encode pcm_mulaw 8000 1 < samples.s16le > block.mulaw
fm-codec-fixture adts-strip < single.adts > asc-and-payload.raw
```
For the last command, stdout contains the two ASC bytes followed by raw
AAC payload. This is a fixture convention, not a container.

The independent checker requires hash-pinned actual candidate and upstream
9.1 binaries, with no external FFmpeg in native runtime:
```sh
python3 tools/check_wave01.py --candidate /path/fm-codec-fixture --candidate-sha <sha256> \
  --ffmpeg /path/reference/ffmpeg --ffmpeg-sha <sha256> \
  --ffprobe /path/reference/ffprobe --ffprobe-sha <sha256>
```

Many other PCM representations, compressed audio, video, image,
subtitle/data codecs, parser profiles and BSFs remain unimplemented.
Static source observations are not the release denominator. R03 formal
gate remains OPEN pending full mandatory rows and accepted prerequisites.

## Wave 02: native video and images

Added actual Rawvideo Encode/Decode (36 existing host storage layouts),
binary PGM/P5 and PPM/P6, Windows BMP24 and QOI sRGB/BT.709 RGB/RGBA,
and narrow H264 AVCC→Annex B BSF (not H264 audio/video decoding).
The fixture binary additionally accepts:

```sh
fm-codec-fixture video-encode qoi rgba 128 64 < pixels.rgba > image.qoi
fm-codec-fixture video-decode bmp bgr24 128 64 < image.bmp > pixels.bgr
fm-codec-fixture video-decode rawvideo yuv420p 5 3 < frame.yuv > pixels.yuv
```

H264 qualification input uses a four-byte big-endian avcC byte count,
then avcC configuration and one complete length-prefixed access unit.
The restricted profile rejects unsupported SEI types and parameter changes.
The separate check_wave02.py applies actual FFmpeg 9.1 as an oracle, with
optional local x264-enabled fixture generator (not used by runtime).
See docs/reports/R03_PREPARATION_02.md. Formal R03 not DONE.

## Wave 03: compressed PNG, FLAC frames, IMA WAV encode

Native zlib/DEFLATE, 8-bit noninterlaced PNG, PCM16 mono/stereo FLAC
frame coding and independent IMA WAV block encode added. Fixture CLI
examples (one bounded frame/block):
```sh
fm-codec-fixture video-encode png rgb24 64 48 < pixels.rgb > image.png
fm-codec-fixture flac-encode 44100 2 0 < frame.s16le > coded.flac-frame
fm-codec-fixture flac-decode 44100 2 1024 0 < coded.flac-frame > frame.s16le
fm-codec-fixture encode adpcm_ima_wav 8000 1 < samples.s16le > block.ima
```
FLAC frame decode parameters include exact sample count and sample-clock
PTS supplied by demuxer. Fixture STREAMINFO/container wrapping is outside
product codec. For PNG comparisons the separate optional `--png-ffmpeg`
and `--png-ffmpeg-sha` select signed-source FFmpeg 9.1 zlib profile;
base profile never claimed PNG support.
See docs/reports/R03_PREPARATION_03.md. Gate still OPEN.

## Wave 04: legacy image/audio and HEVC framing

Actual native MS ADPCM WAV codec, Targa raw/RLE, opaque still GIF LZW,
baseline TIFF/PackBits, and restricted HEVC hvcC→Annex B filter added.
GIF exact palette only (up to 256 opaque colors); TIFF fixed nominal
density and supported row order; HEVC not a decoder/encoder. The fixture
supports `encode/decode adpcm_ms RATE CHANNELS`, `video-encode/video-decode
targa|gif|tiff PIXEL WIDTH HEIGHT`, and `hevc-bsf` with 4-byte BE
configuration length + hvcC + one complete AU. See
docs/reports/R03_PREPARATION_04.md. Linux debug/release each 117 tests and
85 differential cases PASS. Formal R03 remains OPEN.
