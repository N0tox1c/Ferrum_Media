# R03 Wave52: RoQ DPCM, packed RGB10, RealText, AAC clocks, HEVC hierarchical GOP4 decode

Bounded native Rust implementation, independent FFmpeg 9.1 oracle.
No full R03, API/ABI, all-platform or release acceptance claim.

- Native RoQ DPCM audio decoder: fixed 22,050Hz mono/stereo, strict
  chunk framing and signed per-packet anchors; saturated square deltas.
  40 groups, 120 packets, 99,840 scalar PCM samples exactly reproduced,
  25 expected rejects. The reference RoQ carrier is qualification-only;
  no native container or encoder claim.
- Native r210 and r10k packed RGB10 D/E: big-endian words, strict
  RGB48LE upper ten bits (low six zero), r210 64-pixel aligned stride,
  r10k tight stride, zero reserved bits, bounded dimensions/extent.
  60 groups, 2,060,796 coded bytes match external encoder output;
  3,071,988 decoded raw bytes exact in each cross-read direction,
  264 expected rejects. No scaling, conversion or arbitrary padding.
- Native RealText elementary subtitle D: canonical unstyled window
  header, explicit matching begin/end centisecond timestamps, one cue per
  packet, br line breaks and optional final window closure. 14 grouped
  oracle comparisons, 17 rejects. No styled text, entities or encoder.
- Existing AAC-LC native encoder profile expanded to 32/64/88.2/96kHz
  alongside 44.1/48kHz, mono/stereo, explicit ASC, 1024-sample submissions,
  fixed 256 kbps/channel target, priming/drain preserved. 16 groups and
  five rejects. Worst source SNR 46.047 dB, peak error 0.015597;
  cross-read with FFmpeg9.1 >=127.409 dB and peak error <=1.64e-7.
  No arbitrary bitrate, other object types or general container gapless.
- Native HEVC Main/Main10 progressive hierarchical closed GOP4 D:
  genuine future references and reorder depth two, signed display PTS.
  Six independent fixture sequences, 102 frames, 72 B frames with 96
  actual future-reference flags; all reconstruction planes exact,
  including ten-bit low bits; 48 rejects. The independently generated
  x265 fixtures use the pinned fixture producer; exact decode oracle
  is FFmpeg9.1, not the producer. No full HEVC conformance claim.

No dependency lock or patch changes. FFmpeg only an external test
oracle; test transport and synthetic fixtures do not assert runtime
container support, patent clearance or whole-process memory quota.
Shared core and previously qualified MP4-clip slice unchanged.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: debug and release each 588/588 Rust tests,
305/305 checker invocations, 6,089 grouped scenarios + 9,447 expected
rejections = 15,536/15,536 each. Five new checkers, 136 positive groups
and 359 expected rejects. Frozen manifest 7,801 paths SHA256
`0d32b673fded3e2f29e3cee58f6dc23bd95e679418d6585038d76d6082499e7b`.
Lock unchanged `a4d5b960eab28777341c4e92ecd889c6bc66b527c1fefac0ed01d5e46f1fecf4`.
Debug candidate `cc09963ec895dc2880d750958b8e3f0f38edf3b0a6d81107e7f92a3cb95555b9`;
release candidate `a89e4b291f41b91cc2c009a4e73cc0ff4c6cd7bb4551927afc585116b9e4b8b8`.
Independent separate debug verifier
`2f2caf87dd80bdf094e9b0dc0f867acb4d77af71bd5553dd7c281b914c3edd1b`:
588/588 tests, 36 checker invocations (5 new +31 regressions),
1,406 positive groups +3,603 expected rejects; exact manifest pre/post,
three byte-identical catalogs. Provenance: 125 pinned registry packages,
10 pristine upstreams/local patches, 235 declared non-product exclusions.
No outstanding scoped findings.

368 registered codec profiles /275 distinct native directions, of which
274 map to observed FFmpeg registrations (+6), 25 parser, 28 BSF. PSX
E remains native-only extension. Full R03 OPEN, full release checker
BLOCKED, zero gates verified, no release authorization.
[Evidence](evidence/R03_LINUX_WAVE52/).
