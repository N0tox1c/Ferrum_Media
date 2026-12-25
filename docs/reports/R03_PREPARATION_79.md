# R03 Wave79: DVD-Audio PCM, QuickDraw, VP9 ALTREF GOP16, DTS LFE correction, AVS1/AVS2 parsers

Bounded native Rust implementation, independently checked with FFmpeg 9.1.
No full R03, API/ABI, all-platform or release acceptance claim.

- Native DVD-Audio LPCM `pcm_dvda` D, mono/stereo single group
  16/24-bit, all six DVD-A rates 44.1/48/88.2/96/176.4/192kHz,
  2..512 even frames; canonical LPCM headers8/11 length
  (11/14-byte packet header with stuffing), 24-bit BE16 parts
  then low bytes. 120 genuine synthetic AOB groups/240 demuxed
  reference packets/41,184 scalar PCM samples exact independent
  FFmpeg9.1 and original gold, 20 rejects. 20-bit explicitly
  excluded (reference ENOSYS), no native AOB demux/E.
- Native Apple QuickDraw PICT v2 D, DirectBitsRect packType4 RGB/
  ARGB planar PackBits to tight RGB24/RGBA8, full frame, width
  63..4095, checked rectangles/header/size/end marker. 36 groups/
  252 rejects; exact external pixels incl odd-width, max repeat/
  literal128, mixed and640×360. No clipping/scaling/palette/native
  carrier/E.
- Native VP9 Profile0 ALTREF group8 closed GOP16 E,
  `rusty_vp9.vp9.altref-group8-gop16.encode`, separate profile
  and keyframe renewal/references reset, up to32 frames, explicit
  eight-frame lookahead. Nine groups/150 displayed frames exact
  independent I420+PTS, 19 actual hidden ALTREF and19
  show-existing; 13 standalone GOPs independently decoded exact
  incl renewal at16 and tails; source peak2/RMS.2795 (threshold32/6),
  static exact; seven rejects. Prior single-GOP group4 retained.
- DTS Core 24kHz 5.1(side) 1536kbit/s native E now qualified;
  preserve LFE FIR history across frame boundaries by offset-aware
  decimation instead of passing sliced samples. 12 groups +18
  rejects (new24k and corrected32k regression), source LFE min
  28.91063dB at24k (before24.059<25), 29.62465dB at32k;
  long technical source15,360 frames LFE33.3134/34.1973,
  fullband noise min57.97795dB/impulse41.52608dB; native-vs-FFmpeg
  peak1896 S32, lane rel4.89954e-5. Direct backend 30-frame wire
  byte identity one push vs30×512 (past compact threshold).
  Rust history/chunking/compaction/reset unit passed. Wave77
  17/35 and Wave78 10/19 regression retained. 48k5.1 E still
  excluded due fullband quality<40, no weaker quality thresholds.
- AVS1 JiZhun/CAVS and AVS2 progressive 8bit420 elementary
  envelope parsers: sequence geometry, I-vs-PB key flags,
  picture/slice/user/extension/final EOS units. 420 groups
  (210 per parser; five geometries up to1080p ×3 GOP patterns,
  optional EOS ×7 ingress chunk sizes), 102 rejects (51 each),
  exact FFprobe9.1 packet framing. Synthetic opaque picture
  payload, not a normative entropy codec or AVS3 claim.

Same-version oxideav-dts 0.0.2 (MIT) patch admission from previously
pinned pristine official registry archive SHA256
`9762858ba5165eedaed243808cebbefca285c619bd1a2c337d0f7f02204a2918`.
Verified pristine vendor manifest
`b3ea19fb4993c2d29ee1cfae7682d09d7103c18f30bae20ed4dd73bc08acf6ce`,
strict diff `05ae1839714f6f18f03882b18a8d603e691a1223bf26659654b4f21c7c0f579b`
exact previously quarantined experiment. Exactly src/encoder.rs
and src/lfe_analysis.rs changed; unchanged full source tree otherwise.
Exact lock delta: source and checksum removed from the oxideav-dts
0.0.2 lock stanza when local patch mapping added; restore these two
fields to obtain byte-identical Wave78 lock
`87e2be3ddcef371a6021423396cd5d9d651749b11c96a71fea7473086681cd92`.
Current lock `a5cd47690697249c029aadbdb3a7b136e50133b5c22cd3d7be06d4f19d4a8667`.
Prior immutable receipts unchanged; Wave68/70/71/74 validator calls
receive exact validated predecessor SHA, not arbitrary supplied hash.
No new version/dependency. Core/R02/MP4 clip unchanged. FFmpeg only
external oracle/fixture tooling, not runtime. No full process
memory budget, patent clearance or native carrier support inferred.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: debug and release each 758/758 Rust tests,
450/450 checker invocations, 13,381 grouped scenarios +22,474 separately
counted expected rejections = 35,855/35,855 each.
Five new checker invocations: 597 positive groups and 399 rejects.
Frozen manifest 8,244 paths SHA256
`cd20c2e800cdfcd6a9d9f422d1d37fef1f09555835f9b314e790e88e931fd4b2`.
Lock SHA256 `a5cd47690697249c029aadbdb3a7b136e50133b5c22cd3d7be06d4f19d4a8667`.
Debug candidate `da570e32bf03dbb8ecd05bfceb2be66764492229b3ad4142edaac987d91792e2`;
release candidate `8b8a73476b8df7046e79f4ed5d872969d26edd7a40178b5f736a743da9171e59`.
Independent separate debug verifier
`2ae4e6fd0b4250934eec2fa2adb77111319b3059cef5b6e29b0ae77211871f87`:
758/758 Rust tests, 158 checker invocations (5 new+153 regression),
7,119 groups+12,219 rejects; exact manifest pre/post and three
byte-identical catalogs. Provenance 124 locked registry packages,
12 pristine upstream patch admissions and 236 declared non-product
exclusions; DTS patch exact full-tree zero-fuzz/no-offset pristine
replay and historical lock reverse delta independently verified.
No outstanding scoped findings.

470 registered codec profiles/333 unique native directions, of which
329 map to observed FFmpeg registrations (+2), 46 parser (+2), 42 BSF.
PSX, CSCD, VBLE and QOA native-only encoders. Full R03 OPEN;
full release checker BLOCKED, zero gates verified, no release authorization.
Diagnostic coverage is not a complete upstream feature denominator.
[Evidence](evidence/R03_LINUX_WAVE79/).
