# R03 Wave30: VVC decode, MLP/TrueHD framing and temporal video profiles

Bounded native Rust implementation, FFmpeg 9.1 used only as oracle.
No claim of full R03, API/ABI, all-platform or release acceptance.

- VVC decoder: actual oxideav-h266 StreamDecoder entropy/pixel reconstruction
  for the Wave29 canonical independent 64×64 YUV420p10LE IDR_N_LP profile.
  Exact VPS/SPS/PPS/PH/IDR header preflight, one layer-0 temporal-id-0
  IDR, 16KiB cap, verified reconstruction geometry/range/POC/count.
  The reference decoded the same independently generated native streams;
  no external independent VVC encoder available, so no general external
  VVC compatibility, inter decode or normative profile claim.
- VVC elementary parser: same exact configuration, concatenated canonical
  access units, bounded 16KiB AU/64KiB feed, arbitrary chunk boundary,
  explicit offsets and unknown timing. No entropy validation or broader
  profile. Independent FFprobe packet size, offset, key and payload hashes.
- MLP / Dolby TrueHD parser: one canonical MLP registry row with TrueHD
  alias; aligned initial major sync followed by major/minor access units,
  12-bit word length, signature, major CRC, substream directory checks,
  exact anchor-relative sample clock, fixed format, explicit EOF/reset.
  Six 44.1/48 kHz-family rates through 192k, limited mono/stereo/5.1
  profiles; MLP FBB common 16-bit layout, no resync, payload decoder,
  ATMOS or full presentation support. High-level syntax source: Dolby
  TrueHD High Level Bitstream Description (2018), sections 2.2, 3.3, 4.1,
  4.2, 4.5: https://developer.dolby.com/globalassets/technology/dolby-truehd/dolbytruehdhighlevelbitstreamdescription.pdf
- MPEG-4 Part2 Simple progressive closed GOP8 I/P encode, explicitly
  named profile, QP3, 25fps, macroblock-aligned 32–256 extents, max32
  frames; actual predicted macroblocks and self-decoded reconstructed
  reference, caller PTS independent of 25Hz elementary time rollover.
  No B/ASP/rate control or other dimensions.
- AV1 hierarchical closed GOP8 encode, explicit named profile, Main I420
  8-bit, 16–160×16–128 even, fixed 25fps, q24, 32-frame epoch cap,
  true delayed temporal-unit output with hidden reference + shown frame
  and show-existing, independent later-GOP restart. TU-level timing (not
  individual hidden-frame DTS). No matching general hierarchical native
  decoder claimed. Existing independent AV1 oracle (libdav1d build) used.
- VP9 profile0 superframe merge BSF: up to seven hidden and one shown
  packet, common DTS/duration, hidden PTS unknown, bounded carry and
  output, exact index rewrite and caller identity. No opaque annotation
  merge, nested index, or entropy decode claim.

No dependency additions or changes; lock and source provenance remain
as Wave29. Actual compatibility check of official amr-nb 0.1.0 with
Rust 1.85.1 failed (unstable let chains, slice_as_chunks, is_multiple_of,
compiler target_feature support). TrueHD native crates found require
Rust >=1.87. Neither admitted; no silent MSRV relaxation. Backend scratch
and parser temporary allocations bounded by narrow caps but not completely
charged to payload budgets. No whole-graph safety/patent clearance claim.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE; R03 remains OPEN. Both final offline builds
(Rust 1.85.1 x86_64 Linux): 457/457 Rust tests, 175/175 checker
invocations, 2,180 grouped scenarios + 906 separate rejection checks =
3,086 per profile. No failures. New 36 groups + 49 rejects; MLP/TrueHD
12 groups include 36 chunking comparisons.
- VVC D: 3 native-stream cross-decode comparisons, 36,864 output bytes
  bit-exact; 7 rejects. No independent external source-generation claim.
- VVC parser: 9 chunkings, 3 real native encoded AUs / 8,786 bytes,
  exact FFprobe boundaries/key/hash; 5 rejects.
- MLP/TrueHD parser: 12 reference-generated streams × 3 chunk sizes
  (1/17/4096), 448 distinct AUs / 1,344 packet comparisons exact in
  offsets, sizes, rate, channel count, duration, PTS/key and payload;
  20 rejected malformed cases.
- MPEG4 I/P E: 4 streams, 53 frames incl 44 P, 731,136 reconstructed
  bytes; source peak ≤17/RMS ≤1.320, native vs FFmpeg max delta2;
  7 rejects. Clock wrap and actual predicted macroblocks tested.
- AV1 hierarchical E: 5 clips 71 shown TUs, 25 hidden references,
  25 show-existing, 7 independently exact closed-GOP restarts,
  617,472 decoded bytes; source peak18/RMS1.105; 5 rejects.
- VP9 merge: 3 independent generated clips, 300 displayed packets,
  23 superframes and 134,508 bytes exact against FFmpeg9.1; 5 rejects.

Frozen 7,314 source paths SHA-256
`f1a6289f8476850d158657f12516e0d9901965f984c45564f7711f7b9d79ee62`.
Lock unchanged `3ba5ff67a7845fe05f70f4799abeced9fad8acd70c928a4d1b4bd3c6c4b8c739`.
Debug `7dda635a5f66039e1c23e3c26cfce877bbecd9bf888ebbcfd0a51d386c41e95f`;
release `533fdacb18a4e1c29a8a17347d3c9a4ed1d9c7c3b33240e4f00270e3a9283f5a`.

Independent separate debug verifier
`3f4aa3fa3955ae629f8869970e48e1817d7686e999a02b1dd6d1bc19a1d747f2`:
457/457 tests, 23 oracle invocations (307 grouped + 184 rejects),
exact 7,314 source hashes before/after, unchanged lock/provenance and
three exact catalogs. No outstanding findings in bounded scope.
[Evidence](evidence/R03_LINUX_WAVE30/).

218 registered codec profiles / 199 distinct mapped directions (+1);
15 parsers (+2) and 19 BSFs (+1). New MPEG4 and AV1 encoder profiles
extend existing directions. Diagnostic mapping is not full upstream parity.
Full release checker BLOCKED, zero verified gates, release not authorized.
