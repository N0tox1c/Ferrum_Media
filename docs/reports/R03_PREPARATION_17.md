# R03 Wave17 — mainstream codec profile breadth

Full R03 remains **OPEN**. This wave expands previously registered directions
rather than inflating direction counts; no new registered IDs.

## Implemented scope

- HEVC Main/Main10 bounded periodic closed-GOP IDR renewal, fixed repeated
  VPS/SPS/PPS, one reference, low delay, max 32 packets/epoch, exact visible
  cropped planes, monotonic timing/backpressure and drain. Four real x265
  clips, 54 pictures (15 IDR/39 P), 5,153,652 bytes exact; 21 rejection checks.
- HEVC Annex-B parser gains matching Main10 VPS/SPS, cropped fixed config,
  optional AUD and closed GOPs. Four real clips, 48 packets/12 keyframes,
  exact offsets, sizes, flags and payload at eight chunk widths against
  FFprobe 9.1; five separate negative invocations. No invented timing.
- VP9 Profile 2 10/12-bit YUV420p10LE/YUV420p12LE independently decoded key
  pictures and bounded 25fps persistent I/P. Each depth: nine positive groups,
  five negative checks, 46 pictures/33 P and 2,834,720 bytes exactly against
  independent libvpx-produced streams decoded with FFmpeg 9.1. Encoder
  remains 8-bit Profile 0; no general high-bit-depth conformance.
- FLAC native PCM24 mono/stereo, constant/verbatim/fixed prediction and Rice
  encode, constant/verbatim/fixed/LPC/Rice partitioned decode and stereo
  decorrelation, CRC; PCM16 retained. Eight comparison groups, 22,275 scalar
  samples exact each direction; 16 reference packets, depth confirmed by
  actual FFprobe. No native FLAC container claim.
- ALAC PCM24 mono/stereo, raw/escape and compressed frames, 0/1 shifted
  low byte reconstruction from reference, predictor/Rice or escape coding;
  PCM16 retained. Six groups, 12 packets each direction, 38,295 exact scalar
  samples per direction including eight reference packets with shifted
  low byte. No multi-element or native container support claim.
- MPEG-2 bounded progressive I pictures, both VLC tables, linear/nonlinear
  and all 31 legal macroblock quantizer scale updates. Fourteen comparisons,
  79,872 components, peak error 1; four zero-quantizer rejections. No
  interlaced DCT, alternate scan or P/B claim.
- PNG 16-bit Gray/RGB/RGBA, PGM Gray16 and PPM RGB48, both typed byte
  orders and canonical BE wire. 60 cross-read groups, 55,488 exact samples.
- BMP Gray8 uncompressed exact identity palette, signed height and padding.
  Eight cross-read groups, 2,328 pixel indices exact, verified all 256
  palette entries. No arbitrary palette, RLE or alpha claim.

No dependency or license changes. Prior 109 registry dependencies and nine
pristine local upstream patch archives pass verifier.

## Qualification

**PASS_BOUNDED_LINUX_SCOPE**: locked offline Rust 1.85.1, Linux x86_64.
Each debug and release profile: **326/326 Rust tests, 949/949 reference
and rejection scenarios** (741 grouped positive, 208 separately reported
rejections, plus nested checks not double-counted). 79 successful receipts:
test/build plus 77 checker invocations. Catalog 157 rows/149 mapped directions
unchanged; no frozen upstream denominator, broader profile coverage only.

Independent reviewer built separately, reran 326/326 tests and all nine
new checkers (122 positive groups and 40 separate rejections), verified all
6,254 source manifest paths and unchanged dependency graph. No outstanding
bounded-scope findings. R01/R02 source unchanged and their separate test suites
not rerun or newly claimed.

| Identity | SHA256 |
| --- | --- |
| Debug fixture | da6a288677050ab489e2287980031990ce81f6cb5652ec544d1c8368976dc94d |
| Release fixture | 4501b3087b8b4862a3c31f7ce6c159909946bc9e606f26712806e54f0ab95298 |
| Independent fixture | e028dea74da5b6d03a184b2c0b7a537ebcd137433f1e8bf6b2c55bae8a161289 |
| Source manifest (6,254 paths) | e11b3ea793c5cded2fa65f8580b02ecfdcc5dad164d93b8f9966208e4cc87968 |
| R03 Cargo.lock | cf746bd19627b8d79d8ca91892d0785d0db0badbc286674e357973d47be9e329 |

[Raw receipts and reference comparisons](evidence/R03_LINUX_WAVE17/).
Full release checker BLOCKED, zero verified gates, release_authorized=false.
Mandatory inventory, R01/R02 acceptance, remaining R03 operations/profiles,
containers, filters, devices, CLI/SDK/ABI and cross-platform/production
qualification remain open.
