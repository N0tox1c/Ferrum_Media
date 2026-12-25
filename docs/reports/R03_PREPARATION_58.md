# R03 Wave58: DERF DPCM, AC-3/E-AC-3 clocks, registered temporal QTRLE, AVC High B2 multi-GOP, DTS Core BSF

Bounded native Rust implementation, independent FFmpeg 9.1 oracle.
No full R03, API/ABI, all-platform or release acceptance claim.

- Native DERF DPCM D, 22,050Hz mono/stereo, S16LE, signed persistent
  saturated per-channel delta, independently black-box characterized
  nonlinear companding transfer. Strict interleaved byte packets <=4096.
  12 positive groups with 36 native partitions exact and eight rejects;
  authored DERF carrier qualification-only, no native container/encoder.
- Native AC-3/E-AC-3 D expand to 32/44.1kHz mono/stereo alongside
  48kHz. Strict matching fscod, timestamps, existing full-frame profile;
  16 positive groups and 80 rejects. Existing encoder restrictions stay
  unchanged (48kHz only). No multichannel or unqualified profile claim.
- QTRLE temporal now registered as named `rgb-argb-temporal` provider
  `native.qtrle.rgb-argb-temporal.decode`, distinct from intra profile.
  Actual catalog fixture exercises 96 temporal RGB24/ARGB32 frames,
  checked timestamps and frame/packet limits, backpressure, drain/EOF,
  epoch reset, recovery, discontinuity and unsupported negotiation.
  No native MOV demux/encoder. Prior direct module regression retained.
- Native AVC High CABAC B2 multi-GOP E: fixed seven-frame GOP x2/x3,
  25fps, 16..128 16-aligned I420, global signed PTS/DTS, local SPS/PPS,
  POC/IDR reset. Four sequences 70 frames (10 IDR,20 P,40 non-reference
  B), 510,720 reconstruction bytes exact versus FFmpeg9.1; all ten
  GOPs independently decoded identical standalone. Worst source
  reconstruction peak14/RMS1.973, 14 rejects; no generic AVC conformance.
- Native DTS Core extraction BSF `dca_core`: limited BE16 core and
  structurally checked short EXSS substream-zero framing. 24 groups
  (3 rates x mono/stereo x core-only or short synthetic EXSS), packet
  hashes/length cross-compared exactly, 78 rejects. No DTS-HD asset,
  audio or CRC validation claim.

No dependency lock or patch changes. FFmpeg only an external test
oracle; test transport and synthetic fixtures do not assert runtime
container support, patent clearance or whole-process memory quota.
Core and previously qualified MP4-clip slice unchanged.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: debug and release each 629/629 Rust tests,
335/335 checker invocations, 6,834 grouped scenarios + 11,321 separately
counted expected rejections = 18,155/18,155 each. Five new checkers,
64 positive groups and 236 rejects, including QTRLE reject_count.
Frozen manifest 7,854 paths SHA256
`0d6f43926efde2d8ba0f4030145ec307456d3cb75b0b3e2aa7f3ef4f3f847b9e`.
Lock unchanged `a4d5b960eab28777341c4e92ecd889c6bc66b527c1fefac0ed01d5e46f1fecf4`.
Debug candidate `45e3b5d881b43a982ba4b8c42b7466a4e5e64290387b54e6c5e3a776c3d3d6a7`;
release candidate `da220adaca91aa55a3c75f05f5252d3e7016829225b79b9d7ce29cb859ea88f0`.
Independent separate debug verifier
`9e040f5833f0f85bb837fc879e8941edaa78831f3bef949819c3ff989af8c9df`:
629/629 tests, 38 checker invocations (5 new +33 regressions),
682 positive groups +1,303 expected rejects; exact manifest pre/post,
three byte-identical catalogs. Provenance: 125 pinned registry packages,
10 pristine upstreams/local patches, 235 declared non-product exclusions.
No outstanding scoped findings. QTRLE registered NativeRust temporal
provider, independent lifecycle and prior intra/temporal fixtures pass.

394 registered codec profiles /291 unique native directions, of which
290 map to observed FFmpeg registrations (+1), 25 parser, 34 BSF (+1).
PSX E remains native-only extension. Full R03 OPEN, full release checker
BLOCKED, zero gates verified, no release authorization.
[Evidence](evidence/R03_LINUX_WAVE58/).
