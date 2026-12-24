# R03 Wave39: ARGO/DK3 ADPCM, MS Video1, TTML, AV1 Professional 12-bit temporal

Bounded native Rust implementation, independent FFmpeg 9.1 oracle.
No full R03, API/ABI, all-platform or release acceptance claim.

- Native ADPCM ARGO D/E: canonical 17-byte per-channel blocks,
  32 frames/group, predictor order 1/2, scale 0..15, mono/stereo
  S16LE 8/16/22.05/32/44.1/48kHz; explicit contiguous clock and stream
  identity, reset and packet allocation bounds, reserved low bits rejected.
  48 groups (36 bidirectional crossreads and 12 independent all-controls),
  2,088 blocks/66,816 scalar samples exact, 36 rejects; source peak8146,
  RMS2442.460 worst synthetic signal, smooth RMS45.024, edges <1.
  No ASF container support.
- Native ADPCM IMA DK3 D: canonical 16-byte stereo sum/difference anchors,
  matching header rates 8/22.05/44.1kHz, two three-nibble groups per three
  payload bytes, saturating predictors and two's complement rematrix.
  Strict zero reserved fields, input <=4096, decoded <=16384, timestamps
  and backpressure. 36 groups, 17,712 stereo frames/35,424 scalar samples
  exact, 27 rejects. WAV only external test transport; no DK3 E or provider.
- Native MS Video1 RGB555-intra D/E: RGB24 full-range reconstructed,
  four-aligned dimensions 4..256, solid/two/eight colors decoding, eight-color
  per-quadrant encoding; no skipped/inter blocks, 8-bit palette or AVI
  container. 12 bidirectional comparisons, 147,456 RGB bytes exact per
  lane, seven rejects, source peak48/RMS3.404386 worst.
- Native TTML E: Plain cue to XML-escaped elementary span with line breaks,
  timing preserved, 1/1000 or 1/1000000 timebases. Seven exact FFmpeg data
  comparisons and frame CRC timing checks, ten rejects. No TTML D, complete
  document/header mux, styling, external resources or ASS/SSA alias claim.
- AV1 Professional YUV420p12LE and YUV444p12LE named hierarchical GOP8
  D/E, fixed 25fps, even 16..160 x 16..128, 1..32 frames, limited range;
  input <=4095, existing 10-bit bounds unchanged. 10 groups, 142 shown,
  50 hidden and 50 show-existing pictures, 3,704,832 native decode bytes
  exact FFmpeg9.1/libdav1d, 14 exact closed GOP restarts, 32 rejects.
  Reconstruction vs source peak39/RMS4.606 (42012), peak121/RMS4.989
  (44412), no broad AV1 conformance claim. Existing AV1 directions unchanged.

No dependency changes. FFmpeg only an external test oracle; test transport
and generated synthetic fixtures do not imply runtime container support.
No patent clearance or global memory-quota claim.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: both debug and release 512/512 Rust tests,
234/234 checker invocations, 2,988 grouped scenarios + 1,800 separate
rejections = 4,788/4,788 each. Six new invocations added 113 groups
and 112 rejects. Checkers executed in separate temporary directories;
all raw statuses retained. Frozen manifest 7,674 paths SHA256
`10a7c51e81ad354856c99e0c89a8489a2cc39cc0ebfea6eaecd38f4973e37d3c`.
Lock unchanged `a4d5b960eab28777341c4e92ecd889c6bc66b527c1fefac0ed01d5e46f1fecf4`;
125 pinned registry packages, 10 pristine upstreams/local patches.
Debug `66eb3744b98bbd71b5634ad1e630030b54ae48b495f0ebeec334841c1fbbbc84`;
release `aafe9bc6f8d9ed83b122f99fbaec7a6812b510d6e67db41faecf03afe3d29dfa`.
Independent separate debug verifier
`31d4fa1aace935e9679dc014bc820ac2f0af02ec496e609ea443cc514ad321c0`:
512/512 tests, 27 oracle invocations, 430 positive groups +494 rejects,
manifest matched pre/post, unchanged dependency provenance; three catalogs
byte-identical across independently compiled binaries. All six new checks
and 21 prior regressions passed. No outstanding scoped findings.

274 registered codec profiles /224 native directions, of which 223
map to observed FFmpeg registrations (+6); 23 parser and 24 BSF
registrations unchanged. PSX E remains native-only extension. Full R03
OPEN; full release checker BLOCKED, zero gates verified, no release authorization.
[Evidence](evidence/R03_LINUX_WAVE39/).
