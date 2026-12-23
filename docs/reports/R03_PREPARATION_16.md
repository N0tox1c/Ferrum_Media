# R03 Wave16 — high-depth AV1, cropped HEVC, MPEG intra and image/audio formats

Full R03 remains **OPEN**. This report is scoped to the isolated native Rust
Linux draft and does not establish full upstream parity or release readiness.

## Implemented scope

- AV1 Main ten-bit still and persistent bounded low-delay I/P encoding,
  native YUV420p10LE and 10-bit range validation using pinned rav1e typed
  u16 contexts; 8-bit path retained. Independent FFmpeg 9.1/libdav1d
  reconstruction and profile inspection. No general AV1 conformance claim.
- HEVC Main/Main10 still and persistent low-delay I/P decode now also
  accepts even visible dimensions with exact right/bottom conformance
  crop, coded geometry rounded to eight, at most six luma samples padding
  per axis. Six independent still cases (38,676 components exactly), four
  persistent clips (40 pictures, 36 P, 4,216,464 bytes exactly), 39 separate
  rejected cases. No encoder or B-picture claim.
- MPEG-2 bounded progressive I-picture decoder: all 111 Table B.15 AC VLC
  codewords with both signs. Four comparison groups, 42,240 components,
  peak absolute difference one; invalid zero prefix rejected. Nonlinear
  quantization, interlace, inter pictures and other unqualified modes excluded.
- XWD v7 ZPixmap, unpaletted Gray8/RGB24/BGR24 encode/decode, BE header,
  bounded dimensions and padded RGB rows: 18 independent groups, 5,544
  component bytes exactly.
- PGMYUV P5, even 8-bit YUV420 image encode/decode, bounded headers and
  stacked chroma rows: eight independent groups, 47,484 samples exactly.
- PCM D-Cinema DAUD elementary encode/decode, canonical S16LE with zero
  ancillary bits and bit-reversed 24-bit wire; six independent oracle groups,
  2,313 native scalar lanes each direction. DAUD container is external oracle
  packaging, not native mux support.
- VIDC companded PCM decode only, canonical S16LE, mono/stereo; entire 256-code
  alphabet checked against FFmpeg 9.1 in each channel profile. No encoder
  registration (reference encoding not qualified).
- No new third-party dependencies, imports or license changes. Prior 109
  locked registry packages and nine local patch upstreams verified.

## Qualification

**PASS_BOUNDED_LINUX_SCOPE**: locked offline Rust 1.85.1, Linux x86_64.
In each debug and release profile, 319/319 Rust tests and 787/787 reference
and rejection scenarios (619 grouped positives, 168 separately reported
rejections, plus nested checks not double-counted). Seventy successful
receipts: test/build and 68 checker invocations. Catalog 157 rows, 149
unique directions; no frozen upstream denominator.

AV1 Main10 encode: eight independent positive groups, 39 pictures including
28 actual P pictures, 1,068,636 10-bit component values; maximum source
distortion peak 74, RMS 5.48772 (fixed Q48, limited range). Four invalid
extent/range cases rejected. This is measured reconstruction quality, not
lossless or competitive encoder performance.

Independent reviewer built separately, reran 319/319 tests and all eight new
checkers (56 positive groups, 44 separate rejections), verified all 6,245
manifest paths and the unchanged dependency graph. Supplemental comparison
verified all 222 signed B.15 variants against independent escape syntax,
exact reference equivalence and peak native error 1 for 15,360 components.
No remaining bounded-scope findings. R01/R02 source unchanged and their
separate test suites not rerun or newly claimed.

| Identity | SHA256 |
| --- | --- |
| Debug fixture | ca87a34489301bfdab2ba910103c12e4bdf1296c91139ad02db077e1fc43b673 |
| Release fixture | d503b2c35a06f4eefed9eaf0d879b416979f37b785b2b2e01100351c4e05d7fa |
| Independent fixture | c440e37ca1e32543c033b0af192850e0f60bc136729ef2da9658fe0b8418f0ee |
| Source manifest (6,245 paths) | b1f5bc6efab06a2b774684ac1ec3132ef0fd4b376bbbd07a7fe9f0d1a47c0eab |
| R03 Cargo.lock | cf746bd19627b8d79d8ca91892d0785d0db0badbc286674e357973d47be9e329 |

[Raw receipts and reference comparisons](evidence/R03_LINUX_WAVE16/).
Full release checker BLOCKED, zero verified gates, release_authorized=false.
Mandatory inventory, R01/R02 acceptance, remaining R03 operations/profiles,
containers, filters, devices, CLI/SDK/ABI and cross-platform/production
qualification remain open.
