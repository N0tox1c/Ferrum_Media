# R03 Wave19 — native codec scope expansion

Full R03 remains **OPEN**. Linux bounded isolated draft qualification only.

## Implementation scope

- AVC persistent Main/High CABAC 8-bit 4:2:0, right/bottom conformance
  crop, coded macroblock geometry ceil(visible/16), single reference and
  low delay. Six actual x264 clips, 124 pictures, 7,506,648 visible bytes
  exactly match FFmpeg 9.1; 24 negative cases. No B reorder, weighted P
  or multi-slice claim.
- AV1 High profile 8-bit YUV444, limited range, independent still pictures
  and bounded low-delay I/P at 25fps. Eight external libaom groups: 31
  pictures, 21 P, 675,000 reconstructed bytes exactly match libdav1d.
  Eight native rav1e encode groups: 31 pictures, 21 P, 675,000 bytes
  reconstructed exactly by native and reference decoders, max source
  peak 46 and RMS 1.813262. Four separate rejects. No reordering or
  general High profile parity claim.
- VP9 Profile 3 10-bit YUV422p10LE still and persistent I/P decode:
  nine positive groups, 46 pictures/33 P, 3,779,492 reconstruction
  bytes (1,889,746 scalar lanes) exact; five separate rejects.
  Encoder remains Profile 0 8-bit 4:2:0.
- MPEG-1/2 bounded one-GOP progressive I/P whole-sequence decoder helper
  with forward motion, skipped macroblocks and integer/half-pel motion
  compensation. 10 groups, 44 reconstructed pictures, 178,176
  components, peak error 1; eight separate rejects. 25fps, macroblock
  aligned 16..256, 1..32 pictures, f_code=1 only; no residual coefficients,
  intra refresh, edge extension, B frames or registered persistent
  packet/timing/drain provider. Existing single-I provider unchanged.
- FLAC 32-bit signed packed mono/stereo native encode/decode. Frame
  sample-width code 7, 33-bit stereo side intermediates, checked wider
  Rice arithmetic, constant/verbatim or fixed prediction. Eight groups,
  16 external packets, 22,275 scalar samples exact per direction.
  Reference explicitly enables experimental 32-bit encoding and verifies
  reported bits_per_raw_sample=32; no accidental 24-bit comparison.
- TIFF straight-alpha RGBA8 and RGBA64 LE/BE raw/PackBits, strict
  ExtraSamples=2, reject premultiplied/unspecified alpha. 27 groups,
  44,172 sample values exact including RGB values at zero alpha.
- PNG indexed 8-bit color type 3 decode to straight RGBA8, PLTE and
  optional tRNS with absent alpha entries defaulting to opaque.
  Eight groups, 9,272 components exact; four separate rejection cases.
  Indexed PNG encoding is not claimed.
- Native Westwood IMA ADPCM decode/encode mono/stereo, low-nibble-first
  grouped channel bytes, explicit contiguous sample clock, persistent
  per-channel predictor. Eight external AUD groups of 512 frames,
  6,144 scalar samples per direction; exhaustive octet reconstruction
  nested within groups; native reconstruction exactly cross-read,
  measured RMSE bounded by 115% of reference + 1. Reference decoder
  emits an EOF demux diagnostic even on its own mux output: the checker
  permits only that exact single diagnostic, verifies successful exit,
  coded extent to EOF, full sample extent and byte equality. External
  reference groups use single packets; split history tested in Rust.
  No native AUD mux/demux claim.

No dependency/license change; 109 pinned registry packages and nine pristine
upstream patch packages verified. The diagnostic registry count below is
derived from the actual candidate catalog, correcting the stale carried
metadata field in the historic Wave18 coverage JSON (report and raw catalog
had the correct count).

## Qualification

**PASS_BOUNDED_LINUX_SCOPE**: locked offline Rust 1.85.1, Linux x86_64.
Each debug and release profile: **343/343 Rust tests, 1,238/1,238
reference and rejection scenarios** (949 grouped checks, 289 separately
reported rejections, plus nested checks not double-counted). 97 successful
receipts: test/build and 95 checker invocations. Catalog 167 rows /
159 unique mapped directions, two new directions. No frozen denominator.

Independent reviewer built separately, reran 343/343 tests and all eight new
checker invocations (92 positive groups, 45 separate rejections), plus
four changed prior checker invocations (old AV1 still and VP9 chroma).
Verified all 6,272 source paths and unchanged dependency graph. No outstanding
bounded-scope findings, explicit MPEG whole-sequence helper limitation.
R01/R02 source unchanged; separate qualification not rerun or newly claimed.

| Identity | SHA256 |
| --- | --- |
| Debug fixture | e38b6a864f8c5b8911d8d143ec63ec881e70555f9f9e3fa8ec09526ac151fdad |
| Release fixture | bcb088c8de34fd296b9866af91be192a568407af8278a48c2179e2fc640072d2 |
| Independent fixture | aeafef7d33999b81241003e13df4a8e4704a2334df03b5c7ca23c1ac55b1c429 |
| Source manifest (6,272 paths) | 2acff6aef34a93a0a4df6cd2c276a7f1e2bf0fdeb584715ebd8060256140c433 |
| R03 Cargo.lock | cf746bd19627b8d79d8ca91892d0785d0db0badbc286674e357973d47be9e329 |

[Raw receipts and reference comparisons](evidence/R03_LINUX_WAVE19/).
Full release checker BLOCKED, zero verified gates, release_authorized=false.
Mandatory inventory, R01/R02 acceptance, remaining R03 operations/profiles,
containers, filters, devices, CLI/SDK/ABI and cross-platform/production
qualification remain open.
