# R03 Wave84: DSD, QPEG, AV1 GOP16 expansion, SBC and audio framing

Bounded native Rust implementation, independently checked with FFmpeg 9.1.
No full R03, API/ABI, all-platform or release acceptance claim.

- Four independent native DSD64/DSD128 byte-stream decoders:
  dsd_msbf, dsd_lsbf and respective planar input variants, mono/stereo,
  352800/705600 byte-clock Hz (one float PCM sample per input channel
  byte), canonical interleaved F32LE output; no resampling to
  ordinary 44.1/48kHz PCM implied. Independently authored 96-tap
  symmetric FIR identified from synthetic ±1 impulse observations,
  startup history fitted to explicit five 0x96 plus six 0x69 bytes.
  Philips DSDIFF 1.5 §3.3 and Sony DSF format bit/plane order;
  no upstream codec source/table copying. 72 groups/12 rejects and
  787,232 scalar float values, differently sized packet partitions
  native exact, reset/rollback tested. Maximum absolute error
  1.1920929e-7, maximum RMS1.0728106e-8, max startup error
  1.1920929e-7 without warmup cropping; strict predeclared abs3e-7,
  RMS1e-7 tolerance. No bit-exact reference claim, DSD carrier or
  encoder support.
- Independently authored native QPEG sequential D, RGB24 1..640×1..480
  integer1..60fps, fixed BGR0 palette; intra 0x10 full RLE and
  variable-length literal, no-motion delta 0 with in-packet dynamically
  supplied lookup, short/long skip and stop, supports intra refresh.
  48 groups/535 rejects/216 exact synthetic frames including
  640×480, QPEG AVI oracle packet/palette SHA checked. No static or
  proprietary motion tables, motion modes, carrier demux or random
  seeking claim.
- Twelve native AV1 closed hierarchical GOP16 E/D registered profiles
  for six new formats: YUV420P8 Main, YUV444P8 High, YUV422P10LE
  Professional, Gray8/Gray10LE Main, Gray12LE Professional.
  Actual 17/33/64 displayed-frame sequences, up to 64 frames,
  true hidden references/show-existing beyond previous GOP8.
  18 groups/87 rejects, 684 displayed frames, 294 hidden+294
  show-existing, 54 independent GOP restart comparisons, 426,417
  genuine high-depth lower-bit samples. Native exact FFmpeg9.1/
  libdav1d decoded planes and packet/display PTS. Worst peak/RMS
  by format: 4208 13/1.10, 4448 16/2.48, 42210 52/4.08,
  gray8 14/2.30, gray10 43/6.26, gray12 155/21.95, all within
  unchanged prior per-format bounds. Prior high-depth GOP16 and
  GOP8 retained; no wire encoder equality or arbitrary profiles.
- Native standard SBC adds 127 named eight-band middle bitrate
  configurations: four rates16/32/44.1/48kHz, mono/dual/stereo/joint,
  loudness/SNR, 4/8/12/16 blocks, bitpool32 mono/dual or64
  stereo/joint via explicit suffix. 381 native crossread groups
  (noise/pulse/silence) plus16 actual foreign same-profile D =
  397 groups/145 rejects. Source max RMS1081.267851, min correlation
  .98260909, native/oracle S16 peak4, max RMS1.49539223 at unchanged
  tolerance1.5. Excluded 16kHz joint loudness b16 p64 (pulse
  RMS1.605816), old high-pool exclusions unchanged; b12 p64
  legitimately admitted independently. Prior SBC/mSBC regressions
  retained. No arbitrary bitpool or mSBC E claim.
- Native named mSBC framing extension (same existing SBC parser
  registration), raw 57-byte AD0000 header, CRC8 and pad integrity,
  16kHz mono120-sample frames; no H2 transport; default standard SBC
  unchanged. Additional native `dvaudio` parser: complete Ulead DV
  audio-only DIF locked stereo16@48k, canonical AAUX and 7200-byte
  NTSC/8640-byte PAL frame, exact durations1600/1602/1920 samples,
  without codec entropy/decode claim. 310 groups and156 rejects,
  3,060 packet comparisons over ten chunk sizes: 246 actual encoded
  mSBC packets and60 authored DV frames; mSBC FFprobe timestamps
  normalized from 1/90000 to 16k sample clock, DV one-frame oracle
  uses exact maximum read extent. No whole DV extraction, nonlinear
  PCM, resync or general carrier claim.

DNxHD/DNxHR dependency exploration not admitted: isolated
filmcraft-dnx/filmcraft-bitstream 0.9.0 compatibility/technical
oracle probe succeeded on selected progressive B8 profiles, but the
exact archive-source licensing and rights for extracted normative
SMPTE tables were not independently established. No production code,
dependency, lock, profile or PASS count from that candidate.
No reproduction of normative tables or FFmpeg source admitted.

No dependency/version/vendor or patch changes. Historical exact
lock/provenance chain retained, 124 locked registry packages, 14
pristine upstream patch admissions and 236 declared non-product
exclusions. FFmpeg only external oracle/fixture tooling, not runtime.
Core/R02 and previously qualified Windows x64 MP4 cutter/workflow
unchanged. No general carrier, patent clearance or process-wide
memory budget inferred.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: debug and release each 787/787 Rust tests,
477/477 checker invocations, 16,134 grouped scenarios +25,839 separately
counted expected rejections = 41,973/41,973 each.
Five new checker invocations: 845 positive groups and 935 rejects.
Frozen manifest 8,351 paths SHA256
`ea05f4e4586193013ff3f56d5ea154ecd951dfce5c1f4b7ab965e98b8ca220f5`.
Initial freeze invalidated by corrected DSD format-reference comment;
initial attempts stopped before qualification, no results reused.
Reconciled freeze independently verified and all final checks rerun.
Lock SHA256 `10cf83e675593dede24762daa7538e1ba8461efbc04b28377f57292de123cdd9`.
Debug candidate `af86723ecd667622254759e5bdc12039d322d98815496c0473e3fd545e0261ce`;
release candidate `63aa1c510c39ec2c0075f3725c1e197a37b839a4c465e664dfa9275867bd01dd`.
Independent separate debug verifier
`05ec6414f35dd1f29740a54cf17df4df32789e6ade15093c939aceb4d8985766`:
787/787 Rust tests, 185 checker invocations (5 new +180 regression),
9,872 groups +15,584 rejects; exact manifest pre/post and three
byte-identical catalogs. Provenance 124 locked registry packages,
14 pristine upstream patch admissions and 236 declared non-product
exclusions; no dependency/version/vendor or patch changes. Historical
lock and prior pristine receipts retained. Exact 79-path qualified
Windows MP4 source manifest verified unchanged. No scoped findings.

511 registered codec profiles/347 unique native directions, of which
343 map to observed FFmpeg registrations (+5), 48 parser (+1), 47 BSF.
PSX, CSCD, VBLE and QOA native-only encoders. Full R03 OPEN;
full release checker BLOCKED, zero gates verified, no release authorization.
Diagnostic coverage is not a complete upstream feature denominator.
[Evidence](evidence/R03_LINUX_WAVE84/).
