# R03 Wave75: MOFLEX/AGM ADPCM, FLIC/FLC, weighted AVC normal pyramid, Dolby LFE decode, dovi_split

Bounded native Rust implementation, independently checked with FFmpeg 9.1.
No full R03, API/ABI, all-platform or release acceptance claim.

- Native MOFLEX IMA ADPCM `native.adpcm_ima_moflex.decode`,
  mono/stereo22.05/24/32/44.1/48kHz, i16 index then sample per
  lane header, 128-byte plane/lane groups, 256 frames/group,
  low-first nibbles, continuous recurrence within packet,
  independent packet reanchoring. 60 groups/170 reference packets/
  367,360 PCM samples exact; 17 rejects. No native carrier/E.
- Native AGM ADPCM `native.adpcm_agm.decode`, mono/stereo
  22.05/24/32/44.1/48kHz, positive/zero initial step0..24576,
  LE16 predictors then step scales, low-first mono/low-left
  high-right stereo, single-product recurrence and bounded
  adaptive scale with saturation. 70 groups/220 forced reference
  packets/312,280 PCM samples exact; 15 rejects. No negative
  initial scale/native carrier/E.
- Native 24-bit truecolor FLIC/FLC D, BGR24 independent frame
  BLACK, COPY/DTA_COPY, BYTE_RUN/DTA_BRUN, optional validated
  128-byte AF12/AF44 header, RLE optional zero alignment byte.
  77 groups/595 rejects, exact external BGR incl signed -128
  literals, +127 repeats, odd geometry, padded chunks and
  640×360; extra uncounted 1920×1080 DTA_BRUN exact. No palette,
  delta/reference update or native FLIC demux/E.
- Distinct actual foreign x264 normal DPB4 Main/High CABAC weighted
  B-pyramid decoder `rusty_h264.h264.b-pyramid-normal-dpb4-weighted-pb.decode`,
  explicit weighted P and implicit weighted B, spatial mode
  and mixed temporal-reference-B/spatial-leaf direct. Eight groups,
  158 exact external I420 frames/PTS, 42 B-reference incl16 actual
  temporal-direct references, 54 actual nonidentity P-luma and
  20 chroma weights, 2,137,408 reconstructed bytes change after
  neutralizing implicit B-only PPS, 52 paired MMCO1 and two
  terminal P MMCO1; 96 rejects. Prior profiles retained.
- Named AC3 and EAC3 2.1 D at32/44.1/48kHz and 3.1/4.1
  (back-center) D at32/48, explicit profile distinguishes
  same channel count without LFE and 4.1 output lane reorder.
  56 groups/284 rejects; min66.384dB external per-lane SNR.
  44.1kHz 3.1/4.1 both codecs failed LFE SNR17–25.96dB:
  explicitly excluded. EAC3 5.1 E48kHz high-bitrate/GAQ sweep
  crossread28–39dB (<40), not admitted; no test env controls
  retained, prior 32kHz encoder unchanged, no reduced thresholds.
- Native `dovi_split` HEVC Annex-B layer-zero NAL filter, all four
  BL/BL+RPU/EL/EL+RPU modes, type63 wrapper removal and opaque
  type62 retention/removal, normalized start codes. Synthetic
  dual-layer fixtures wrap separately encoded HEVC streams, 48
  groups/26 rejects exact external filter; BL and EL crossdecode
  match original independent tracks. No actual Dolby Vision
  RPU conformance (synthetic opaque type62 only), metadata
  conversion, combining layers or native video decode through BSF.

No dependency, patch, core or MP4 clip changes; FFmpeg only
external oracle/fixture tooling, not runtime. No full process
memory budget, patent clearance or native carrier support inferred.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: debug and release each 734/734 Rust tests,
428/428 checker invocations, 11,917 grouped scenarios +19,619 separately
counted expected rejections = 31,536/31,536 each.
Six new checker invocations: 319 positive groups and 1,033 rejects.
Frozen manifest 8,159 paths SHA256
`c28d5e664704008765e92fe375753212e65ec19bbc2b040bf107dec2314313f7`.
Lock SHA256 `87e2be3ddcef371a6021423396cd5d9d651749b11c96a71fea7473086681cd92`.
Debug candidate `448da78f83afc1ce74642da1e49b5f39683cc03f41d30d3e24beac95d1dc5def`;
release candidate `f793c4ea52ae0acc156e84ca3e1e594f043bf4d818b15f8950a58a9bcd969f7c`.
Independent separate debug verifier
`ebd200507d37814262c5a0e06c9d1eca87bc040f1478e80cdb726b7746a0f6b9`:
734/734 Rust tests, 136 checker invocations (6 new+130 regression),
5,655 groups+9,364 rejects; exact manifest pre/post and three
byte-identical catalogs. Provenance 125 locked registry packages,
11 pristine upstream patch admissions and 236 declared non-product
exclusions; lock/patch/vendor unchanged. No outstanding scoped findings.

455 registered codec profiles/324 unique native directions, of which
320 map to observed FFmpeg registrations (+3), 41 parser, 41 BSF (+1).
PSX, CSCD, VBLE and QOA native-only encoders. Full R03 OPEN;
full release checker BLOCKED, zero gates verified, no release authorization.
Diagnostic coverage is not a complete upstream feature denominator.
[Evidence](evidence/R03_LINUX_WAVE75/).
