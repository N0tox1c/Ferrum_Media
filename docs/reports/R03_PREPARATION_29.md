# R03 Wave29: VVC, Vorbis, DTS and inter profiles

Bounded native Rust implementation, FFmpeg 9.1 used only as oracle.
No claim of full R03, API/ABI, all-platform or release acceptance.

- VVC first transform-intra encoder: independent 64×64 YUV420p10LE
  picture, fixed QP12, canonical sample range, Annex-B IDR. FFmpeg
  decodes actual generated coded pictures; profile signalling numeric 0,
  not a normative Main10 profile claim. No VVC decoding, inter or other
  geometry qualified. Source mapping is libvvenc algorithm only, not
  library ABI or options compatibility.
- Vorbis I whole-stream encoder: 44.1/48 kHz mono/stereo F32LE,
  normalized finite PCM, 1,024–8,192 samples/channel aligned to 256,
  fixed 512/512 block lengths, explicit contiguous sample PTS. Real raw
  packets with Xiph-laced headers in first packet configuration side data,
  zero-duration priming packet and exact 256-step granules. Ogg wrapping
  solely for qualification; no general container API/streaming encode or
  arbitrary block, rate, quality, trim or coupling support.
- DTS Core encoder: 48k mono/stereo S32LE input, exact frames of 512
  samples, raw BE 768 kbps 1,024-byte packets, bounded three-frame
  lookahead and drain, contiguous caller clock, transactional state.
  No DTS-HD/LFE/extensions/other rates or padding.
- HEVC Main10 transform-intra independent IDR, 16–128 aligned16,
  YUV420p10LE QP12; no ten-bit inter encoder claim.
- Theora 3.2.1 explicit closed-GOP8 I/P enc profile with real motion
  estimation and reconstructed filtered reference, 25fps I420 aligned
  macroblocks, fixed q63, explicit headers, independently verified GOP
  restart. No Ogg integration or general rate control/profile parity.
- Opus metadata: mapping-family 0 version 1 OpusHead signed gain
  replacement, unchanged raw packet and caller timing. VP9 metadata:
  profile 0 shown keyframe color space 0–5 + range, no inter, superframe
  or RGB profile. Typed executable catalog and lifecycle constraints.

Four exact historical MIT registry sources: Vorbis 0.0.12, Ogg 0.1.9,
H266 0.0.10, Pixfmt 0.1.11. All 347 original text archive members
verified in vendor/extras; no omitted members; prior lock graph unchanged.
Pixfmt featureless transitive has unsafe code in raw/SIMD converters;
qualified VVC direct PictureBuffer / encoder path does not invoke them.
No blanket memory-safety/allocator or patent clearance claim. Backend
scratch memory is bounded by geometry/sample limits but is not fully
charged to the application's payload budget.
[Dependency evidence](../../drafts/r03/dependency-provenance/WAVE29_CODECS.md).

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE; R03 remains OPEN. Both final offline builds
(Rust 1.85.1 x86_64 Linux): 446/446 Rust tests, 169/169 checker
invocations, 2,144 grouped scenarios + 857 separate rejection checks =
3,001 per profile. No failures. New comparisons 81 groups + 34 rejects.
- VVC E: 3 groups, 3 IDR, exact 10-bit extents; max peak 14 RMS 3.425,
  5 input rejections. Unspecified profile signalling.
- Vorbis E: 6 groups, 1,024/4,096/8,192 sample inputs, exact decoded
  sample counts; silence exact; min impulse SNR 30.27 dB, min tone
  diagnostic SNR 45.81 dB, no gain/shift normalization; 9 rejects.
- DTS E: 8 groups, 74 packets/75,776 bytes, 56,832 interleaved S32 samples;
  min non-silent SNR 36.10 dB, native vs independent FFmpeg max delta
  2,408 S32, relative RMS ≤3.93e-5; 6 rejects.
- HEVC Main10 E: 4 groups, verified Main10 and actual 10-bit reconstruction,
  max peak 15, RMS 3.765; 4 rejects.
- Theora GOP8 E: 4 clips / 38 pictures, 30 real P packets,
  354,816 plane bytes bit-exact native vs FFmpeg, 4 closed-GOP restarts
  bit-exact, max source peak 8 RMS 1.362; 4 rejects.
- Opus/VP9 BSFs: 56 groups (20 gain and 36 color settings), 6 rejects.

Refrozen 7,302 source paths manifest SHA-256
`a4652c2e0f1bc46d9047352c789381d4528fa7e0644b4219eb0c78a0033c39c5`.
Lock SHA
`3ba5ff67a7845fe05f70f4799abeced9fad8acd70c928a4d1b4bd3c6c4b8c739`.
Debug binary
`58560a74919dab6f0e81858b877eb9c02906afbdd090e49ae3fd8b1feaea11a8`;
release
`5e3dc3277213592feed2cf410a339b7207babcebc5d6afa40f400ec55d0e5694`.

Independent separate debug verifier
`1763bca4b046a86a6808d1862182c69bdab11a01b1d16ddcd8e2e29686695e20`:
446/446 tests, 30 comparisons (544 grouped + 234 rejects), exact 7,302
source hashes before/after, 4 official admissions, previous lock graph
and all 3 catalogs checked. Stale count assertion (16 BSFs) caught in
pre-fix independent check, corrected to 18 with explicit new IDs and
all final checks rerun. No outstanding findings in bounded scope.
[Evidence](evidence/R03_LINUX_WAVE29/).

215 registered codec profiles / 198 distinct mapped directions (+3);
13 parsers and 18 BSFs (+2). HEVC Main10 and Theora inter expand existing
encoder directions. Diagnostic mapping is not full upstream parity.
Full release checker BLOCKED, zero verified gates, release not authorized.
