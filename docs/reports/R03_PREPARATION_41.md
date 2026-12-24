# R03 Wave41: AICA/THP ADPCM, RPZA, DVD SPU framing and FFV1 v3

Bounded native Rust implementation, independent FFmpeg 9.1 oracle.
No full R03, API/ABI, all-platform or release acceptance claim.

- Native ADPCM AICA D: low nibble first, contiguous packet planes per
  channel, persistent clipped Yamaha adaptive history, mono/stereo
  S16LE 8/16/22.05/32/44.1/48kHz, 1..4096 bytes/lane, bounded fixture
  64KiB, strict clock/identity, output quota, backpressure and reset.
  60 groups, 332,532 scalar comparisons/170 actual FFmpeg reference
  packets exact, 48 rejects. Explicit decoder with test-only raw U8
  carrier, reference packet timing and sizes verified; no AICA E.
- Native ADPCM THP/THP_LE D: self-contained BE/LE headers, complete
  8-byte channel blocks to 14 frames, mono/stereo S16LE 32/44.1/48kHz,
  4096 coded and 16KiB output caps, signed coefficient range [-4096,4096],
  predictor 0..7, scale 0..12, explicit anchor history and sample clock.
  108 differential groups (54 per codec), 20,160 frames/30,240 scalars
  exact, 108 rejects. FFprobe verifies one test packet, no runtime THP
  container, extradata or partial tails.
- Native RPZA intra D/E: RGB555 wire full RGB24, 4..256 four-aligned
  top-down blocks, single complete 0xe1 chunk. D solid run/raw16/explicit
  or implicit four-color, E solid runs/raw16 nearest5-bit, no skip or
  reference or container. 12 bidirectional comparisons, 147,456 RGB
  bytes exact per direction, two extra four-color decoding cases with
  240 exact bytes; eight rejects, source peak4/RMS2.417654.
- Native DVD subtitle elementary framing parser: ordinary 16-bit SPU
  size and valid control extent, no RLE, commands, palette, timing recovery,
  demux or extended-size. 24 groups (four oracle splits x six candidate
  chunkings), five unique SPUs, seven rejects. Synthetic MPEG-PS PES only
  reference fixture; tests compare FFprobe parser-combined bytes and
  reference PTS, product parser reports byte positions without invented PTS.
- Configured FFV1 v3 decode, named `v3-single-crc`: caller extradata, strict
  range-default version 3 microversion 4, CRC ec1, one complete progressive
  independent YUV420p8 keyframe, fixed 25fps and <=1,048,576 pixels.
  Five FFmpeg9.1 independent odd/even geometries 16x16,33x29,64x48,
  129x97,256x144; 80,638 bytes exact source/FFmpeg/native. 35 rejects,
  including malformed CRC, truncation/trailing data, nonzero error status
  and padded config with corrected CRC, ec0, multi-slice, custom coder,
  non-key and oversized shape. No encoder or interframe/multi-slice/RGB
  support, no broad FFV1 conformance claim.

No dependency lock changes or new packages. Updated existing codec_ffv1
0.1.0 strict patch with CRC-first bounded configured v3 single-slice
entry and header/extent checks, preserve prior legacy v0/v1 path and
pristine vendor. See `drafts/r03/dependency-provenance/wave41-ffv1-patch.json`.
New diff SHA `f2c4ede16d0f0c66b7ee8c52025269591f13c161544478502b8919eb1eb098f3`,
patched decoder SHA `b407bb716200d180e302e02cce309de00810dc77e6fa3c57c70151428acc9bf4`.
Independent exact replay from pristine with --fuzz=0 matched all 34 patched
files; predecessor patch/file SHA chain verified. Generated diff retains
literal unified-patch context spaces; product source diff check clean.
FFmpeg only an external test oracle; test transport and synthetic fixtures
do not imply runtime container support. No patent clearance or global
memory-quota claim.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: both debug and release 523/523 Rust tests,
246/246 checker invocations, 3,293 grouped scenarios + 2,165 separate
rejections = 5,458/5,458 each. Five new invocations added 211 groups
and 206 rejects. All raw statuses retained. Frozen manifest 7,694 paths
SHA256 `f9b109fcb8fd46c20b78c1f1fcc33873eeb9f6b7080b4481c04062524f2e3052`.
Lock unchanged `a4d5b960eab28777341c4e92ecd889c6bc66b527c1fefac0ed01d5e46f1fecf4`;
125 pinned registry packages, 10 pristine upstreams/local patches.
Debug `2c4dfb69e39eee4570b9d4b2c313665d114249852d435cc3a025a59db02c4367`;
release `94b7e53e1977fd93b4f71b6cac35336c5a910ae4ee1d3a4c855387b556786934`.
Independent separate debug verifier
`3e4900b1be22c86baba1fe26f3a237d2c80afcb1bf1859580455d2d165b1a075`:
523/523 tests, 26 oracle invocations, 511 positive groups +605 rejects,
manifest matched pre/post, final FFV1 patch exact pristine replay, three
catalogs byte-identical across independently compiled binaries. All five
new checkers and 21 prior regressions (including legacy FFV1) passed.
Transient pre-freeze concurrent integration compile was not qualification.
No outstanding scoped findings.

291 registered codec profiles /234 native directions, of which 233
map to observed FFmpeg registrations (+5); 24 parser (+1) and 24 BSF
registrations. PSX E remains native-only extension. Full R03 OPEN;
full release checker BLOCKED, zero gates verified, no release authorization.
[Evidence](evidence/R03_LINUX_WAVE41/).
