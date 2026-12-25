# R03 Wave48: EA R1/R2/R3, FFVHuff gradient, ProRes444 12-bit, WavPack interoperability, PGS merge

Bounded native Rust implementation, independent FFmpeg 9.1 oracle.
No full R03, API/ABI, all-platform or release acceptance claim.

- Native EA R1/R2/R3 ADPCM D: three actual source registrations,
  independently derived canonical count and channel offsets (LE R1/R2,
  BE R3), 28-sample/15-byte groups, R1 two LE anchors, R2/R3 persistent
  predictor, four filters and sixteen scales without rounding. Mono/stereo
  S16LE 8/16/22.05/32/44.1/48kHz, 272 groups/channel and <=4096B packet;
  exact lane extents or canonical zero-tail padding to 4096 below one
  group, strict timing/identity/bounds. 144 groups, 180 reference packets,
  839,496 scalar comparisons exact and 36 unpadded equivalence replays,
  504 expected rejects. No PCM escape/container/encoder.
- Native FFVHuff planar-gradient-progressive D/E: YUV444P8,
  YUV420P10LE/YUV422P10LE gradient predictor, validated complete explicit
  8/10-bit length tables, fixed25fps, even 2..512 x 2..288. 27 dual
  cases and 2,419,200 raw bytes exact per direction, all 27 native
  coded packets wire-byte exact, three arbitrary-table E crossreads
  (5,760 bytes), 32 rejects. Median explicitly excluded; no general
  predictor/adaptive/interlaced claim.
- Native ProRes 4444 progressive 4:4:4 version1 12-bit LE no-alpha D/E
  via pinned backend, separate registrations. Fixed25fps <=32 frames,
  dimensions 16..1920 x 16..1080 full aligned 16x16 macroblocks,
  independent frames, QI2 encode. Strict boundary chroma TR/BL quadrant
  involution corrects the backend wire layout. Six bidirectional groups
  including 1280x720, 6,093,312 raw bytes per direction, 11 expected
  rejects. Source/oracle reconstruction peak9 RMS2.500391, native cross
  peak2 RMS1.414214, external reference cross peak3 RMS1.241901 in
  12-bit-scaled units. Native genuine lower bits tested; FFmpeg ffprobe
  reports 10-bit and requested output is normalized x4, so not an
  independently verified full 12-bit oracle or bitexact lossy claim.
  No alpha, MOV, bitrate/profile certification.
- WavPack FLOAT_DATA interoperability: reconstruct actual low-exponent
  reference extension data with normalization clamp and omitted exponent
  field for literal zero when float_max_exp<25, strict bounded padding
  and primary/extension CRC. 25 actual anchors 0–24 x 8 canonical channel
  counts x 2 rates (44.1/48kHz), 400 external decode groups and 1,787,400
  exact scalar IEEE patterns, 320 expected rejects (160 primary/truncated
  and 160 extension CRC). Previously qualified mono/stereo and surround
  checkers now accept all 44 and 132 groups respectively, recovering 34
  formerly rejected valid groups (8 and 26); negative counts reduced
  from 328 to 320 and 1922 to 1896. Existing registrations, no claim of
  arbitrary foreign FLOAT_DATA/hybrid/container support.
- Native PGS display-set merge BSF: whole PGS segment packets, strict
  single uncropped unforced object with matching PCS/WDS/PDS/complete ODS/END
  or clear PCS/END; same explicit PTS/DTS/duration=0 across parts,
  <=512KiB. Synthetic SUP carrier, independent FFprobe per-packet PTS/DTS
  and hash plus FFmpeg9.1 framecrc and raw data exact. Three groups, 11
  display sets, 40 input segments, 10 expected rejects. No runtime SUP
  demux, RLE rendering or fragmented object support.

No dependency lock or patch changes. 125 pinned registry packages, 10
pristine upstreams/local patches and 235 declared non-product exclusions
checked. FFmpeg only an external test oracle; test transport and synthetic
fixtures do not assert runtime container support, patent clearance or
whole-process memory quota. Previously qualified MP4-clip slice preserved.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: debug and release each 560/560 Rust tests,
285/285 checker invocations, 5,111 grouped scenarios + 8,033
expected rejections = 13,144/13,144 each. Five new checker invocations,
583 groups and 877 rejects; 34 previous expected rejects now valid
decodes, hence net +843 rejects. All raw statuses retained. Frozen manifest
7,768 paths SHA256
`8e79aa205aae3b59d037021181afbd44f55940b639307945fd6e7b4a41946d8a`.
Lock unchanged
`a4d5b960eab28777341c4e92ecd889c6bc66b527c1fefac0ed01d5e46f1fecf4`.
Debug candidate
`95542e310ef0b6d107f4ec95b6033cb3c4dfbdcff5eda49cb1db4a4545dd824c`;
release candidate
`1705f79781bfdab8d07a84df475d7e6b8c372597aee96b8e343f837866f370de`.
Independent separate debug verifier
`cfdaa2d62bb9b602353047081fe91a5849985d40e811676e08f06dbc55f74754`:
560/560 tests, 36 selected checker invocations (5 new +31 regressions),
1,959 groups +5,530 expected rejects, exact manifest pre/post, three
catalogs byte-identical across independent and final binaries, provenance
and unchanged FFV1 strict-patch pristine replay (34 files) verified.
No outstanding scoped findings. Transient pre-freeze concurrent build
error is not final status.

345 registered codec profiles /261 native directions, of which 260
map to observed FFmpeg registrations (+3), 25 parser, 28 BSF (+1)
registrations. PSX E remains native-only extension. Full R03 OPEN;
full release checker BLOCKED, zero gates verified, no release authorization.
[Evidence](evidence/R03_LINUX_WAVE48/).
