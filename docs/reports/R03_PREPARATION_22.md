# R03 Wave22 — two-reference AVC, native raster codecs and audio profiles

Full R03 remains **OPEN**. Linux bounded isolated draft qualification only.

## Implementation scope

- AVC Main/High CABAC low-delay I/P two-reference decoding with default
  L0 order, no adaptive reference marking, weighted two-reference or B.
  Four actual x264 sequences, 100 pictures, 1,806,336 visible plane bytes
  exactly match FFmpeg 9.1; reference encoder statistics confirm use of
  second short-term reference (75.3–93.0%). Twelve negative cases.
- AV1 Gray8 odd width/height independent still and bounded 25fps I/P
  encode/decode. Sixteen positive comparison groups, including width-only,
  height-only and both dimensions odd; 62 reconstructed pictures and
  449,176 bytes exact versus independent libdav1d; peak source error 10,
  max RMS 1.369. Five explicit rejects; color geometry unchanged.
- MPEG1/2 registered bounded I/P wider directional f_code, MPEG1 full-pel
  motion and motion vector wrap. Five positive comparisons against
  FFmpeg 9.1 (two independently encoded clips and three targeted
  streams), peak absolute deltas 1,1,1,2,1; two malformed negatives.
  Out-of-frame reference extension remains rejected because it was not
  equivalently reconstructed; existing edge-rejection tests retained.
- Alias PIX native Gray8/BGR24 encode/decode, zero origin, row-local RLE.
  Twelve bidirectional comparison groups, 27,780 bytes each direction;
  exact native/reference canonical wire and decoded pixels.
- Vizrt VBN native canonical v3 RAW RGB24/RGBA8 uncompressed bottom-up
  rows, 192-byte header, twelve bidirectional comparison groups,
  48,615 bytes each direction; exact wire and pixels. DXT not claimed.
- Funcom IMA ISS mono elementary decode only, signed LE predictor,
  LE index, independent 4-byte anchor, no predictor sample emitted.
  Eight reference groups and five explicit refusals. No ISS mux/demux
  or encoder.
- Opus 48 kHz fullband CELT code 0 stereo restricted to 2.5 and 5 ms
  matching negotiated channels. Longer stereo packet durations remain
  rejected because the backend did not meet the comparison threshold;
  existing mono 2.5/5/10/20 ms profile remains. Four new stereo signal/
  duration comparison groups alongside eight original mono groups,
  five explicit rejects. No container, PLC, FEC or broad Opus claim.

No dependency/license change (108 registry-locked packages and 10
local patches retained and verified). FFmpeg is an external oracle only.

## Qualification

**PASS_BOUNDED_LINUX_SCOPE**: locked offline Rust 1.85.1, Linux x86_64.
Each debug and release profile: **372/372 Rust tests, 1,681/1,681
reference and rejection scenarios** (1,223 grouped checks, 458 separately
reported rejections, plus nested checks not double-counted). 122 successful
receipts: test/build and 120 checker invocations. Catalog 183 rows /
172 unique mapped directions, five new directions. No frozen denominator.

Independent reviewer built separately, reran 372/372 tests and 15 selected
checker invocations (155 positive groups, 160 separate rejections).
New delta: 61 positive groups and 26 separately reported rejects.
Verified all 6,329 source paths and unchanged dependency graph. Corrected
an older H264 negative fixture: admitted IDR and first P now succeed,
the later unsupported weighted multi-reference P is rejected.
No outstanding bounded-scope findings.
R01/R02 source unchanged; separate qualification not rerun or newly claimed.

| Identity | SHA256 |
| --- | --- |
| Debug fixture | f5cfd88c9bfaad1caf2c1c3c2194bef29410a31a9f1f81b2e93aa5e08a4d03c2 |
| Release fixture | 0abb7fa0f5b378da7d26fab3c648908c43a09e9d430b8a9efbabad3d2a702934 |
| Independent fixture | 9ea7c0d54a9896592dc61df6d6c013e7f1de424314ecb50f2dda3bb3d24cecbf |
| Source manifest (6,329 paths) | ec3674e64202c3ef0d19184b7cde182166f3a5c0b591abddb90da348c3cb33e7 |
| R03 Cargo.lock | 923b252c84edc3f297ad1265328456baf6e7c60f62b892ea640474097830d067 |

[Raw receipts and reference comparisons](evidence/R03_LINUX_WAVE22/).
Full release checker BLOCKED, zero verified gates, release_authorized=false.
Mandatory inventory, R01/R02 acceptance, remaining R03 operations/profiles,
containers, filters, devices, CLI/SDK/ABI and cross-platform/production
qualification remain open.
