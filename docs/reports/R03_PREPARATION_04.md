# R03 legacy image/audio/HEVC framing wave 04

ADR-013 isolated development remains unchanged. Prior native R01/R02
source and the gate graph are unchanged. R00 PARTIAL; R01/R02/R03 OPEN.
Native product runtime never invokes FFmpeg; the pinned signed-source
reference binaries are qualification-only.

## Source additions

- **Microsoft ADPCM WAV** NativeRust D/E, mono/stereo, one complete
  4-bit WAV block, standard seven predictors. Header/shape/timing and
  payload bounds checked. Encoder chooses predictor/delta, greedy
  reconstruction-error nibble. It is lossy; decoded samples of a given
  block are compared to reference, NOT original PCM losslessness or
  equality of different lossy encoder outputs. Independent stress
  evaluation found adaptive-step ceiling behavior, reproduced
  INT32_MAX/768 precisely via neighboring-boundary black-box probes,
  then corrected and regression-tested.
- **Targa** Gray8/Bgr24/Bgra8 raw and RLE; exact all four storage
  orientations, bounded 128-pixel packets and canonical encoder,
  strict exact footer and unsupported paletted/highcolor/placement/
  metadata rejection. Chosen raw/RLE representation need not match
  FFmpeg's bytes, decoded pixels must match.
- **GIF** native palette and LZW, single full-frame opaque RGB/RGBA
  (up to 256 exact colors), global/local palette and interlace decoding.
  Explicitly no lossy palette quantization, transparent animation,
  nontrivial timing/disposal or arbitrary extensions. A strictly
  bounded inert padding case from FFmpeg (one zero byte immediately
  after byte-aligned high-width end code, including split subblock)
  is handled and tested; other trailing payload remains rejected.
- **TIFF** baseline one-page Gray8/RGB24, endian II/MM, explicit bounded
  strips, uncompressed or PackBits, canonical little-endian encoder
  choosing compression only when smaller. Fixed nominal 72 DPI profile
  or absent density on decode, reject other density/metadata, palettes,
  orientation beyond top-left and tiled/multipage/extended variants.
- **HEVC hvcC→Annex B** executable R01-packet-scoped BSF, one ordinary
  Main 8-bit 4:2:0 layer/AU/slice, linked immutable VPS/SPS/PPS, lengths
  1/2/4, no unsupported multilayer/config change/dependent SEI,
  canonical start codes and IRAP parameter-set injection. It is a
  framing transform, NOT HEVC encode/decode or universal conformance.

8 new actual codec directions (MS ADPCM, Targa, GIF, TIFF all D/E).
Total **42 executable codec directions**. Three executable narrow BSFs
(AAC ADTS→ASC, H264 and HEVC MP4→Annex B), one narrow AAC parser subset
and fixed PCM SDK framing. Not every FFmpeg row is covered.

## Linux actual evidence

Rust 1.85.1, x86_64 GNU:
- 117/117 tests in each debug/release, zero failed/ignored/filtered.
- 85/85 actual reference differential cases in each build
  (21 wave01 + 42 wave02 + 12 wave03 + 10 wave04). All prior waves
  re-executed, not just historical PASS. Source manifest pre/post matches.
- Wave04: 3 Targa pixel profiles, 2 TIFF profiles, opaque still GIF
  including large 257x257 with dictionary transitions, MS ADPCM mono/
  stereo bidirectional reconstruction and extreme adaptation, real
  HEVC 3 AU normalized 9 NAL and 18,432 reference-decoded bytes.
- Additional independent HEVC 4 AU/10 NAL and 24,576 bytes identical
  after reference decoding; fixture generator system x265/FFmpeg 7.1.6
  only produces source test video, oracle is pinned FFmpeg 9.1.
- Additional MS ADPCM 6 bidirectional fixtures, all 5,928 reconstructed
  sample values in each direction equal 9.1; 14 hand-crafted predictor
  cases and overload/neighboring-bound threshold probes. The original
  mismatch (41 samples) became exact 128 samples after bounded step fix.
- Additional GIF LZW 12-bit dictionary growth and repeated reset,
  independent FFmpeg/Pillow cross-read; Targa 24 and TIFF 48 directional
  pixel comparisons. No compressed-bits parity claim for these formats.
- User-facing current candidate is actual native catalog fixture, not a
  production ffmpeg-compatible CLI. Windows/macOS/iOS/Android NOT_RUN.

Candidate SHA-256:
debug f5e6e65596e45d852275366553d50159bf85541c02ebc0e693d6264d99e6a96c
release 348a6c787404c60230b37b36bcab8393698cc11b6e363dab2b3e1ff9e184ce37
Reference baseline and PNG diagnostic profile hashes unchanged.
All raw logs and agent evidence under evidence/R03_LINUX_WAVE04;
R03_WAVE04_DIAGNOSTIC_COVERAGE.json maps current rows to actual
static signed-source observations, not the frozen reference denominator.

Independent final review matched all 74 source/tool/manifest hashes and
117 exact authored test identifiers. Both final test binaries independently
rerun; 85 cases per profile confirmed. MS extreme clamp independently
verified on 60 additional mono/stereo blocks and all 7 predictors; GIF
padding/large LZW and HEVC normalized payload/decoded pixels confirmed.
No new scoped P0–P2 findings. Full R03 is still not implemented/qualified.

## Remaining work

All unlisted codec directions, variants (including animated GIF, compressed
TIFF families, full AVC/HEVC video coding), remaining parsing and BSFs are
OPEN. No acceptance gate changes. R03 cannot be DONE independent of
R00/R01/R02 acceptance until its complete mandatory implementation exists.
