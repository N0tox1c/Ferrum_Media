# R03 Wave14 — extended native codec profiles

Result: **PASS_BOUNDED_LINUX_SCOPE**. Full R03: **OPEN**. This is not a release candidate or a complete FFmpeg replacement.

## Implementation and scope

- Nine new mapped directions: signed PCM8 and signed PCM64 LE/BE encode/decode, Yamaha ADPCM encode/decode, IMA DK4 decode. Signed PCM64 uses typed I64 values and canonical little-endian lanes without floating-point conversion; signed PCM8 uses the U8 bias transform. Yamaha preserves mono/stereo lane history; DK4 uses its bounded block format.
- AV1 Main reduced-still and persistent low-delay I/P decode now also support 10-bit YUV420p10LE. Independent still and sequence fixtures are compared to FFmpeg 9.1/libdav1d, including GOP renewal. No claim of 10-bit encoding, grain, reordering or full profile parity.
- H.264 Main/High CABAC persistent bounded low-delay I/P decode. Six independent x264 sequence groups, 124 pictures; no B pictures, weighted prediction or broad crop support.
- Progressive JPEG grayscale retained; supported color YCbCr 4:4:4, 4:2:2 and 4:2:0 now decode directly into native planes, including odd dimensions. Pinned jpeg-decoder 0.3.2 local patch preserves unmodified upstream separately. Six color groups, max component difference 1; bounded pixel cap and explicit unsupported modes.
- HEVC Annex-B AU framing added: Main base layer 8-bit 4:2:0, fixed parameter sets, IDR/TRAIL, optional AUD/prefix SEI, bounded units, three/four-byte start codes, no invented timing. Four real x265 clips, 48 pictures and 38,990 payload bytes; eight chunkings each. This is framing, not a general HEVC entropy/POC verifier.

## Qualification

Linux x86_64, pinned Rust 1.85.1, locked offline build. In **each** debug and release profile: 299/299 Rust tests, 574/574 differential and rejection checks (485 grouped positive scenarios, 89 separately reported rejections), 55 successful test/build/checker exit receipts. Nested negative invocations are retained in the checker logs and not added again. Catalog: 134 registration rows, 126 unique mapped name/direction pairs; parser and BSF coverage is tracked separately in the diagnostic coverage file. These are bounded implemented directions, not a frozen FFmpeg denominator.

Core regression: 237/237 workspace tests in each profile. R02 regression: 52/52 tests, 43/43 CLI scenarios, two pinned FFmpeg WAV cross-read groups in each profile (495 scalar samples per direction). These are separate from R03 counts.

Independent reviewer rebuilt and ran 299/299 tests, all nine new checkers (58 positive groups, 56 negative invocations including nested checks), verified the entire source manifest and exact zero-fuzz JPEG patch replay; no remaining findings within the tested scope. Raw results are under [R03_LINUX_WAVE14](evidence/R03_LINUX_WAVE14/).

| Identity | SHA256 |
| --- | --- |
| Debug fixture | 50363cc430251cd0f461a39e4f76db1ed51524fc407ec537fa54781b984c920d |
| Release fixture | e73152a62d6ac6fa505684ab2422d2c5bc54e581831d6cf3f84db4c4c2ffc69f |
| Independent fixture | e519ab9852072d1544add27c96d638b23d7f6f5293f7c3cedf80deb59291107d |
| Source manifest (6,225 paths) | a1c2f98252784fceda0896397f9d93f052cb8a197ebc07b2a47ed9dac30ce3b6 |
| R03 Cargo.lock | cf746bd19627b8d79d8ca91892d0785d0db0badbc286674e357973d47be9e329 |

109 locked registry rows and nine local path patches, no newly imported registry archives. Provenance validation passed. FFmpeg is an external qualification oracle only; no production FFmpeg link/runtime requirement introduced.

## Remaining release barriers

R00 frozen catalogue and target profiles, R01/R02 formal acceptance, full codec coverage and conformance, cross-platform qualification, containers, filters, devices, CLI/SDK/ABI and release evidence remain incomplete. The full release checker reports BLOCKED, zero verified gates and release_authorized=false. Next candidates include HEVC/VP8 encoding, broader MPEG intra/inter and MPEG-4, HuffYUV/WavPack and further AVC/AV1 profiles. No release tag or authorization is implied.
