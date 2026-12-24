# R03 Wave42: DTK/EA ADPCM, SMC, DVB subtitle framing, FFV1 v3 encode

Bounded native Rust implementation, independent FFmpeg 9.1 oracle.
No full R03, API/ABI, all-platform or release acceptance claim.

- Native ADPCM DTK stereo D: 8/16/22.05/32/44.1/48kHz S16LE,
  canonical mirrored control bytes, 4 filters x16 shifts, 32B/28 sample
  blocks, clipped predictor with unclipped Q6 history, low-left/high-right
  nibble, <=64 groups per packet and bounded fixture, strict clock/identity,
  backpressure, quota and reset. 54 groups (18 rate/pattern combinations
  x3 chunkings; eight distinct coded streams), 387,072 scalar/6,912 block
  comparisons exact, 60 rejects. Explicit FFmpeg forced decoder and
  raw U8 test carrier; no runtime container or encoder.
- Native ADPCM IMA EA EACS and SEAD D. EACS 4+8*channel anchor
  count header, step indices then signed predictors; SEAD headerless
  zero-initial persistent state distinct shift6, stream/epoch continuity,
  transactional quota. Mono/stereo S16LE 8/22.05/44.1/48kHz, complete
  nibble pairs, body <=1024, output <=4096 bytes, exact PTS/duration.
  192 groups (96 per codec), 41,472 scalar samples exact, 96 rejects
  (EACS64, SEAD32), one raw reference packet per comparison.
- Native QuickTime Graphics SMC D/E: explicit `smc-bgr0-palette-intra`,
  immutable supplied 256 BGR0 palette, RGB24, 4..256 four-aligned top-down
  complete raster. D solid/2/4/8/16-color, local initialized codebook
  references without wrap, one/two-block repeat within frame, no skips,
  reference or mutable palette. E lossless chosen colors solid/16-color raw
  only. 12 bidirectional comparisons, 147,456 RGB bytes exact per direction,
  three manual repeat/extended-solid D cases 1,296 bytes exact, ten rejects.
  Native 46,104 coded bytes vs 22,925 oracle; no compression parity claim.
- Native DVB subtitle elementary framing parser: strict 0x20/stream-id0
  prefix, one page ID, composition first, final empty end-of-display-set,
  0xff terminal, 65535 bytes/128 segments max. Three streams (3/5/9 display
  sets) x six candidate chunkings = 18 groups, nine unique sets, ten rejects.
  Authored MPEG-TS PAT/PMT DVB descriptor/PES only reference transport;
  FFprobe verifies stripped segment bytes, sizes and reference PTS versus
  no-parser fields. No TS/PES demux, bitmap decode or invented timestamps.
- Configured FFV1 v3 E named `v3-single-crc`: explicit canonical 27-byte
  caller-negotiated config SHA
  `d1b800a1f9d904cb2ac4f8eaef9cd3bca394e92184ea6d2aa54633ac1b1aff04`,
  fixed 25fps independent keyframes, YUV420p8 v3 range-default one slice CRC,
  <=1,048,576 pixels, packet <=4MiB. Ten groups (five odd/even geometries x
  mixed/flat synthetic patterns), 161,276 exact decoded bytes from native
  E decoded by FFmpeg and native configured D, 27 rejects. Fixture-only AVI;
  no container, interframe, multiple slices or other profile claim. Existing
  configured v3 D and legacy FFV1 regression retained.

No dependency lock or backend patch/receipt changes. FFmpeg only an external
oracle; test transport and synthetic fixtures do not imply runtime container
support. No patent clearance or global memory-quota claim.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: both debug and release 529/529 Rust tests,
251/251 checker invocations, 3,582 grouped scenarios + 2,368 separate
rejections = 5,950/5,950 each. Five new invocations added 289 groups
and 203 rejects. All raw statuses retained. Frozen manifest 7,703 paths
SHA256 `5683683d0bbcc090477f9cf32a17d8ede71df387f38cef117ca6a85308858526`.
Lock unchanged `a4d5b960eab28777341c4e92ecd889c6bc66b527c1fefac0ed01d5e46f1fecf4`;
125 pinned registry packages, 10 pristine upstreams/local patches.
Debug `767a29aa0241a8fb515847b69314649f6c9f30e59d774487b2cbf2d77de112c3`;
release `9f5974c80813398e4960c5310abe534b289e2b6cd87da3c099817df4404f7306`.
Independent separate debug verifier
`228da7a984b78d30283ba986e3ad7a0e9334a3836829ee12f05f45333e5e4022`:
529/529 tests, 27 oracle invocations, 780 positive groups +745 rejects,
manifest matched pre/post, unchanged dependency provenance; three catalogs
byte-identical across independently compiled binaries. All five new checks
and 22 near regressions passed, including legacy FFV1 v0/1 and v3 D.
No outstanding scoped findings.

297 registered codec profiles /239 native directions, of which 238
map to observed FFmpeg registrations (+5); 25 parser (+1) and 24 BSF
registrations. PSX E remains native-only extension. Full R03 OPEN;
full release checker BLOCKED, zero gates verified, no release authorization.
[Evidence](evidence/R03_LINUX_WAVE42/).
