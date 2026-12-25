# R03 Wave51: MSZH, SDX2, SAMI, HEVC hierarchical GOP8, high-resolution APE

Bounded native Rust implementation, independent FFmpeg 9.1 oracle.
No full R03, API/ABI, all-platform or release acceptance claim.

- Native MSZH BGR24 bottom-up single-slice D, explicitly checked LCL
  codec-private bytes (no implicit defaults), stored and compressed
  literal/LZ overlapping copy, width divisible by four. Nineteen exact
  externally qualified groups, 53 expected rejects, covering all 32 LZ
  lengths and seven representative distances 1..2047. No encode or
  general container support.
- Native SDX2 DPCM D: mono/stereo signed-square, even absolute and odd
  delta, per-channel persistent predictor with saturation and strict
  packet bounds. Sixty groups and three native packet partitions per
  group, 209,088 scalar samples exact, 102 independent reference packets,
  48 rejects. Synthetic AIFC carrier auto-detected by FFmpeg9.1, not
  a native container/encoder claim.
- Native SAMI elementary subtitle D: canonical unstyled header, one
  SYNC/P paragraph, br line breaks, verified millisecond Start matching
  timestamps. Seven exact oracle groups including packet metadata and
  framecrc; 17 rejects. No CSS/entities/language markup or encoder.
- Native HEVC Main progressive hierarchical closed mini-GOP8 E:
  actual future-reference B pictures, seven per complete interval,
  four temporal layers, signed explicit PTS/DTS. Four clips, 84 frames,
  70 B frames with 70 used future-reference flags confirmed in
  FFmpeg9.1 trace_headers, reorder depth3 independently verified.
  Worst reconstruction peak5/255 RMS0.603, eight rejects. Existing
  HEVC encode direction expanded, not full HEVC conformance.
- APE3990 native D: expanded high sample clocks 88.2/96/176.4/192kHz
  and aligned packet extent through 73,728 blocks, all five modes and
  supported depths/layouts. 124 independent oracle groups, 418,867
  exact PCM scalar values; 16 rejects including 73,729 blocks, explicit
  clock and negative starting PTS. Qualification-only synthetic
  carriers, no runtime APE encoder or general container claim.

No dependency lock or patch changes. 125 pinned registry packages, 10
pristine upstreams/local patches and 235 declared non-product exclusions
checked. FFmpeg only an external test oracle; test transport and synthetic
fixtures do not assert runtime container support, patent clearance or
whole-process memory quota. Previously qualified MP4-clip slice preserved.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: debug and release each 583/583 Rust tests,
300/300 checker invocations, 5,953 grouped scenarios + 9,088 expected
rejections = 15,041/15,041 each. Five new checkers, 214 groups and
142 rejects. Frozen manifest 7,793 paths SHA256
`766a4f0f5e2d2a907ec8d9c5a82121a9fb4b326f57637dfdaace4fe0587bf9e0`.
Lock unchanged
`a4d5b960eab28777341c4e92ecd889c6bc66b527c1fefac0ed01d5e46f1fecf4`.
Debug candidate
`72f7f27560e1d8ea354687d3eb527838b9eb4b4ec55ce60beda3b9b8f6b5b2cf`;
release candidate
`aaba3ba8e71f7901163d6999e93f62d2c8323f5cbd0d58418fff7f05f538788b`.
Independent separate debug verifier
`e52568a6eb08cb1787d666e05bd45bce72f5c9216475f571e051ce0cf721d3d0`:
583/583 tests, 35 checker invocations (5 new +30 regressions),
1,564 groups +3,451 expected rejects, exact manifest pre/post and
three byte-identical catalogs. Provenance passed, no patch changed.
No outstanding scoped findings.

360 registered codec profiles /269 native directions, of which 268
map to observed FFmpeg registrations (+3), 25 parser, 28 BSF.
PSX E remains native-only extension. Full R03 OPEN, full release checker
BLOCKED, zero gates verified, no release authorization.
[Evidence](evidence/R03_LINUX_WAVE51/).
