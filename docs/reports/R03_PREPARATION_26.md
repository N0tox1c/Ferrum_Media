# R03 Wave26: mainstream codec directions and bitstream filters

This bounded native-Rust Linux qualification slice prioritizes major
missing codecs, selected interoperable profiles, and visible runtime
behavior rather than rare formats. FFmpeg 9.1 is an independent test
oracle only. No FFmpeg runtime dependency, full upstream codec parity,
container compatibility, all-platform acceptance, or release claim.

## Implementation scope

- WavPack v4 lossless PCM16 mono/stereo D/E, all 15 standard sample
  rates 6–192 kHz, complete independently bounded blocks, CRC checks,
  explicit sample clock/epoch and Fast decorrelation encoder. No
  PCM24/32, multichannel, hybrid, float, correction data or container.
- MPEG-4 Part 2 I-only and H.263 baseline I-only progressive 8-bit
  I420 D/E, completely independent pictures. MPEG-4 rectangular
  macroblock-aligned 16–256 extent, in-band VOL checks, square pixels,
  baseline tools, fixed Q5. H.263 standard subQCIF/QCIF/CIF and
  fixed Q5. No P/B reconstruction, rate control, optional tools,
  malformed or merged pictures. Bounded third-party calls with panic
  containment. Strict MPEG-4 VOS next-start-code stuffing.
- VP8 shown independent intra/keyframe E via oxideav-vp8 0.2.7;
  I420 limited BT.601 even/odd extents 16–320 by 16–240,
  fixed qindex8. Decode reconstruction and scoring independently
  checked; no inter encoder, rate control or arbitrary bitstream profile.
- H.264 Main/High non-reference B decode and explicit presentation
  reorder, one active reference per list, single B gap, spatial direct,
  no weighted B, temporal direct, reference B/pyramid, multiple B,
  MMCO or multi-slice. Actual container PTS/DTS required; no invented
  timestamps. Existing default decoder profile unchanged.
- h264_metadata/hevc_metadata AUD pass/insert/remove on a canonical
  self-contained single-IDR single-slice Annex B AU. H264 insert on an
  existing AUD explicitly rejected; HEVC insertion is idempotent.
- filter_units removes AVC SEI type 6 and HEVC prefix/suffix SEI
  39/40 only from the same constrained Annex B IDR profile.
  This is an explicit choice that discards associated metadata;
  it is not a default filter and does not claim general NAL selectors.

## Source and dependency admission

Four pinned historical MIT Rust codec dependencies:
oxideav-wavpack 0.0.4, oxideav-mpeg4video 0.1.8,
oxideav-h263 0.0.10, oxideav-vp8 0.2.7. Official independent sparse
registry checksum matching, pristine source verification, 188 binary
non-product fixture omissions with path/hash/extent retained,
exact lock delta without movement of prior dependencies, and
existing pinned Rust 1.85.1. See
[Wave26 dependency admission](../../drafts/r03/dependency-provenance/WAVE26_CODECS.md).
No patent clearance inferred.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE; R03 remains OPEN.
Both final offline builds (Rust 1.85.1 x86_64 Linux) passed
423/423 tests and 153/153 differential checker invocations,
1,902 grouped scenario checks + 728 separately counted rejection
checks = 2,630 each. Wave26 new scenarios: 237 grouped + 65
separate. No failures. 6,674 paths frozen and verified before/after:
`910758fc1d3bbce8c5cbbece7ac86309f2d07ce535ed74605bcbee0cf0afe1d7`.
The lock SHA-256 is
`a8fb0c319761983eca551fc61a16f930b6eec9b407be77f8c204be6de9b6a553`.

Final candidate SHA-256 debug
`f99b347740c2fd6ab3b10d4946506375fddfe55782aa90371c69fede82ca3624`;
release
`fd1be12e669f4497abe2339625eba22108e6e98ee38b902b09e0179c47b69103`.

New comparative checks include:
- WavPack 150 groups/8 separate rejections, 450 independent reference
  blocks decoded bit-exact and 450 native Rust blocks independently
  cross-decoded bit-exact.
- MPEG-4/H.263 30 comparisons/25 rejections, maximum reconstruction
  difference 1 and minimum PSNR 37.43 dB in nonflat cases.
- VP8 encode 8 comparisons/4 rejections, 163,101 reconstructed bytes
  exact across independently decoded outputs; maximum source peak
  error 8 and RMS 1.751.
- AVC B 4 real Main/High clips, 98 displayed frames including 40
  B pictures, 1,760,256 bytes bit-exact, 28 separate rejections.
- AVC/HEVC AUD and SEI removal 45 groups, 101,921 exact output
  bytes; duplicate-H264-AUD insert refusal counted within groups.

Independent verifier rebuilt candidate
`87c5b58546e650ce1f47babb70ee524b11a94a077407b49b20ede0588cdddb39`
and passed 423/423 Rust tests, 25 checker invocations (392 grouped,
245 separate rejections), independently verified all four official
archive/lock admissions and exact manifest before/after. All three
catalogs matched. No outstanding findings in this scope.

202 registered codec profiles / 190 distinct codec directions (+7),
13 parser registrations, 12 BSF registrations (+3). AVC B reorder
is an additional profile, not a new codec direction. The diagnostic
source mapping is not a frozen full upstream denominator.
The full release checker reports BLOCKED, zero verified gates and
release not authorized. HEVC E, APE, further audio/video and all-platform
qualification remain open. See [Linux evidence](evidence/R03_LINUX_WAVE26/).
