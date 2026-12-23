# R03 Wave15 — native images, planar PCM, HEVC Main10 and MPEG VLC

Result: **PASS_BOUNDED_LINUX_SCOPE** after final qualification recorded below.
Full R03: **OPEN**, not an FFmpeg replacement release.

## Implemented scope

- Five planar PCM wire formats in both directions: pcm_s8_planar,
  pcm_s16le_planar, pcm_s16be_planar, pcm_s24le_planar, pcm_s32le_planar.
  Mono/stereo independent packet planes map to interleaved typed canonical
  frames without precision loss. 20 independent NUT packet groups, 9,288
  bytes per direction; ordered samples, exact signedness and endianness.
- Native PBM P4 and XBM X11 byte-array lossless encode/decode, binary Gray8
  only, exact dimensions and bit order, no execution of C source.
  Each has 12 independent cross-reads (2,416 pixels per direction).
- Native Sun Rasterfile Gray8/BGR24: decode standard and byte RLE,
  deterministic byte-RLE encode, no colormap, bounded geometry and padding.
  18 independent groups, 13,176 exact components.
- HEVC Main10 still IDR and bounded low-delay persistent single-reference
  I/P decode to YUV420p10LE. Four real still cases (31,872 exact components),
  four persistent real x265 clips, 40 pictures (36 P), 4,414,464 reconstructed
  bytes exact against signed-source FFmpeg 9.1. No HEVC encoder, B-picture or
  general Main10 conformance claim.
- MPEG-1/2 bounded independent I-picture decoder supports the full 111
  signed run/level codewords of table zero (ITU-T H.262 B.14). Eight groups:
  all codewords in both signs and real textured streams, 84,480 comparisons
  with peak absolute difference 1. Two invalid-prefix cases rejected.
  Still no inter pictures, alternate scans/table one or interlace.
- No new third-party dependencies, licenses or archive imports. Existing
  109 locked registry rows and nine local patch upstreams verified; unchanged
  lock. FFmpeg and ffprobe are external comparison tools only.

## Qualification

Linux x86_64 Rust 1.85.1, locked offline, debug and release each:
**310/310 Rust tests**, **687/687 differential/rejection scenarios** (563
grouped positive scenarios and 124 separately reported rejections, plus
nested negative checks not double-counted), 62 successful receipts across
tests/build and 60 checker invocations. Catalog 150 registration rows /
142 unique mapped direction pairs. No full upstream denominator is frozen.

Independent reviewer separately built the candidate, reran 310/310 tests
and all seven added checkers: 78 positive groups, 35 separate rejections.
Independently confirmed all 111 MPEG table-zero codes in both signs
against equivalent escape syntax and FFmpeg 9.1 (15,360 components per
codec, native peak difference 1). 6,235 source paths verified; no scoped
open findings. Foundation and R02 implementation files unchanged in this
wave; separate R01/R02 qualification was not rerun or newly claimed.

| Identity | SHA256 |
| --- | --- |
| Debug fixture | 24582069c880d71d894404a7c95be39500ceec749822cbad503be7383744de78 |
| Release fixture | 2b4f1df9c207a5691498eab61bffcbcd7cbd5ef336e8b0dd57522a45e3e403ec |
| Independent fixture | ee7ed7b43f5db710de51391adb6a0d148ae6a07fc0cdaaa65827e6961768da5e |
| Source manifest (6,235 paths) | b64582d4f2598a84eed36e844380ccc5d2dad61f66f1d9d22a3d54aad79e17da |
| R03 Cargo.lock | cf746bd19627b8d79d8ca91892d0785d0db0badbc286674e357973d47be9e329 |

Raw receipts and reference comparisons: [R03_LINUX_WAVE15](evidence/R03_LINUX_WAVE15/).
No claim of broad conformance, cross-target validation, hardware or
full FFmpeg parity. Formal full release checker reports BLOCKED, zero
verified gates and release_authorized=false. Mandatory R00 inventory,
R01/R02 acceptance, remaining R03 operations/profiles, containers,
filters, devices, CLI/SDK/ABI and release evidence are still open.
