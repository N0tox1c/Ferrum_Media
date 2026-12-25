# R03 Wave68: QOA, HAP1/5, opt-in AAC surround PNS, implicit weighted AVC, DV25 marker

Bounded native Rust implementation, independently checked with FFmpeg 9.1.
No full R03, API/ABI, all-platform or release acceptance claim.

- QOA independent native decoder (`native.qoa.decode`) from public
  CC0 specification draft0.2 (2023-03-31), mono/stereo 16/22.05/44.1/48kHz,
  1..5120 samples/channel/frame, exact packet LPC state, bounded
  signed32 predictor, strict frame and slice extents. 56 exact PCM
  groups and 13 rejects (including overflow). No new dependencies,
  no QOA encode/demux/general multichannel claim.
- Hap1/Hap5 native decode (`native.hap.decode`) from independent BC1/BC3
  texture interpolation and short section framing, raw or single Snappy
  block, RGBA8 clipped odd geometry, bounded dimensions<=4096.
  32 exact RGBA groups and 160 rejects, including endpoint/interpolation/
  alpha sweep. No extended headers/chunk tables/Hap Q/dual alpha/encode
  or native MOV carrier. HAP QA extraction from Wave67 unaffected.
- Native opt-in AAC-LC surround PNS at 32/44.1/48kHz for named 3.0,
  4.0, 5.0(back), 5.1(back), 7.1. Independent deterministic per-element
  seeds and correlated shared scaled noise when both CPE bands use
  PNS and M/S flag is set. 30 genuine foreign PNS groups plus 2
  controlled authored codebook vectors; 105 rejects, original strict
  no-PNS selector rejects all 30 actual-PNS cases. RMS delta max
  0.013743dB, high-pass0.023242dB, lag correlation0.003622,
  inter-channel correlation0.027014 (strict bounds0.1dB/0.1dB/0.02/0.08);
  LFE waveform comparator 75dB /0.001 retained. Original Wave67
  150 positives /502 rejects pass unchanged. No surround encoding.
  **Oracle divergence explicitly retained**: controlled M/S correlated
  vector native ratio2.00000006/correlation~1 vs independent native
  ratio2.00578718/correlation0.16619. FFmpeg9.1 ratio1.98820183/
  correlation0.04846529 with identical decoded PCM hash whether M/S
  flag on or off. Native controlled same-vector result checked against
  its algebraic gain/correlation relation only, not FFmpeg behavior
  or waveform equivalence for that vector. Foreign statistical checks
  are not claimed bit-exact and do not claim broad normative PNS parity.
- AVC Main/High CABAC B4 separate `rusty_h264.h264.b4-implicit-weight.decode`
  profile, implicit weighted bipred PPS idc2, P unweighted, one active
  reference/list, nonref B, no reference pyramid. Eight independent
  x264 fades, 158 exact I420 frames/PTS, 80 rejects. Real weighted
  contribution proven: neutralizing PPS weight flag without changing
  VCL changes2,195,718 reconstructed byte samples. Prior unweighted
  B2/B4 checkers pass 16 groups and 152 rejects. No new mapped direction.
- `native.dv_error_marker` DV25 PAL625/50/NTSC525/60 complete
  one-channel aligned DIF frames 120/144k, strict DIF IDs, selectable
  STA bitmask and default yellow DC/EOB slot replacement. 96 exact
  external FFmpeg marker comparisons, 20 rejects, clean/sparse/dense
  patterns, eight masks. No other marker colors, DV50/100 or native
  DV entropy decode claim.

AAC same-version symphonia-codec-aac 0.5.5 local patch update, unchanged
archive `4c263845aa86881416849c1729a54c7f55164f8b96111dba59de46849e73a790`,
prior strict diff `a1d9543cbe96c8abc68780e825f1e105c569c7e38d78ccedd10532a5f4b284db`,
new strict diff `9e4e7bab1eda22f1b61c9dc7007de5ed077881d5130aa2e8aaaf00e46962724c`.
Three cumulative pristine modified files; only cpe.rs/mod.rs change
since Wave66, common.rs unchanged. Machine receipt replays entire Wave66
strict diff against pristine via historical verifier before verifying
current exact diff, unchanged lock. No dependency additions. FFmpeg only
external oracle/fixture tooling, not runtime. Core and prior MP4 clip
unchanged. No whole-process memory quota, patent clearance or runtime
carrier/container support implied by external use.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: debug and release each 685/685 Rust tests,
386/386 checker invocations, 8,794 grouped scenarios + 15,513
separately counted expected rejections = 24,307/24,307 each.
Five new checker invocations: 224 positives and 378 rejects. PNS
counts include two controlled algebraic vector tests, not FFmpeg
correlated waveform equivalence.
Frozen manifest 8,086 paths SHA256
`29f9b377d62966e0d760d8a4a7ad76b1f7b6ef0d80235e66da3275838a100cea`.
Lock SHA256 `87e2be3ddcef371a6021423396cd5d9d651749b11c96a71fea7473086681cd92`.
Debug candidate `95a285383324023fd7a5e364f92a8a6969c70944c77c47bae939dee92e992b35`;
release candidate `cac0595f80adc5ae8e3fbb53639c34ef82ba4b5ba091d4189b86fbf9310689a5`.
Independent separate debug verifier
`a67cccb5245a7ee5b7c687fa1e1ed5b3b93f8278fb693538061b51a124aede95`:
685/685 Rust tests, 94 checker invocations (5 new +89 regressions),
2,532 groups +5,258 rejects, manifest all exact pre/post, three
byte-identical catalogs. Provenance: 125 locked registry packages,
11 pristine upstream patch admissions and 236 declared non-product
exclusions. Independently exact prior/current AAC zero-fuzz patch
replay from pristine, unchanged lock; strict no-PNS regression PASS,
controlled PNS FFmpeg divergence explicitly independently verified.
No outstanding scoped findings.

433 registered codec profiles /309 unique native directions, of which
306 map to observed FFmpeg registrations (+2), 32 parser, 38 BSF (+1).
PSX, CSCD and VBLE encoders native-only extensions. Full R03 OPEN;
full release checker BLOCKED, zero gates verified, no release authorization.
Diagnostic coverage not a complete upstream feature denominator.
[Evidence](evidence/R03_LINUX_WAVE68/).
