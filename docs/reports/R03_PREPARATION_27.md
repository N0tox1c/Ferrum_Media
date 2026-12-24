# R03 Wave27: mainstream HEVC/APE and inter profiles

Bounded native Rust implementations; FFmpeg 9.1 used only as oracle.
No full R03, API/ABI, all-platform or release acceptance claim.

- HEVC Main self-contained 8-bit I420 IDR encode, 16–256 aligned16
  axes, fixed QP12 spatial intra, Annex B VPS/SPS/PPS/IDR. No inter,
  bitrate control, or external runtime. Native oxideav-h265 0.0.15.
- APE v3990 Fast PCM16 mono/stereo D through registered packet SPI,
  explicit six-byte demux extradata and demux-framed block count,
  zero offset and aligned frame bytes, CRC validation; not a whole-file
  packet or container parser. No encode, other compression levels,
  8/24-bit or multichannel claim. Native oxideav-ape 0.0.4.
- VP8 shown bounded closed GOP8 genuine inter encode (ZERO_MV),
  even YUV420p8 limited BT.601 16–320 by 16–240, fixed qindex8,
  explicit clock/epoch, backpressure and no arbitrary rate control.
  Existing native decode reconstruction verified against independent
  FFmpeg. Pinned oxideav-vp8 0.2.7 unchanged.
- H.263 baseline I/P decode with persistent reference, explicit
  25fps and 1/25 clock, backpressure, drain/reset; subQCIF/QCIF/CIF.
  No B, optional syntax tools or broad codec support. Existing
  oxideav-h263 0.0.10 unchanged.
- Plain nonempty valid UTF-8 length-prefixed text2movsub/mov2textsub
  bitstream filters, no arbitrary styling, embedded NUL or clear cue.
- MPEG2 metadata DAR nibble 4:3/16:9 only on bounded progressive
  single-I sequence/GOP picture. No entropy parsing or general metadata.

Two exact historical MIT registry sources admitted with independent
official sparse-index/archive check and only seven binary non-product
APE test fixture omissions, each hash retained. Prior package versions
unchanged; Rust 1.85.1 pinned, no native linking or external codec
runtime. [Dependency evidence](../../drafts/r03/dependency-provenance/WAVE27_CODECS.md).

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE; R03 remains OPEN. Both final offline builds
(Rust 1.85.1 x86_64 Linux): 429/429 Rust tests, 158/158 differential
checker invocations, 1,945 grouped scenarios + 770 separate rejection
checks = 2,715 per profile. No failures. New comparisons: 43 grouped
and 42 separate rejections.
- HEVC E: 5 reference cross-decodes, max per-plane error 4, max RMS
  0.964; four rejects.
- APE D: six actual FFmpeg-demuxed packets, all bit exact to reference
  and authored PCM16; four rejects.
- VP8 E: 38 frames, 30 inter pictures, 430,842 reconstructed bytes
  exact across FFmpeg and native decoder, max peak 6/RMS 1.117; four rejects.
- H.263 D: six clips, 48 frames (36 P, 12 I), 3,336,192 reconstructed
  bytes, max difference two levels; 24 rejects.
- Framing/DAR BSFs: 22 exact differential groups, six rejects.

Source manifest 6,827 paths, SHA-256
`de3312e9a0833f8b0f08593f98d2dc8f3f95d9cd56e3f0cbff9230aaf4732116`.
Lock SHA
`2011334f0381458406bb0ffebc7dec64afb6652781fceb492cd3cc80e0ae922e`.
Debug binary SHA-256
`158d76cf7a3564e02df601807e90df0dc89ab2fea4ba10b87d02e29e5002079d`;
release
`8beb36c34c1d6659753a4a115c4a374b4bbaf45cdbc80eda53447c6b85cc05b1`.

Independent separate debug verifier
`c49a2ec15bfedd7abf1121476cf0683c9849dc001b4453bba7b6da8d5f2095f7`:
429/429 tests, 26 checker invocations (388 grouped + 223 separate),
both official source admissions and unchanged old lock rows verified,
source freeze before/after exact, all three catalogs match. No remaining
findings in bounded scope. [Evidence](evidence/R03_LINUX_WAVE27/).

206 registered codec profiles / 192 distinct mapped codec directions
(+2); 13 parsers and 15 BSFs (+3). VP8 E and H.263 D inter paths extend
existing directions. This is diagnostic scope, not full source parity.
Full release checker BLOCKED, zero verified gates, release not authorized.
