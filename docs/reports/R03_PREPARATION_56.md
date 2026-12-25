# R03 Wave56: high-resolution SMPTE 302M, DTS surround, legacy video, H.264 B-frame encode, trim BSF

Bounded native Rust implementation, independent FFmpeg 9.1 oracle.
No full R03, API/ABI, all-platform or release acceptance claim.

- Native high-resolution SMPTE 302M D/E: explicit Numeric(20|24),
  canonical packed S24LE stereo 48kHz, 20-bit left-aligned low4 zero or
  full 24-bit precision, 1..4096 frames/packet, AES3 block markers.
  72 groups (36 per precision), 112 externally demuxed packets, 564,000
  scalar samples and coded bytes exact; 144 alternate native packet
  subdivisions, 49 rejects. No container or non-PCM processing claim.
- Native DTS Core no-LFE quad(side) at 48kHz and 5.0(side) at 32kHz D/E,
  1536kbit/s, named negotiation and canonical FL,FR,(FC),SL,SR order.
  10 groups, two separate external encode-to-native decode groups,
  14 rejects including wrong speaker identity/unnamed profile. Minimum
  source SNR38.2699 dB impulse (floor30), quad noise48.8413 and 32kHz
  5.0 noise58.4079. Native versus FFmpeg max abs S32 2290, relative RMS
  3.6753e-5. 48kHz 5.0 excluded: noise SNR39.685 below 40dB criterion.
- Native raw Fraps v0 8x2 tiled YUV420P8 full-range BT709 and v1 tight
  bottom-up BGR24 D; native CYUV row-reset YUV411P8 D with three supplied
  16-byte delta tables, exact modulo-256 including negative/wrap values.
  54 groups and 243 rejects cross-compared exactly against FFmpeg9.1.
  No compressed Fraps v2+, repeats, encoders or native AVI support.
- Native AVC High CABAC single closed odd GOP3..17 B1 encoder, 16..128
  aligned I420, buffered until finish, one non-reference B between
  anchors; base QP18 (backend content-adaptive I/B offsets), signed
  PTS/DTS. Four sequences/34 frames/15 B/15 P/4 IDR, reorder depth1,
  actual bidirectional/direct macroblock observations. 363,648 native
  qualification-only reconstruction bytes match FFmpeg9.1, maximum
  source peak10/RMS1.547; eight rejects. No new decoder profile claim.
- Native trim video BSF: whole-packet half-open range by packet index,
  absolute ticks or exact integral milliseconds. Requires known monotonic
  non-overlapping timestamps, pts=dts, all-key, positive duration;
  zero-copy preservation, rejects opaque side data; 36 range groups,
  162 retained packets with exact bytes/CRC/timing/flags, 48 rejects.
  No preroll, relative/partial packet or container trim claim.

No dependency lock or patch changes. FFmpeg only an external test
oracle; test transport and synthetic fixtures do not assert runtime
container support, patent clearance or whole-process memory quota.
Core and previously qualified MP4-clip slice unchanged.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: debug and release each 619/619 Rust tests,
325/325 checker invocations, 6,681 grouped scenarios + 10,894 separately
counted expected rejections = 17,575/17,575 each. Five new checkers,
176 positive groups and 362 rejects. Frozen manifest 7,837 paths SHA256
`2470b1da689baa35577175017cbcecb60ff32fc6fad8aa36fd35d754fc3b0e20`.
Lock unchanged `a4d5b960eab28777341c4e92ecd889c6bc66b527c1fefac0ed01d5e46f1fecf4`.
Debug candidate `561974193745ec72dcf47c06da440a1bf7b1302d2309dac716ca38bd43244ecb`;
release candidate `45f25c7bd26e55184777882e2689868b6d2bfea68020fae04c8aa444b7fe9522`.
Independent separate debug verifier
`d11fd9db3f46f944874d458daa91d3f43c84cf96e3f0b4856a9a403e455c8b7b`:
619/619 tests, 67 checker invocations (5 new +62 regressions),
2,132 positive groups +5,130 expected rejects; exact manifest pre/post,
three byte-identical catalogs. Provenance: 125 pinned registry packages,
10 pristine upstreams/local patches, 235 declared non-product exclusions.
No outstanding scoped findings.

389 registered codec profiles /289 unique native directions, of which
288 map to observed FFmpeg registrations (+2), 25 parser, 32 BSF (+1).
PSX E remains native-only extension. Full R03 OPEN, full release checker
BLOCKED, zero gates verified, no release authorization.
[Evidence](evidence/R03_LINUX_WAVE56/).
