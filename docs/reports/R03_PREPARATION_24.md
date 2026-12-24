# R03 Wave24 — partial-macroblock MPEG, odd AV1 chroma and native codecs

Full R03 remains **OPEN**. Linux bounded isolated draft qualification only.

## Implementation scope

- AVC Main/High CABAC bounded x264 smart weighted P (weightp=2), two
  retained short-term pictures, exact four-entry list
  [newest,newest,newest,older] with four idc0 modifications and explicit
  second luma weight only; no second chroma/other extra weights.
  Four actual x264 sequences, 100 pictures, 1,806,336 visible bytes
  exactly match FFmpeg 9.1; 84 reordered four-entry tables, x264
  L0[1] explicit-weight duplicate use 1.1–2.6%, older L0[3] use
  32.6–37.1%. Twelve negative cases. No general list/reorder/B/MMCO
  or long-term reference conformance.
- Six AV1 planar chroma profiles (8/10/12-bit 420, 10-bit 422,
  8/12-bit 444): odd geometry independent still encode/decode and
  odd low-delay 25fps I/P decode. 72 positive groups, 54 separate
  rejects, 210 reconstructed frames, 6,324,814 exact bytes against
  FFmpeg9.1/libdav1d. Still source peak/RMS by profile: 10/1.245,
  33/4.361, 134/16.446, 50/4.722, 19/1.617, 221/21.839 respectively
  in their native sample depth units. **Odd chroma sequence encoding
  remains explicitly unsupported**: diagnostic inter-frame output
  had unacceptable edge peak errors (235/954/3822/920/234/3774 in
  the respective native units); threshold not relaxed. Full-input
  reject tests per profile. Existing even geometry and monochrome
  sequence encoding retained.
- MPEG1/2 bounded even visible dimensions 16..256 not divisible by
  16, progressive YUV420p8 I and registered I/P. Reconstruct in padded
  macroblock extents, crop each plane after decode, charge padded
  reference and visible output independently. Eighteen real reference
  comparisons (including two translated textured motion-search I/P
  streams), peak absolute error 1; sixteen wrong-geometry rejects.
  Fixed 25fps square-pixel, single row slice, no partial interlacing,
  B/reorder or out-of-padded-boundary refs; native encoding aligned.
- ALAC32 mono decode only, signed 32-bit PCM escape and type-0 order
  0/31 Rice, 0/8/16 low-bit shifts (order31 requires >31 samples
  and nonzero shift precision). 28 actual bit-exact authored packets
  vs independently pinned FFmpeg CAF carrier; seven rejects.
  Stereo32 and 32-bit encode not admitted; FFmpeg encoder forced 24-bit.
- FITS native canonical one primary HDU encode/decode, standard
  80-byte ASCII cards and 2880-byte blocks, Gray8/Gray16BE/RGB24/
  RGBA8/RGB48BE/RGBA64BE, unsigned16 BZERO, planar bottom-up and
  zero padding. 36 bidirectional groups, 166,680 raster bytes each way,
  exact native/reference canonical wire.
- AVUI native progressive YUV422p8 720x486/576 only, UYVY,
  10/16 zero VBI lines prefix. Six reference groups, 4,587,840
  reconstructed raster bytes each direction, exact packet wire.
  Reference MOV carrier retains reference extradata; no native
  MOV, interlacing, alpha or nonzero VBI support.
- IMA SSI and CRYO APC native mono/stereo zero-initialized headerless
  persistent decode: 40 bit-exact comparison groups and six rejects.
  APC arbitrary extradata initial state excluded. No containers or
  encoder. Existing OKI regression retained.

No dependency/license change (108 registry-locked packages and 10
local patches retained and verified); no core changes. FFmpeg only oracle.

## Qualification

**PASS_BOUNDED_LINUX_SCOPE**: locked offline Rust 1.85.1, Linux x86_64.
Each debug and release profile: **388/388 Rust tests, 2,128/2,128
reference and rejection scenarios** (1,525 grouped checks, 603 separately
reported rejections, plus nested checks not double-counted). 141 successful
receipts: test/build and 139 checker invocations. Catalog 194 rows /
183 unique mapped directions, six new directions. No frozen denominator.

Independent reviewer built separately, reran 388/388 tests and 43 selected
checker invocations (518 positive groups, 311 separate rejections).
New delta: 204 positive groups, 95 separate rejections.
Verified all 6,348 source paths and unchanged dependency graph. No
outstanding bounded-scope findings.
R01/R02 source unchanged and previous qualification not newly claimed.

| Identity | SHA256 |
| --- | --- |
| Debug fixture | ff598fa322d1a428f6cb267bddb4a33e5f55f2b6787626a0879e74172a84363f |
| Release fixture | 6061fb9c547f7f81527f0dd23dbe379ce6805cabc50768d676db1bc0d845d6d9 |
| Independent fixture | 73352e3d7776531ee31fbf98deb559deb08dbf1a9f5f4ebe8dcf5fd9360e8822 |
| Source manifest (6,348 paths) | ae1f0b591b132e4b31ea4395cb9d5d9b363fc9865275d82d7ef6c88a0cb3f879 |
| R03 Cargo.lock | 923b252c84edc3f297ad1265328456baf6e7c60f62b892ea640474097830d067 |

[Raw receipts and reference comparisons](evidence/R03_LINUX_WAVE24/).
Full release checker BLOCKED, zero verified gates, release_authorized=false.
Mandatory inventory, R01/R02 acceptance, remaining R03 operations/profiles,
containers, filters, devices, CLI/SDK/ABI and cross-platform/production
qualification remain open.
