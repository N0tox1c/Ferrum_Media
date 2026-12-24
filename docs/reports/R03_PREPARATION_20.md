# R03 Wave20 — registered MPEG streaming and native codec profiles

Full R03 remains **OPEN**. Linux bounded isolated draft qualification only.

## Implementation scope

- AVC Main/High CABAC explicit weighted P with one active reference,
  low delay, bounded denominator 0..7, explicit weights/offsets -128..127.
  Six actual x264 fading sequences, 108 pictures, 92 independently trace-
  confirmed explicit luma flags, 5,729,544 visible bytes exactly match
  FFmpeg 9.1. 24 negative cases. No B reorder, multislice or adaptive
  marking claim. Prior fixture expecting weighted-P rejection now
  checks weighted two-slice rejection; scoped Baseline regression retained.
- AV1 Main monochrome Gray8 limited range, still and bounded 25fps I/P
  decode/encode. Eight libaom groups: 31 pictures/21 P, 225,000 bytes
  exactly match independent libdav1d; eight rav1e encode groups
  reconstruct 225,000 bytes exactly native versus reference, max source
  peak 10 and RMS 1.366232. Four separate rejects.
- AV1 Professional still and low-delay I/P encode, 10-bit YUV422p10LE,
  12-bit YUV420p12LE and YUV444p12LE. Each eight positive groups,
  31 pictures/21 P, four separate rejects. Reference-only reconstruction
  validated via FFprobe profile/layout and independent libdav1d:
  450,000 scalar values (peak 74/RMS 4.95447), 337,500 values
  (peak 154/RMS 16.57745), and 675,000 values (peak 788/RMS 25.91305),
  respectively, in native depth units; fixture thresholds scale by
  bit depth. Total 93 pictures/63 P, 1,462,500 lane comparisons.
  Native Professional decode is not claimed.
- MPEG1/2 registered persistent native decode providers for explicit
  25fps, macroblock-aligned low-delay I/P profile. Packet boundaries
  checked, correct PTS/DTS/duration/epoch, a budget-shared previous frame,
  backpressure, terminal/drain/reset behavior. Ten groups, 44 frames,
  178,176 YUV components, peak error 1; 22 separate rejection cases.
  Existing single-I selection and whole-sequence helper retained.
  Forward uncoded motion only (skipped MBs, integer/half-pel, f_code=1);
  no residual/intra refresh/edge extension, B, or broad inter-picture claim.
- BMP indexed BI_RGB 1/4/8-bit palettes and dense row-bounded BI_RLE8
  decode to Bgr24, top/bottom ordering as valid for each compression.
  Ten groups, 4,896 BGR component bytes exact, six separate rejects.
  No sparse/delta RLE or indexed encoding claim.
- WBMP type 0 native binary Gray8 decode/encode, canonical dimension
  varints, 1=white, read ignores odd-width padding, encode zeroes it.
  Nine groups, 6,860 pixel samples each direction, canonical wire exact;
  eight malformed rejects. Canonical dimension extent up to 4096.
- Ubisoft IMA APM native mono/stereo elementary codec encode/decode,
  conventional split-step sum, high nibble first, channel byte groups,
  persistent predictor and absent or canonical all-zero 28-byte cookie
  (exact reference extradata verified). Eight actual reference groups,
  6,144 samples each direction, nested exhaustive octet comparison.
  Native external reconstruction exactly matches native decode;
  measured RMSE bounded by 115% of reference + 1. No APM mux/demux.
- IMA SMJPEG mono decode only, signed BE16 predictor, bounded index
  byte, canonical zero byte 3, high nibble first, predictor not emitted,
  optional APCM tag. Twelve reference groups at 8/22.05/44.1 kHz:
  2,526 scalar samples exact, including every octet and saturation.
  Independent SMJPEG APCM wrapper is a test carrier, no native mux or
  encoder claimed.

No dependency/license change; 109 pinned registry packages and nine pristine
upstream patch packages verified.

## Qualification

**PASS_BOUNDED_LINUX_SCOPE**: locked offline Rust 1.85.1, Linux x86_64.
Each debug and release profile: **355/355 Rust tests, 1,409/1,409
reference and rejection scenarios** (1,044 grouped checks, 365 separately
reported rejections, plus nested checks not double-counted). 107 successful
receipts: test/build and 105 checker invocations. Catalog 174 rows /
164 unique mapped directions, five new directions and two added MPEG
persistent registrations. No frozen denominator.

Independent reviewer built separately, reran 355/355 tests and 10 new
checker invocations (95 positive groups, 76 separate rejections), plus
three prior regression invocations (AVC sequence, MPEG alternate scan and
whole sequence). Verified all 6,284 source paths and unchanged dependency
graph. No outstanding bounded-scope findings.
R01/R02 source unchanged; separate qualification not rerun or newly claimed.

| Identity | SHA256 |
| --- | --- |
| Debug fixture | 9437c42d612be227161f1dca4eabbdcacfd7583a4a1ac6d9c029be963c427e59 |
| Release fixture | 783d22039ebf24ff4bae3332d07d6136f7215be60f3b0a172227dfb9ae8231d9 |
| Independent fixture | 7579b940609d8fa6ffdb3ff2e64f2cd8428b8f8a75cb42d0e81022e265cfabdc |
| Source manifest (6,284 paths) | 3498590bf9353e9f82715d7fc407c31eddcec5e851b7bdea71d7ef6a5bf0cee4 |
| R03 Cargo.lock | cf746bd19627b8d79d8ca91892d0785d0db0badbc286674e357973d47be9e329 |

[Raw receipts and reference comparisons](evidence/R03_LINUX_WAVE20/).
Full release checker BLOCKED, zero verified gates, release_authorized=false.
Mandatory inventory, R01/R02 acceptance, remaining R03 operations/profiles,
containers, filters, devices, CLI/SDK/ABI and cross-platform/production
qualification remain open.
