# R03 Wave71: AAC indexed surround, AVC B-pyramid encoding, Hap Q encoding, Westwood SND1, QOI and PNM parsers

Bounded native Rust implementation, independently checked with FFmpeg 9.1.
No full R03, API/ABI, all-platform or release acceptance claim.

- Named native AAC-LC no-PNS 3.0/4.0/5.0-back/5.1-back/7.1 E
  extended to all 13 indexed sample clocks (7.35–96 kHz). The ten
  additional rates are tested independently; prior 32/44.1/48kHz
  targets preserved. New 64kHz full-range target 384kbit/s/channel;
  88.2/96kHz 480kbit/s/channel. LFE actual <=120Hz MDCT bin centers
  and at most two long-window SFBs, limited lower-rate bandwidth
  as appropriate. Independent decoder comparison in ADTS/LOAS.
  New 3/4/5-channel 120 groups +210 rejects, source min24.4391dB
  peak .0178747, independent reconstruction min127.3966dB peak2.682e-7.
  LFE layouts 120 groups +160 rejects, source min24.28738dB peak
  .02033395, crossread min126.8577dB peak2.682e-7; 1kHz LFE
  attenuation>=59.3669dB, controlled passband min31.011dB.
  No quality thresholds weakened.
- Native AVC Main CABAC B-pyramid encoder
  `rusty_h264.h264.main-cabac-bpyramid-gop7.encode`: progressive
  I420 MB-aligned 16..128 each dimension, 25fps, two/three closed
  seven-frame GOPs, normal sliding three-reference DPB (not strict
  x264 MMCO). Fixed base QP18 (backend content-adaptive offsets),
  no rate control. Five groups, 84 displayed frames, actual 24
  reference B, 12 P slices with three active references; 25 rejects.
  Native reconstruction vs FFmpeg9.1 exact; worst source peak14/RMS
  1.906 under unchanged 32/6 thresholds. Standalone GOP cross-read.
- Hap Q RGB24 (HapY YCoCg-BC3), Hap Q Alpha RGBA8 (HapM separate
  BC4 alpha), Hap Alpha Only Gray8 (HapA) named native E profiles,
  raw short sections, <=1280x720. 60 groups +127 rejects, external
  RGBA decoder exact; RGB ramp min42.46dB, blocks44.72dB, random
  noise16.22dB, alpha ramp39.05dB/noise29.08dB. FFmpeg lacks
  qualifying external encoder; cross-decode is not encoder parity.
  No native MOV or Snappy E.
- Westwood SND1 mono U8 D (11.025/22.05kHz), all four command
  classes and predictor reset, bounded packet/output 4096 bytes
  (literal payload <=4092), 18 groups/124 packets/29,372 PCM
  samples exact oracle, 15 rejects. New upstream decode mapping.
  No AUD demux or E.
- Incremental QOI RGB/RGBA parser, colorspace 0/1, all opcode
  lengths/counts and end marker: 49 positives +30 rejects.
  Binary PNM P4/P5/P6 parser, partial chunks/comments, 8/16-bit
  samples, 140 positives +36 rejects; geometry<=4096, 32MiB cap,
  header<=4096 bytes. FFprobe exact packet framing, synthetic manual
  fixtures independently decoded. No ASCII/PAM or image entropy/
  reconstruction claim for these parsers.

AAC same-version rust-motion-aacenc1.3.0 patch admission update.
Pristine archive SHA256
`de8ab640a551c50ca99aba02510c603c5921769636bf16f93c1fa43df77145a6`;
immutable Wave10 strict diff
`18493c68c02d266b5bfb4b26c912eb2df2d87793ca14dd1f4a2815399c04aa05`,
immutable Wave70 strict diff
`8274b8cca6d4cd6f01313700b31bed0a009fa4e05a3b2fe4a8fed4ac942faae8`,
current diff
`8073479b39a3de4c8fbe9779d7b792130b4fcbd01233fce16290f2561642b475`.
Only src/lib.rs exact changed; prior receipts preserved. Machine
verifier reconstructs both historical scopes and current strict
diff from pristine. Lock unchanged, no additional dependency.
FFmpeg only external oracle/fixture tooling, not runtime. Core and
prior MP4 clip unchanged. No general whole-process memory quota,
patent clearance or runtime carrier/container support implied.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: debug and release each 707/707 Rust tests,
403/403 checker invocations, 10,066 grouped scenarios +16,989
separately counted expected rejections = 27,055/27,055 each.
Six new checker invocations: 512 positive groups, 603 rejects.
Frozen manifest 8,116 paths SHA256
`f1a56af38c0e3d4aa40ae13f65db7aa052c465c4d8209caf7c4234a113964168`.
Lock SHA256 `87e2be3ddcef371a6021423396cd5d9d651749b11c96a71fea7473086681cd92`.
Debug candidate `94598a5f5c481baa69e5adb9c1a72029f81ed1bb90e23a67d0b5c848a8bd75fd`;
release candidate `84d87db8f53a664948c20361405766f20abd5d75061c953ec48702cf081465e7`.
Independent separate debug verifier
`2e052c0d7489b8f80fcaa386713686665d65c264143e5f1723d5233b9f931287`:
707/707 Rust tests, 111 checker invocations (6 new +105 regression),
3,804 grouped scenarios +6,734 expected rejects, exact 8,116
manifest entries before/after, three byte-identical catalogs. Provenance:
125 locked registry packages, 11 pristine upstream patch admissions,
236 declared non-product exclusions. Independent zero-fuzz/no-offset
replay of Wave10, Wave70 and Wave71 AAC encoder from pristine, exact
current src tree, unchanged lock. No outstanding scoped findings.

440 registered codec profiles/313 distinct native directions, of which
309 map to observed FFmpeg registrations (+1), 37 parser (+2), 38 BSF.
PSX, CSCD, VBLE and QOA encoders native-only extensions. Full R03 OPEN;
full release checker BLOCKED, zero gates verified, no release authorization.
Diagnostic coverage is not a complete upstream feature denominator.
[Evidence](evidence/R03_LINUX_WAVE71/).
