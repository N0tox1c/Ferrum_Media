# R03 native video/image wave 02 — 2026-12-22 UTC

Continuation of isolated ADR-013 workspace. The tested previous R01 and R02
production/core manifests are unchanged; R00 PARTIAL, R01/R02/R03 OPEN.
Native runtime remains independent of FFmpeg.

## Implementation

- Rawvideo: real NativeRust decode/encode providers over all 36 existing
  core host PixelId storage layouts. Exact tight geometry including odd
  chroma planes and explicit endian/lane representations; decode shares
  packet backing, encode packs checked logical rows (including signed
  strides and padding). No hidden color/crop/presentation conversion.
- PGM P5/Gray8 and PPM P6/RGB24, maxval 255: bounded binary Netpbm header,
  exact raster size, no ambiguous interpretation of whitespace as pixels.
  Unsupported P4/ASCII/high-depth/sequence profiles rejected.
- BMP24 Windows BITMAPINFOHEADER BI_RGB/BGR24: verified 4-byte alignment,
  signed row direction on decode, canonical bottom-up encode. No palette,
  alpha, compression, or silent unsupported metadata projection.
- QOI RGB24/RGBA8, declared colorspace 0 (sRGB / BT.709 primaries,
  linear alpha): native index/diff/luma/run/RGB/RGBA operations, checked
  dimensions/end marker and support for true alpha only with RGBA.
  Colorspace 1 and unsupported metadata/color are rejected. Encoder
  byte stream need not match FFmpeg; decoding in both directions must
  match pixels. Actual catalog factories use typed CPU video frames,
  preserve known/unknown time, one output slot, and explicit budgeted
  outputs; bounded scratch allocations separate from payload charge.
- H264 MP4 length-prefixed AVCC → Annex B executable BSF: bounded basic
  configuration, explicit parameter sets, one complete AU per packet,
  length widths 1/2/4, four-byte start codes, ordered missing SPS/PPS
  before IDR. Immutable config, strict inband change rejection, reset
  to newer epoch, no opaque side-data loss. Only well-framed prefix
  unregistered user data SEI type 5 accepted; buffering/picture timing
  messages are rejected rather than relying on unavailable parameter sets.
  It is an H264 framing transform, NOT H264 encoding/decoding or complete
  SPS/slice conformance validation.

10 new executable codec directions (rawvideo + PGM/PPM/BMP/QOI each D/E).
Total catalog now 29 executable codec directions. 36 rawvideo storage
profiles are not 36 distinct FFmpeg codec registrations. Two registered
narrow BSFs and AAC ADTS parser subset plus fixed PCM SDK framing.
All other reference directions and variants remain OPEN; see
R03_WAVE02_DIAGNOSTIC_COVERAGE.json, not a frozen denominator.

## Actual independent reference qualification (Linux)

Rust 1.85.1 x86_64 GNU:
- Debug 63/63 authored Rust tests passed, zero failed/ignored/filtered.
- Release 63/63 authored Rust tests passed, zero failed/ignored/filtered.
- Both actual fixture binaries independently exercised prior wave01
  (21/21) plus wave02 (42/42) against the pinned native FFmpeg/ffprobe 9.1
  binaries, all passed: 36 rawvideo layouts on odd 5×3, five image
  profiles each with three raster geometries, one real H264 AVCC
  baseline three-AU sample (8 ordered normalized NAL payloads).
  The system FFmpeg 7.1.6/libx264 is only a deterministic fixture
  generator for the encoded MP4, NOT the reference oracle or runtime.
- Additional independent H264 four-AU/two-slices baseline case: 13/13
  ordered NAL payloads matched; decoded-container, candidate and reference
  elementary-stream output all yielded identical 24,576 bytes through the
  FFmpeg 9.1 reference decoder. No claim Ferrum decodes H264.
- Additional independent QOI RGB/RGBA cross-read, Netpbm and BMP data
  comparisons retained where available; no compressed QOI byte parity.
- Earlier P2s addressed: SPS-dependent prefix SEI is explicitly rejected;
  known QOI sRGB BT.709 primaries retained, incompatible BT.2020 rejected
  without output.

Actual final candidate hashes:
debug 146ebef05577314a97897be33f56d1848a409a6a7a7494d62540be5c95a31d6b
release 003ba8019cfa50125f39bfb7a247c3b1ad9ab75643ffe85f7f7a89cda9aa8ff6
Reference binary hashes unchanged (FFmpeg 9.1 fa56dcc7542a9926271548d41c536f5579ddbd108549691042ae981e5ff02651;
ffprobe 4449b09ba82a531f50534f712261f196a4afa20f6ccd3d73e34b642d93268154).
Final source/tool manifest pre/post verified. Raw results
`evidence/R03_LINUX_WAVE02/`.

## Remaining gates

Requirements CODEC-01/02/04/05/07 now have more actual implementations,
CODEC-03/06 preserved from wave01; full normative coverage and CODEC-08
completeness remain very far from done. R03 even without R00–R02 is
not fully implemented; hundreds of observed directions and profiles,
additional parsers/BSFs, compressed audio/video and images remain.
Other platforms NOT_RUN. Do not equate 63 successful differential
cases with complete FFmpeg parity.

Final independent audit: all 61 candidate source/manifest/tool hashes match
and 63 exact test identifiers in each mode. Reviewer independently reran
both prior and new reference waves on debug/release binaries, all 63
comparisons per mode reproduced. The separate 4-AU case was independently
decoded by the pinned reference and matched 24,576 bytes. No new scoped
P0–P2 findings; formal R03 remains unqualified and open.
