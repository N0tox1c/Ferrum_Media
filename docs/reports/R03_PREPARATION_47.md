# R03 Wave47: SBPro, temporal ZMBV, FFV1 RGB, surround WavPack float, IMX

Bounded native Rust implementation, independent FFmpeg 9.1 oracle.
No full R03, API/ABI, all-platform or release acceptance claim.

- Native Sound Blaster Pro ADPCM 2/2.6/4-bit D: three actual source
  registrations, independently derived sign/magnitude MSB-first residual
  recurrence, one literal anchor independent of zero-start predictor,
  adaptive step0–3, clipped -16384..16256, persistent state/strict reset.
  Mono S16LE 8/16/22.05/32/44.1/48kHz, packet <=4096B, fixture <=64KiB,
  explicit timing, identity, duration and bounded quota. 90 groups, 723
  reference packets, 940,338 unique scalar comparisons exact across three
  native packetizations, 144 rejects. No VOC/stereo/encoding.
- Native temporal ZMBV D/E: format8 BGRX wire from/to BGR24, 16-aligned
  dimensions 16..256, 25Hz <=32 frames. True motion/conditional XOR blocks,
  independent keyframe restarts (GOP8 native), persistent decoder zlib
  sync-flushed history up to 32KiB, signed-vector zero border. Encoder
  bounded +/-4 search, legal independently compressed continuations
  without cross-packet dictionary references. No palette/other formats.
  Four dual sequences, 40 pictures/730,368 BGR bytes exact per direction,
  8 rejects. Native 760 motion blocks and 545 XOR blocks; independent
  reference 849 motion and 600 XOR; reference keys tested by concatenating
  separately key-anchored prefixes rather than claiming reference -g8.
  Same signed supplemental FFmpeg9.1 ZMBV oracle as Wave46.
- FFV1 v3 reversible RGB24/RGBA8 strict 2x2 raster D/E: four additional
  registrations, packed RGB core with planar reversible G/B/R[/A] backend,
  explicit full-range RGB, no guessed transfer/primaries. Fixed25fps
  independent keyframe, complete aligned raster coverage, CRC/status,
  canonical extradata, width/height divisible4, <=1,048,576 pixels,
  <=4MiB packet. 20 groups, 761,600 bytes exact source==native D(native
  E)==FFmpeg D(native E)==native D(FFmpeg E), including alpha and transparent
  RGB, 160 valid CRC slices, 136 rejects. RGB24 10 groups, 326,400 bytes
  and 68 rejects; RGBA8 10 groups, 435,200 bytes and 68 rejects. Prior
  FFV1 strict-patch receipts immutable; independent replay 34 files.
  Diff SHA `3c53505d06acda96aee191164babfdbca20525b219e1f13e55ec139203b469c4`,
  decoder `3423b3a9476c6866fb15929282e21db20f2ef4439cda9688c3b80a497f46f4a2`.
- WavPack FLOAT_DATA F32LE 44.1/48kHz canonical surround 3.0/quad/
  5.0(back)/5.1(back)/6.1/7.1 D/E: per-member strict primary and extension
  CRC, privately normalized group markers, exact wire-lane interleave,
  per-member literal fallback for encode. 132 encoder/native roundtrip
  groups, 720,918 exact IEEE-754 scalar bit patterns with external decode;
  106 accepted foreign D groups, 579,912 exact bit patterns. 26 foreign
  member CRC cases rejected (24 low anchor, two five-channel exceptional
  cases), no partial damaged PCM. 1,922 rejects total (including 660
  extension-member CRC cases). Existing WavPack registrations expanded;
  prior mono/stereo checker updated unsupported channel count 3->9.
  No general arbitrary FLOAT_DATA/hybrid/container claim.
- Native IMX KLV header BSF: static imx_dump_header, runtime imxdump.
  720x576@25 /720x480@30000/1001 MPEG2 4:2:2 intra complete frame
  pictures, progressive/interlaced frame coding, one slice per macroblock
  row, field picture rejected. Exact SMPTE 16-byte UL + 0x83+24bit BER
  header, payload preserved. Four groups, 12 synthetic source pictures,
  470,350 source bytes, exact external FFmpeg9.1 imxdump; 8 rejects.
  No D-10 full conformance, MXF mux or entropy-decoder claim.

No dependency lock changes. 125 pinned registry packages, 10 pristine
upstreams/local patches and 235 declared non-product exclusions checked.
FFmpeg only an external test oracle; test transport and synthetic fixtures
do not assert runtime container support, patent clearance or whole-process
memory quota. Previously qualified MP4-clip slice preserved unmodified.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: debug and release each 552/552 Rust tests,
280/280 checker invocations, 4,528 grouped scenarios + 7,190
expected rejections = 11,718/11,718 each. Six new checker invocations,
250 groups and 2,218 rejects. All raw statuses retained. Frozen manifest
7,758 paths SHA256
`3deb7fb2fad179e22f6a8efc9db5ba5b09dd63db9a204cf6ab3039d90b338172`.
Lock unchanged
`a4d5b960eab28777341c4e92ecd889c6bc66b527c1fefac0ed01d5e46f1fecf4`.
Debug candidate
`c46ef14c9ac517f6587000985e8ce1d300555d9898f55b36e9e306adb08f6a41`;
release candidate
`f048af9ede81bd681e4816a54959583eb69af481e0db3df97499d2cd122574cc`.
Independent separate debug verifier
`5e0ec422dc38f9dc09702f54db845759ebdd054607b9ef953f35450265bc8b6f`:
552/552 tests, 37 selected checker invocations (6 new +31 regressions),
1,406 groups +5,076 expected rejects, exact manifest pre/post, three
catalogs byte-identical across independent and final binaries, provenance
and pristine patch replay plus supplemental oracle hash independently
checked. No outstanding scoped findings. Unified-patch context spaces
preserved; transient pre-freeze concurrent build error is not final status.

338 registered codec profiles /258 native directions, of which 257
map to observed FFmpeg registrations (+3), 25 parser, 27 BSF (+1)
registrations. PSX E remains native-only extension. Full R03 OPEN;
full release checker BLOCKED, zero gates verified, no release authorization.
[Evidence](evidence/R03_LINUX_WAVE47/).
