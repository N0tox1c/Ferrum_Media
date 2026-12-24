# R03 Wave23 — high-depth monochrome, periodic MPEG GOP and native codecs

Full R03 remains **OPEN**. Linux bounded isolated draft qualification only.

## Implementation scope

- AVC Main/High CABAC bounded two short-term reference weighted P,
  explicit weighting of first reference with default luma/chroma second
  entry; actual x264 four fading streams, 100 pictures, 1,806,336 visible
  bytes exactly reconstructed against FFmpeg 9.1, 84 weighted two-entry
  tables and verified second-ref use (33.2–38.2%). 12 rejected cases.
  Explicit second-reference weighting remains rejected; no B/reorder/
  MMCO or greater than two references.
- AV1 Gray10Le Main and Gray12Le Professional still and bounded 25fps
  low-delay I/P D/E, including odd geometry. Each depth 16 positive
  groups and seven rejects, 62 pictures/905,388 bytes exact against
  independent libdav1d; source peak 35/135 and max RMS 4.733/17.779
  in their respective bit-depth units. Together 124 pictures and
  1,810,776 exact reconstructed bytes. New typed little-endian lanes
  appended to core PixelId without altering previous discriminants;
  native rawvideo preserves both new layouts including padded lane bits,
  38 total layouts. Not general AV1 conformance.
- Registered MPEG1/2 bounded progressive I/P repeated closed unbroken
  GOP with sequence-header/I anchor, same geometry and fps, atomically
  replaces previous frame and quantization matrices, resets local
  temporal reference but keeps global PTS and epoch total 32-frame cap.
  Four comparison groups (two actual multi-GOP streams, two matrix
  renewal cases), max absolute error 1, 12 separate rejects; no B,
  open/broken GOP or out-of-frame references.
- Native DPX 8-bit RGB24/RGBA8/Gray8 single element uncompressed,
  canonical 1664-byte header with aligned rows, little/big endian header
  reads. Eighteen bidirectional comparisons, 55,560 raster bytes each
  way exactly; transformed SDPX headers cross-read. No compressed/
  higher-bit-depth/multi-element or metadata semantics claim.
- Native v210x decode, big-endian tightly packed 16-byte/6-luma blocks,
  width multiple six and zero reserved low bits to Yuv422p10LE.
  Six comparison groups, 42,936 reconstructed bytes exact. Decode only.
- Native ADPCM 4XM and IMA Acorn mono/stereo independently anchored
  packets, aligned payload and strict clock/budget. 32 actual bit-exact
  comparisons across two codecs, two channel layouts, two rates and four
  vectors; 12 negative cases. No encoder or mux/demux claim. Prior
  SMJPEG and ISS regressions retained.

## Provenance

No new third-party package/version or Cargo.lock change. Existing
fabric_av1 strict patch extends admission for selected 12-bit Professional
monochrome; exact chain documented in dependency-provenance/
WAVE23_PATCHES.md and wave23-patches.json. Preserved pristine vendored
archive and original license notices; independent zero-fuzz replay.
108 registry-locked packages and 10 local patches; FFmpeg only oracle.

## Qualification

**PASS_BOUNDED_LINUX_SCOPE**: locked offline Rust 1.85.1, Linux x86_64.
Each debug and release profile: **378/378 Rust tests, 1,829/1,829
reference and rejection scenarios** (1,321 grouped checks, 508 separately
reported rejections, plus nested checks not double-counted). 129 successful
receipts: test/build and 127 checker invocations. Catalog 188 rows /
177 unique mapped directions, five new directions. No frozen denominator.

Independent reviewer built separately, reran 378/378 tests and 26 selected
checker invocations (298 positive groups, 205 separate rejections).
Verified all 6,339 source paths, unchanged lock, and exact patch replay.
No outstanding bounded-scope findings.

Because core gained two pixel IDs, separate core and R02 regressions
were rerun after final freeze: in each debug/release profile, 237/237
R01 workspace tests, 52/52 R02 tests, 43/43 CLI checks, and two pinned
WAV PCM16 identity cross-read groups (495 exact scalar samples each
direction). Independent debug rerun confirmed core 237, R02 52,
CLI 43. This does not imply formal R00/R01/R02 gate acceptance.

| Identity | SHA256 |
| --- | --- |
| Debug fixture | e7dd6d146411fc05b7469a4129614d633cee4345c41b3a4c067789822428c146 |
| Release fixture | 7ee948f6d86fd7a9df022eacd2b39ca4bf04c295128432460e2a2a09f4b62705 |
| Independent fixture | f94be1dcccd2675a23ae28d8ad4aa5e13bacebb84281b76823c551fb6dcd522c |
| Source manifest (6,339 paths) | 642dee0c77d487b4e8dbbd8f79d8d34fa11736247dbfe5a3eeb7fc52afe713a6 |
| R03 Cargo.lock | 923b252c84edc3f297ad1265328456baf6e7c60f62b892ea640474097830d067 |

[Raw receipts and reference comparisons](evidence/R03_LINUX_WAVE23/).
Full release checker BLOCKED, zero verified gates, release_authorized=false.
Mandatory inventory, R01/R02 acceptance, remaining R03 operations/profiles,
containers, filters, devices, CLI/SDK/ABI and cross-platform/production
qualification remain open.
