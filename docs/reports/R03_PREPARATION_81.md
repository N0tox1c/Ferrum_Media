# R03 Wave81: native SBC, temporal RoQ, HEVC RExt weighted B pyramid, DTS alternate LFE and DTS-to-PTS

Bounded native Rust implementation, independently checked with FFmpeg 9.1.
No full R03, API/ABI, all-platform or release acceptance claim.

- Native SBC standard sync 0x9c codec D/E on 16/32/44.1/48 kHz,
  16 blocks, 8 subbands, loudness allocation. Supported D mono and
  joint stereo at all four rates, nonjoint stereo at >=32kHz;
  bounded bitpool 2..53. Native E mono bitpool32 and joint stereo53.
  Exact single-frame extent, CRC, contiguous sample-clock timestamps,
  output quota, reset and transactional state. Native scalar backend
  crossread with FFmpeg9.1 from native and foreign wire. Explicit PCM
  tolerance, not bit-exact (maximum error <=6 LSB, RMS <=1.5 LSB);
  native source quality gate correlation >=0.97 and RMS <=1500 LSB
  after fixed73-frame codec delay, silence checked separately.
  60 groups and 18 rejects. Observed crossread maximum 4 LSB / RMS
  1.43886 LSB; minimum non-silent source correlation .9712169, maximum
  source RMS 1397.21 LSB. Foreign bitpools 18/28/42 and native
  32/53 tested; admission range is not exhaustive quality qualification.
  No mSBC, dual-channel, SNR allocation,
  general packetization/carrier or Bluetooth conformance certification.
- Separate sequential id RoQ temporal native YUV444P8 full-range D/E;
  30fps, dimensions 16..256 multiples16, 1..32 frames, persistent
  codebook prefix updates, two-back MOT skip (second-frame fallback),
  signed mean FCC 8x8/4x4 motion. Native E exact-motion search ±4,
  skip/VQ and intra refresh every eight frames, no temporal reference
  through skipped pre-refresh content. 48 groups/207 rejects, 361
  frames, native E 12,375 exact-motion and 20,700 skip blocks.
  All structured native reconstruction and three actual independently
  encoded FFmpeg9.1 temporal sequences exact within scoped fixtures.
  Sequential only; random seeking, recovery and full RoQ parity excluded.
- Three native HEVC Range Extensions weighted reference B-pyramid GOP4
  D profiles: YUV420P12LE, YUV422P10LE, YUV444P12LE; aligned16
  geometry 32..128, 25fps, closed GOP4, 5..17 frames. Genuine x265 RExt
  temporal foreign packets, explicit weighted L0/L1 and actual
  multireference operation. 12 groups/144 rejects, 132 frames incl 90 B,
  75 actual multireference weighted B, 1,177,526 nonzero lower-bit
  B samples. Exact reconstructed planes and PTS against FFmpeg9.1.
  No general RExt E or arbitrary profile support claim.
- Native DTS core alternate exact named 2.1 / 3.1 / 4.1-side at each
  24/32/48kHz, 1536kbps raw BE NPR, mode2 LFE, canonical speaker
  maps, distinct hints, exact AMODE/LFE header preflight. Existing
  DTS providers extended, not counted as new registration. 45 groups/
  84 rejects incl 30-frame compaction; native encoder wire independently
  crossread with FFmpeg9.1 (fullband noise min48.65636794dB, impulse
  min38.31759851dB, LFE min28.91063158dB, native/external S32 peak
  2155 and per-lane relative 4.6649041e-5). FFmpeg DCA encoder converts
  tested 2.1 to stereo and other requested layouts to 5.1(side);
  nine exact-layout foreign admission rejects, no foreign same-layout
  encoder parity or DTS-HD claim.
- Native dts2pts structural AVC BSF: reconstruct presentation timestamps
  from contiguous DTS-only, explicit frame-period timebase with duration1,
  single closed initial IDR GOP, type0 modular POC up to two
  nonreference B between anchors with one-tick decode delay or
  low-delay type0/type2 I/P. 27 groups/12 rejects; exact FFmpeg9.1
  PTS reconstruction including final frame, payload/flags/metadata
  preservation. No repeated IDR, ref B pyramid, HEVC, variable timebase
  inference, or complete entropy validation claim.

SBC dependencies are official MIT nanoaudio-core=0.1.0 and
nanoaudio-sbc=0.1.0. Official archive SHA256
`1b74a376bebf8ae8cc2b0fd16441e87f5834467252c85c540b88ac948064f4e6`
and `3000876c9f8d533a20b17cb855b6745b19e9ef8ab73b5f3b53c34667b8c321cd`.
Exact registry index and archive members retained (14+11 text files).
Original declared Rust MSRV 1.89; local scalar-only adaptation compiled
with pinned Rust1.85.1, not a claim of upstream MSRV support.
Core source byte unchanged; patch only Cargo metadata. SBC patch only
Cargo metadata and existing scalar-path dispatch, excludes SIMD/wide
dependency. Exact zero-fuzz/no-offset pristine reproduction and
historical lock chain checked; Wave81 adds exactly two local package
rows and two root dependency edges, exact reverse restores Wave80 lock
`a5cd47690697249c029aadbdb3a7b136e50133b5c22cd3d7be06d4f19d4a8667`.
Prior receipts unchanged; MIT licenses preserved. See
[detailed admission](../../drafts/r03/dependency-provenance/WAVE81_SBC.md).
No FFmpeg runtime. Core/R02/MP4 clip unchanged. No patent clearance,
general carrier or process-wide memory bound inferred.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: debug and release each 770/770 Rust tests,
461/461 checker invocations, 13,905 grouped scenarios +23,141 separately
counted expected rejections = 37,046/37,046 each.
Five new checker invocations: 192 positive groups and 465 rejects.
Frozen manifest 8,327 paths SHA256
`07283a4ba8f6ed0f1263fbbdff587e6b66febafb3d838680ab25c56f6be46447`.
Lock SHA256 `10cf83e675593dede24762daa7538e1ba8461efbc04b28377f57292de123cdd9`.
Debug candidate `8d2f6e1899375d295ce149853afaa66b70310acfed30c63376348d47bddc7ba9`;
release candidate `68b431cbcbd6fd676896ae48a3028a75240288b7425e95d2f1df166eb06be9c8`.
Independent separate debug verifier
`450e41e88d2ffc2c3a90410f859e3720ed6111831869f9440a20208cf8188534`:
770/770 Rust tests, 169 checker invocations (5 new +164 regression),
7,643 groups +12,886 rejects; exact manifest pre/post and three
byte-identical catalogs. Provenance 124 locked registry packages,
14 pristine upstream patch admissions and 236 declared non-product
exclusions; exact original nanoaudio archive/index, pristine scalar
patch replays, exact predecessor lock/historical receipts. No scoped findings.

481 registered codec profiles/338 unique native directions, of which
334 map to observed FFmpeg registrations (+2), 47 parser, 44 BSF (+1).
PSX, CSCD, VBLE and QOA native-only encoders. Full R03 OPEN;
full release checker BLOCKED, zero gates verified, no release authorization.
Diagnostic coverage is not a complete upstream feature denominator.
[Evidence](evidence/R03_LINUX_WAVE81/).
