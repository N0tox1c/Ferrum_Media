# R03 Wave76: BMV and DSI CIN audio, CDXL, true weighted HEVC Main10, Dolby back-center, H264 redundant PPS

Bounded native Rust implementation, independently checked with FFmpeg 9.1.
No full R03, API/ABI, all-platform or release acceptance claim.

- Native Discworld II BMV audio D, stereo22.05kHz only, block
  count byte and 65 bytes/block, mixed gain pair byte and 64
  signed PCM8 values, gain scale and saturating S16. Independent
  synthetic probes determine all 256 gain-byte classes. Seven
  groups/34 packets/645 coded blocks/41,280 PCM samples exact,
  14 rejects; clipping and lane isolation. No native carrier/E.
- Native Delphine DSI CIN Audio D, mono22.05/44.1kHz, first
  packet consumes/emits LE16 anchor, 256 independently measured
  delta values, per-byte persistent saturating predictor, anchor-only
  packet valid, discontinuity requires reset. 12 groups/32
  packets/61,530 PCM samples exact, 11 rejects. No carrier/E.
- Commodore CDXL native D, full RGB24 chunky type0/1, indexed
  1..8-bit planar or line type1 12-bit/type0 24-bit palette,
  standard HAM6/HAM8 component hold/modify reset per row and
  HAM8 low-two-bit preservation. Video-only exact 32-byte header,
  no audio/extensions/partial palette. 110 groups/1160 rejects;
  exact external RGB24 incl odd widths+320×240; additional
  uncounted 1920×1080 chunky exact. No native CDXL demux/E.
- Distinct actual HEVC Main10 explicitly weighted P/B temporal D
  `rusty_h265.hevc.main10-b-weighted-reorder.decode`, SPS Main10
  10-bit, both weighted flags, one active adjacent ref/list,
  actual weight tables and closed one-B reorder. Three groups/
  39 frames incl18 B exact libx265/FFmpeg9.1 I42010LE+PTS;
  166,091 reconstructed B samples nonzero low two bits, actual
  31 nonzero P luma weight/offset terms, 40 B luma, 4 P chroma,
  6 B chroma; 33 rejects. Old Main/Main10 B profiles retained.
  True 10-bit D, not a temporal Main10 encoder.
- Named AC3/EAC3 3.0(back) and 4.0 non-LFE D at32/44.1/48kHz,
  both codecs. 48 groups/240 rejects, min67.396dB external per-lane
  SNR (threshold40). Prior LFE D regression passed. Actual 44.1kHz
  LFE investigation localized discrepancy to padded final syncframe
  (AC3 3.1 blocks49–50; earlier ~75dB, FFmpeg ref exactly zero
  block50 while native peak .057892; EAC3 blocks49–53). No
  defensible correction yet; not muting tail or excluding it
  from metrics. Existing unsupported profiles remain excluded.
- Native `h264_redundant_pps` BSF for bounded constrained-baseline
  CAVLC I/P frame-coded Annex-B one active ref, POC0/2, in-band
  SPS/PPS. Normalize PPS QP26 and weighted_pred=1, compensate
  slice QP delta and insert identity P weight table; repeated
  same-ID PPS with changed and unchanged QP (20→34→16).
  21 synthetic foreign libx264 groups/10 rejects, exact FFmpeg9.1
  BSF output and decoded pixels before/after. No CABAC/B/FMO/
  fields/redundant slices/multi-ref, pre-existing weights or
  arbitrary PPS IDs/extradata rewrite.

No dependency, patch, core or MP4 clip changes; FFmpeg only
external oracle/fixture tooling, not runtime. No full process
memory budget, patent clearance or native carrier support inferred.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: debug and release each 741/741 Rust tests,
434/434 checker invocations, 12,118 grouped scenarios +21,087 separately
counted expected rejections = 33,205/33,205 each.
Six new checker invocations: 201 positive groups and 1,468 rejects.
Frozen manifest 8,169 paths SHA256
`aea35df0121437def0f7d07aeaadd1fc4cd022f3c6639f278405b20607d76f26`.
Lock SHA256 `87e2be3ddcef371a6021423396cd5d9d651749b11c96a71fea7473086681cd92`.
Debug candidate `7f1749a96b36dd388f2f3b41c9b8bc4b06e8f4e94d5d29c3989843f051338aed`;
release candidate `a34e985d0d3e6d8500bb0ba464691621eaf689b5daa76ad1517b641455c65894`.
Independent separate debug verifier
`c1f407528f6ab349b4663dc2421e0acafd8e62cd8560582b80edfa40518cd627`:
741/741 Rust tests, 142 checker invocations (6 new+136 regression),
5,856 groups+10,832 rejects; exact manifest pre/post and three
byte-identical catalogs. Provenance 125 locked registry packages,
11 pristine upstream patch admissions and 236 declared non-product
exclusions; lock/patch/vendor unchanged. No outstanding scoped findings.

459 registered codec profiles/327 unique native directions, of which
323 map to observed FFmpeg registrations (+3), 41 parser, 42 BSF (+1).
PSX, CSCD, VBLE and QOA native-only encoders. Full R03 OPEN;
full release checker BLOCKED, zero gates verified, no release authorization.
Diagnostic coverage is not a complete upstream feature denominator.
[Evidence](evidence/R03_LINUX_WAVE76/).
