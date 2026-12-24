# R03 Wave40: SSI/AFC ADPCM, MS RLE8, MicroDVD and AV1 monochrome temporal

Bounded native Rust implementation, independent FFmpeg 9.1 oracle.
No full R03, API/ABI, all-platform or release acceptance claim.

- Native ADPCM IMA SSI encoder: persistent zero-initialized predictor,
  mono/stereo S16LE 8/22.05/44.1/48kHz, complete nibble pairs, <=4096
  PCM bytes / <=1024 coded per access unit, deterministic minimum-error
  quantizer. PTS continuity, transactional budget, backpressure and reset.
  24 groups, 49,152 scalar samples native packet crossread exact with
  FFmpeg9.1, 44 rejects, max source RMS777.521; existing D shares predictor.
- Native ADPCM AFC stereo decoder: mandatory explicit 0x10 extra,
  2x9-byte groups -> 16 samples, 8/16/22.05/32/44.1/48kHz, all 16
  filters x16 scales with clipped history, strict clock/identity/metadata
  and bounded 64 groups per packet. 36 groups (12 rate/pattern combos
  x3 chunkings, seven distinct sequences), 294,912 scalar comparisons,
  18,432 blocks exact, 48 rejects. Authored AFC carrier test only, no
  runtime container implementation.
- Native MS RLE8 D/E: explicit `rle8-bgr0-palette-intra` with immutable
  256-entry BGR0 palette, RGB24 reconstruction, complete bottom-up rows,
  dimensions 1..512, D run/absolute with zero pad, E deterministic run-only
  lossless for selected palette, no delta/reference, RLE4, palette changes or
  AVI container. 12 bidirectional comparisons, 403,893 bytes RGB exact in
  each direction, nine rejects. Native encoded size 181,650 vs 107,612
  reference bytes for tested fixtures; no compression parity claim.
- Native MicroDVD D: bounded elementary UTF8 25fps with explicit frame
  clock 1/25; pipe to LF, reject styles, markup/HTML, physical newlines,
  malformed/unknown timing. Seven exact FFmpeg9.1 raw SRT comparisons,
  packet clock/payload and frame CRC final timing checks, 11 rejects.
  No encoder or file demux.
- AV1 monochrome temporal Gray8/Gray10Le/Gray12Le hierarchical GOP8 D/E,
  25fps, even 16..160 x 16..128, 1..32 frames, limited range, Main(8/10)
  and Professional(12). 15 groups; 213 shown, 75 hidden, 75 show-existing,
  2,058,240 native D bytes exact FFmpeg9.1/libdav1d, 21 exact closed-GOP
  restarts, 47 rejects. Reconstruction peak/RMS vs source Gray8 16/2.298,
  Gray10 43/6.182, Gray12 174/21.803. Six new named profiles; existing
  AV1 source directions unchanged.

No dependency changes. FFmpeg only an external test oracle; test transport
and generated synthetic fixtures do not imply runtime container support.
No patent clearance or global memory-quota claim.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: both debug and release 517/517 Rust tests,
241/241 checker invocations, 3,082 grouped scenarios + 1,959 separate
rejections = 5,041/5,041 each. Seven new invocations added 94 groups
and 159 rejects. Checkers executed in separate temporary directories;
all raw statuses retained. Frozen manifest 7,683 paths SHA256
`c792ae461fc446f917007fd3a9adcaeefd5b5cd805a621dacdda5676c6f260e3`.
Lock unchanged `a4d5b960eab28777341c4e92ecd889c6bc66b527c1fefac0ed01d5e46f1fecf4`;
125 pinned registry packages, 10 pristine upstreams/local patches.
Debug `61664ffd78bced6986787d7e9e5f41b2d46061e4d3da89cc932c38ab5458b5e5`;
release `40f4ccc37496700a8810d483ce91beab85b55f85b07868f08dca70c19f369df9`.
Independent separate debug verifier
`ddbc17d9d6817f7b2feed9f4ef4b5450cc6e1d4fb210437a7b10d1833ad8ba1a`:
517/517 tests, 29 oracle invocations, 390 positive groups +451 rejects,
manifest matched pre/post, unchanged dependency provenance; three catalogs
byte-identical across independently compiled binaries. All seven new checks
and 22 prior regressions passed. No outstanding scoped findings.

285 registered codec profiles /229 native directions, of which 228
map to observed FFmpeg registrations (+5); 23 parser and 24 BSF
registrations unchanged. PSX E remains native-only extension. Full R03
OPEN; full release checker BLOCKED, zero gates verified, no release authorization.
[Evidence](evidence/R03_LINUX_WAVE40/).
