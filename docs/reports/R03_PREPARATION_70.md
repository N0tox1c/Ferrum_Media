# R03 Wave70: AAC 5.1/7.1 LFE encode, strict AVC reference B-pyramid, HAP Q/Alpha, Xan DPCM, ADX and G.723.1 parsers

Bounded native Rust implementation, independently checked with FFmpeg 9.1.
No full R03, API/ABI, all-platform or release acceptance claim.

- Native AAC-LC no-PNS 5.1(back) and 7.1 config12 encode at32/44.1/48kHz,
  explicit named profiles preserving older unsupported combinations.
  Actual LFE element ID/tag, 64kbps LFE vs 256kbps other lanes, initial
  two long-window SFBs and MDCT centered bins <=120Hz. Independent
  5.1 ADTS and full config12 7.1 LOAS reference transports, exact
  FFprobe LC layout. 36 positives (30 signal cases plus six controlled
  raw bitstream LFE ID and max_sfb<=2 with other channels silent)
  and 42 rejects. 1kHz LFE attenuation>=69.1025dB; source lane min
  SNR25.4459dB/peak0.0187078, FFmpeg/native D min127.613dB/peak2.384e-7
  on signal cases, separate controlled LFE quality gates PASS. Prior
  Wave69 36+54 and mono/stereo regression preserved. Reference
  LOAS/ADTS transport not native container functionality.
- AVC Main/High CABAC true strict reference B-pyramid registered
  `rusty_h264.h264.b-pyramid-strict.decode`; x264 strict, first B
  reference and second nonreference, closed full 2-B pairs/tail<=1,
  one active ref/list, SPS refs3/DPB4, spatial direct only, no weighting.
  Exact bounded MMCO1 old B/anchor and POC/PTS reorder. Eight foreign
  groups, 158 exact I420 frames/PTS, 86 B including42 reference B,
  26 reference-B +36 P MMCO1 actual syntax, 80 rejects. Earlier
  four providers 32 groups/320 rejects preserved. No new mapped
  upstream direction, no arbitrary reference pyramid or weighted B.
- HapY (scaled YCoCg-BC3), HapM (Q Alpha separate BC4 alpha) and HapA
  (alpha-only BC4 grayscale opaque RGBA), bounded short sections,
  raw/single Snappy, exact YCoCg and alpha handling incl clipped
  odd geometry. 60 positives (12 HapY,36 HapM,12 HapA) and 384 rejects,
  all exact FFmpeg9.1 RGBA. Prior Hap1/Hap5 D/E and HAP QA extraction
  retained. No long headers/chunk tables/new carrier or encoder profile.
- Xan DPCM independent decoder `native.xan_dpcm.decode`, mono/stereo
  22.05/44.1kHz complete packets<=4096, per-packet 16-bit initial
  predictors, signed6-bit deltas, adaptive shift clamp[-21,10], saturating
  recurrence. 28 groups/84 synthetic packets exact external PCM,
  12 rejects. Independent black-box inference, no native AVI demux/E.
- ADX parser, canonical stereo CRI ADX type3 version3 non-looped,
  36-byte header,500Hz highpass, 36-byte groups of 32 samples and
  exact18-byte EOF. Six sample rates 8/16/22.05/32/44.1/48kHz, 84
  positive groups and 60 rejects, reference FFprobe 32/rate clock
  normalized to sample ticks. Mono explicitly excluded (oracle
  generated header counts EOF as audio and marks corruption), no
  encrypted/looped variant, no entropy or generic carrier claim.
- G.723.1 8kHz mono elementary octet frames 24/20/4/1-byte speech
  6.3/5.3 kbps, SID and canonical 0x03 no-transmission, exact 240-sample
  30ms duration, optional explicit anchor, positions checked. 84
  positive groups and 21 rejects; no compressed speech validation/D/E.

AAC same-version rust-motion-aacenc1.3.0 patch admission update, exact
archive `de8ab640a551c50ca99aba02510c603c5921769636bf16f93c1fa43df77145a6`,
prior Wave10 strict diff `18493c68c02d266b5bfb4b26c912eb2df2d87793ca14dd1f4a2815399c04aa05`,
current strict diff `8274b8cca6d4cd6f01313700b31bed0a009fa4e05a3b2fe4a8fed4ac942faae8`.
Only src/lib.rs exact changed; preserved source licensing and original
Wave10 receipt. Machine verifier replays immutable predecessor exactly
from pristine and validates current strict diff, unchanged lock. No
new dependency. FFmpeg only external oracle/fixture tooling, not runtime.
Core and prior MP4 clip unchanged. No general whole-process memory quota,
patent clearance or runtime carrier/container support implied by external use.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: debug and release each 700/700 Rust tests,
397/397 checker invocations, 9,554 grouped scenarios + 16,386
separately counted expected rejections = 25,940/25,940 each.
Six new checker invocations: 300 positives and 599 rejects.
Frozen manifest 8,104 paths SHA256
`26bb59f50f09a22a0779638a28584629d173e6ae04233e5b30fe10ece4eb211b`.
Lock SHA256 `87e2be3ddcef371a6021423396cd5d9d651749b11c96a71fea7473086681cd92`.
Debug candidate `cb79ab445a367b0ce836ad87380be099d49249df1c77fadcdb75a988c1fa7685`;
release candidate `57aa71f7ca6829e6544d26c51435817b949705d2eeb97857a32850f95d04354d`.
Independent separate debug verifier
`0d5480dc74a2bffbdb51c1d0b8b3ca16bc8b44fac945a74c45642bec04d3462f`:
700/700 Rust tests, 105 checker invocations (6 new +99 regressions),
3,292 groups +6,131 rejects, manifest all exact pre/post, three
byte-identical catalogs. Provenance: 125 locked registry packages,
11 pristine upstream patch admissions and 236 declared non-product
exclusions. Independently exact Wave10/current AAC encoder zero-fuzz,
zero-offset replay, unchanged lock; prior AAC E/D and AVC D regressions
pass. No outstanding scoped findings.

438 registered codec profiles /312 unique native directions, of which
308 map to observed FFmpeg registrations (+1), 35 parser (+2), 38 BSF.
PSX, CSCD, VBLE and QOA encoders native-only extensions. Full R03 OPEN;
full release checker BLOCKED, zero gates verified, no release authorization.
Diagnostic coverage not a complete upstream feature denominator.
[Evidence](evidence/R03_LINUX_WAVE70/).
