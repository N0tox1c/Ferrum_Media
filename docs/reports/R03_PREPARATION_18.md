# R03 Wave18 — broader video profiles and native packet codecs

Full R03 remains **OPEN**. Linux bounded isolated draft qualification only.

## Implementation scope

- AVC Annex-B parser: Main/High CABAC 8-bit 4:2:0, fixed configuration,
  periodic IDR, no timestamp synthesis; four actual x264 clips, 56 packets,
  14 keyframes, exact offsets, bytes and flags across eight chunk widths.
  Five separate rejected inputs. No entropy decode or broad parser parity.
- VP9 Profile 1 8-bit 4:2:2/4:4:4 and Profile 3 12-bit 4:4:4 independent
  still and persistent bounded 25fps I/P decode. Each layout: nine positive
  groups, five negative cases, 46 pictures/33 P. Total three layouts
  138 pictures/99 P and 10,393,036 reconstructed bytes exactly against
  independent libvpx fixtures decoded by FFmpeg 9.1. Encoder remains 8-bit
  4:2:0 profile 0.
- MPEG-2 bounded single frame I-picture alternate vertical scan and mixed
  frame/field DCT, both intra VLC tables; interlaced frame height multiple
  of 32. Sixteen groups, 122,880 components, peak error 1. Eight invalid
  cases rejected. Output is **raw woven YUV raster only**; field pictures,
  cadence/presentation metadata, P/B and deinterlacing are not supported
  or claimed.
- TIFF unsigned 16-bit Gray/RGB typed LE/BE, raw and PackBits decode,
  canonical LE encode, strict metadata-free one-image top-left chunky
  profile. Forty-eight groups, 39,264 scalar values exactly including
  independent BE IFD fixtures.
- IMA AMV ADPCM mono elementary decode/encode, independent packet header,
  high nibble first and one-product delta, even sample count. Four real
  AMV oracle groups; 16 packets/14,112 decoded reference samples exactly,
  native encoder reconstructed exactly versus independent FFmpeg decode.
- IMA ALP ADPCM mono/stereo grouped octet wire, persistent predictor,
  explicit contiguous sample clock, even frame count. Eight groups,
  6,144 scalar samples per direction; exhaustive octet reconstruction
  nested within groups. Native encode error bounded by measured reference
  fixture RMSE; independent oracle crossread exact to native reconstruction.
  No native AMV/ALP container claim.
- Native RFC4175 bitpacked even-width YUV422p10LE payload encode/decode,
  big-endian five-byte Cb,Y0,Cr,Y1 lane groups; all valid ten-bit codes
  accepted, out-of-range values rejected. Four crossread groups including
  1080p: 8,312,160 raw bytes each direction exactly, native/reference wire
  exact. No RTP transport implementation claim.
- Raw UTF-8 text subtitle elementary decode/encode, explicit packet PTS and
  duration, recognized UTF8 codec tag, strict plain text subset, no markup or
  rendering. NUT is an external reference carrier only, not a native mux claim.

No dependency/license changes; existing 109 registry rows plus nine
pristine upstream patch packages verified.

## Qualification

**PASS_BOUNDED_LINUX_SCOPE**: locked offline Rust 1.85.1, Linux x86_64.
Each debug and release profile: **335/335 Rust tests, 1,101/1,101
reference and rejection scenarios** (857 grouped positive, 244 separately
reported rejections, plus nested checks not double-counted). 89 successful
receipts: test/build and 87 checker invocations. Catalog 165 rows /
157 unique mapped directions, eight new directions. No frozen denominator.

RawText: five positive independent UTF8 packet crossreads and eight
malformed/unsupported inputs confirmed rejected. Negative anchor and
explicit microsecond clock/tag tested directly in Rust.

Independent reviewer built separately, reran 335/335 tests and all ten new
checker invocations (116 positive groups, 36 separate rejections), verified
all 6,264 source paths and unchanged dependency graph. No outstanding
bounded-scope findings, explicit MPEG-2 woven raster limitation. R01/R02
source unchanged; separate qualification not rerun or newly claimed.

| Identity | SHA256 |
| --- | --- |
| Debug fixture | 843ca5524f098ec39fed7ee119c8b241880b5658ebf9b8ca6647940207751574 |
| Release fixture | 861f114fb4d88258bccb68bb25290b13d3a74be0e94d60dbc34722aa51accf47 |
| Independent fixture | 27934b598837a93f2131d553a0a2bec394a872a29256485bd52d00f723b8f9cb |
| Source manifest (6,264 paths) | 2447649a6a1cb73513c033bae4d038f1fd603968b2af174392760d75a46e397e |
| R03 Cargo.lock | cf746bd19627b8d79d8ca91892d0785d0db0badbc286674e357973d47be9e329 |

[Raw receipts and reference comparisons](evidence/R03_LINUX_WAVE18/).
Full release checker BLOCKED, zero verified gates, release_authorized=false.
Mandatory inventory, R01/R02 acceptance, remaining R03 operations/profiles,
containers, filters, devices, CLI/SDK/ABI and cross-platform/production
qualification remain open.
