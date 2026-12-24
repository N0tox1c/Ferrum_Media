# R03 Wave21 — residual MPEG pictures, multislice AVC and Professional AV1

Full R03 remains **OPEN**. Linux bounded isolated draft qualification only.

## Implementation scope

- AVC Main/High CABAC multislice, bounded one reference and low delay,
  identical picture identity and deblock options, at most 16 ordered
  slices, correct continuous macroblock coverage enforced by local
  backend patch. Six actual x264 clips (2,3,4 slices), 108 pictures,
  348 slices, 5,729,544 visible bytes exactly match FFmpeg 9.1;
  46 distinct rejected cases including missing first/mid/last and
  duplicate slices. Baseline multireference rejection retained;
  no general B/reorder or AVC parity claim.
- AV1 Professional still and bounded 25fps shown I/P decode of
  YUV422p10LE, YUV420p12LE and YUV444p12LE, strict limited range.
  Each 16 positive groups (eight libaom and eight native rav1e encode
  cross-recon), 62 pictures/42 P; four separate rejects each.
  1,800,000, 1,350,000 and 2,700,000 reconstruction bytes respectively
  exactly match independent FFmpeg 9.1/libdav1d; total 186 pictures
  including 126 P and 5,850,000 bytes. No reordering, superresolution,
  grain or complete Professional conformance claim.
- MPEG1/2 registered bounded persistent low-delay I/P profiles now
  decode coded residuals, all 63 nonzero coded block patterns,
  intra-refresh macroblocks and custom quantization matrices.
  20 reference groups (six independent changing flat/texture/noise
  sources, two independent custom matrix groups, twelve authored
  exhaustive CBP groups) comprising 64 frames and 835,584 components,
  maximum absolute error 2. Three separate invalid CBP-zero rejections.
  All 63 VLC codes tested directly; B, wider motion vector range,
  repeat GOP without reset and general inter parity not claimed.
- BMP explicit adaptive-lossless encode profile, keeping legacy
  Bgr24 BMP24 default unchanged. Selects smaller 1/4/8-bit BI_RGB
  indexed or dense BI_RLE8 only for exactly representable palettes,
  fallback to 24-bit for >256 colors or no reduction. No quantization.
  Eight independent cross-read groups, 14,724 BGR components exact;
  includes 520x3 RLE8 160 bytes vs 4,734 bytes legacy. Registered
  explicit native.bmp.adaptive-lossless.encode only for the named
  coding profile, no default behavior change.
- Dialogic IMA OKI mono/stereo decode, headerless initial zero state,
  high nibble first, 12-bit predictor saturation, 49-step table,
  PCM16 scaled by 16, persistent channel history. 16 groups at
  8/16 kHz, 5,112 exact scalar samples, incl all octets and saturation.
- Creative CT ADPCM mono/stereo decode, arithmetic decay,
  initial/min step 511, bounded step adaptation, high nibble first.
  16 groups at 8/16kHz, 5,112 exact scalar samples, incl all octets and
  saturation. Both audio history split tests internal; WAV is only
  independently constructed reference carrier, no native mux or encode.

- XPM3 bounded native decode to straight RGBA8 for one static C-string
  array, 1..1024 colors, cpp1..3, hexadecimal six-digit RGB and None
  transparency; no escapes, preprocessor, metadata or code execution.
  Four pinned reference groups, 3,004 RGBA components exact; six
  separate rejects. cpp4 not admitted (reference allocation failure).

## Provenance

No new third-party package/version. Existing rusty_h264-decoder 0.17.4
moves from registry lock to local strict patch; fabric_av1 0.1.1 updates
existing strict patch. Preserved pristine vendored archive manifests and
original license notices. Both diffs replay with zero fuzz and exact
byte comparison. See drafts/r03/dependency-provenance/WAVE21_PATCHES.md;
108 registry-locked packages and 10 local patches; FFmpeg only reference.

## Qualification

**PASS_BOUNDED_LINUX_SCOPE**: locked offline Rust 1.85.1, Linux x86_64.
Each debug and release profile: **364/364 Rust tests, 1,594/1,594
reference and rejection scenarios** (1,162 grouped checks, 432 separately
reported rejections, plus nested checks not double-counted). 116 successful
receipts: test/build and 114 checker invocations. Catalog 178 rows /
167 unique mapped directions, three new directions and one explicit
adaptive BMP profile. No frozen denominator.

Independent reviewer built separately, reran 364/364 tests and nine new
checker invocations (118 positive groups, 67 separate rejections), plus
seven prior regression invocations (AV1 Professional E, H264 sequence
and weighted, MPEG packet and whole-sequence). Verified all 6,322 source
paths, independent zero-fuzz patch replay, lock transition and provenance.
No outstanding bounded-scope findings.
R01/R02 source unchanged; separate qualification not rerun or newly claimed.

| Identity | SHA256 |
| --- | --- |
| Debug fixture | 64ed49796601b82792c2e2b2703ec75db8f6e05a3ee01ee7956e8c61fef044a5 |
| Release fixture | 79239db726624a3744bf2391539f749c2242a85cf1490385277dae033e9c776c |
| Independent fixture | d713887488d70105a8caee5cd5b3df28cff32c2fdf20c3bb80b1337dc97dc3f8 |
| Source manifest (6,322 paths) | eec3e4a0b23455fbe0018dd583ce9369311379aa185247861f8add462fae5d04 |
| R03 Cargo.lock | 923b252c84edc3f297ad1265328456baf6e7c60f62b892ea640474097830d067 |

[Raw receipts and reference comparisons](evidence/R03_LINUX_WAVE21/).
Full release checker BLOCKED, zero verified gates, release_authorized=false.
Mandatory inventory, R01/R02 acceptance, remaining R03 operations/profiles,
containers, filters, devices, CLI/SDK/ABI and cross-platform/production
qualification remain open.
