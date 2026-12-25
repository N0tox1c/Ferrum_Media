# R03 Wave53: RoQ DPCM encoder, packed professional formats, MP3 32kHz, HEVC GOP8 decode, VVC AUD

Bounded native Rust implementation, independent FFmpeg 9.1 oracle.
No full R03, API/ABI, all-platform or release acceptance claim.

- Native RoQ DPCM E, 22,050Hz S16LE mono/stereo, first 1..8 complete
  735-frame blocks, continuation 735 after full eight-block first chunk.
  Quantized signed-square independent recurrence, stereo high-byte
  anchors; 80 groups, 760 chunks, 1,300,950 input scalar samples:
  candidate packet bytes match FFmpeg9.1; reference decode extent verified.
  Native decoder cross-read equality in 20 groups whose packets fit the
  existing 4096-byte D profile. 14 rejects; no padding or native mux.
- Native AVrp packed RGB10 little-endian D/E, RGB48LE upper ten bits,
  zero-padded 64-pixel-aligned rows. Native 012v (zero12v source
  registration) packed YUV422P10LE D, tight six-pixel-aligned rows;
  FFmpeg yuv422p16le output verified by exact sample shift. 48 groups
  (30 AVrp, 18 012v), 200 rejects. AVrp candidate bitstream identical
  to reference encoder, pixel cross-read exact. No 012v encoder.
- Existing MP3 MPEG-1 Layer III CBR128 E expanded to 32kHz mono/stereo,
  576-byte frames with explicit gapless timing; preserves 48kHz and
  rejects 44.1kHz. Six positive groups, six rejects. Minimum SNR
  27.8947 dB, gated silence RMS <=0.002901, reference decoded extent
  and 1057-sample priming verified. No VBR, mux, arbitrary bitrates or
  libmp3lame API/option parity.
- Native HEVC Main/Main10 GOP8 single-midpoint B-pyramid D, reorder
  depth two (not the native fully dyadic GOP8 encoder schedule). Eight
  independent fixture sequences of 9,17,25,33 frames at each depth,
  168 frames, 140 B frames and 200 actual future-reference flags;
  reconstruction planes and signed output PTS exact, 64 rejects.
- Native VVC metadata AUD pass/insert/remove BSF fixed Wave29 single-IDR
  I-only 64x64 Annex B geometry; reproduces 4-to-3-byte start-code
  normalization for PH and slice; preserves packet timing, key, position
  and tags. 27 exact wire/pixel/hash/key oracle groups, 90 rejects. No
  general entropy validation, other VVC profiles or option parity.

No dependency lock or patch changes. FFmpeg only an external test
oracle; test transport and synthetic fixtures do not assert runtime
container support, patent clearance or whole-process memory quota.
Shared core and previously qualified MP4-clip slice unchanged.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: debug and release each 594/594 Rust tests,
310/310 checker invocations, 6,258 grouped scenarios + 9,821 separately
counted expected rejections = 16,079/16,079 each. Five new checkers,
169 positive groups and 374 rejects; the new MP3 checker's six labeled
reject cases are counted separately from its six positive cases.
The initial existing fixed-size BSF catalog test expected 28 entries and
failed as the catalog grew to 29; corrected the explicit count and added
an assertion for the new native.vvc_metadata registration. Full retest
and independent review bind only the corrected frozen candidate.
Frozen manifest 7,810 paths SHA256
`f29fbb9e0d9be4425003d608792308b4ba5189762cd7f0fd6560b99f62eb9db3`.
Lock unchanged `a4d5b960eab28777341c4e92ecd889c6bc66b527c1fefac0ed01d5e46f1fecf4`.
Debug candidate `e6812911490e3de64b8560cf97b3f35185691ee20303424ddf52a69c49d18276`;
release candidate `39451656238988474d47032e817374f018912a917982259abacf7d2311d0378f`.
Independent separate debug verifier
`132eb2630068cda3c03af5cb5fdb970699d24f4dd755b166e1866bb905078036`:
594/594 tests, 46 checker invocations (5 new +41 regressions),
1,629 positive groups +4,000 expected rejects; exact manifest pre/post,
three byte-identical catalogs. Provenance: 125 pinned registry packages,
10 pristine upstreams/local patches, 235 declared non-product exclusions.
No outstanding scoped findings.

374 registered codec profiles /279 native directions, of which 278
map to observed FFmpeg registrations (+4), 25 parser, 29 BSF (+1).
PSX E remains native-only extension. Full R03 OPEN, full release checker
BLOCKED, zero gates verified, no release authorization.
[Evidence](evidence/R03_LINUX_WAVE53/).
