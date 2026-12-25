# R03 Wave69: native QOA/HAP encode, AAC surround encode, AVC weighted P+B, BMP parser

Bounded native Rust implementation, independently checked with FFmpeg 9.1.
No full R03, API/ABI, all-platform or release acceptance claim.

- QOA independent native-only packet encoder `native.qoa.encode`,
  S16LE mono/stereo 16/22.05/44.1/48kHz, 1..5120 samples/channel/frame,
  independently anchored packets, deterministic greedy recursive LMS
  scale search with regularization. 72 quality and crossdecode groups,
  7 rejects; actual emitted packets decode byte-identically native
  and FFmpeg9.1. Worst RMS on smooth172 (min SNR36.7dB), noise1007
  (12.59dB), pulses1334 (19.08dB), ramp302 (24.66dB), extreme square
  wave10236 (10.10dB), silence <1; pattern-specific bounds.
  Prior QOA 56 positives and 13 rejects unchanged. No upstream QOA
  encoder registration, explicitly native-only, no native mux.
- Hap1 RGB24 opaque BC1 and Hap5 RGBA8 BC3 native encoder, raw short
  single section, <=1280x720, deterministic endpoint SSE optimization,
  least squares/local refinement. 32 positive groups and 68 rejects;
  native D and FFmpeg9.1 reconstruction byte-exact. RGB actual quality
  worst ramp41.19dB, structured blocks43.80dB, uncorrelated noise13.18dB;
  alpha ramp39.05dB/noise29.30dB, solid/exact alpha endpoints preserved.
  Gates RGB ramp>=38, blocks>=40, noise>=13, alpha ramp>=35/noise>=27.
  Additional 1280x720 dev crossread exact not counted in frozen groups.
  Oracle build lacks Hap E, no reference encoder byte parity; no
  Snappy E/Hap Q/dual texture/native MOV claim.
- AAC-LC native multichannel E named 3.0/4.0/5.0(back) no-PNS at
  32/44.1/48kHz, independently encoded SCE/CPE elements retagged and
  combined into valid raw access units with exact bit alignment;
  1024-sample submissions, preserved priming/timing and canonical lanes.
  36 positives (3 rates x3 layouts x4 patterns), 54 rejects;
  worst source lane SNR25.5956dB, peak0.0174205 (22dB/.12 gate);
  independent FFmpeg/native D worst lane127.5608dB, peak2.68221e-7,
  exact FFprobe LC layout. Prior mono/stereo checker 5+4 PASS.
  No LFE/5.1/7.1 encode claim. No new dependency/patch.
- AVC Main/High CABAC separate `rusty_h264.h264.b4-weighted-pb.decode`,
  explicit weighted P and implicit weighted B, validated signed weight
  tables/denominators, single ref per list, nonref B, no reference
  pyramid. Eight x264 groups, 158 exact decoded I420 frames/PTS
  incl98 B, 88 rejects. Actual explicit P nonidentity58 weights
  (16 chroma); PPS B neutralization changes2,113,981 sample bytes.
  Prior unweighted B2/B4 and implicit B checker 24 groups/232 rejects
  passed. No new mapped upstream H264 registration.
- BMP structural incremental parser `native.parser.bmp`, exact R00
  parser symbol, concatenated frames, canonical Windows40-byte DIB,
  BI_RGB1/4/8/16/24/32 (incl 15-bit color in 16-bit words) and
  canonical16-bit BI_BITFIELDS 444/565, top-down and bottom-up rows,
  indexed palette/indices, strict size/stride/offset, max frame32MiB.
  312 grouped exact FFprobe9.1 bmp_pipe comparisons across chunk sizes
  1..65536, 8 foreign encoder pixel formats and partial palettes;
  57 rejects. No OS/2/RLE/V4/V5/embedded JPEG/PNG/arbitrary masks or
  timing/entropy decoding claim for parser.

No dependency/patch/core changes; prior 125 pinned registry, 11 pristine
upstreams and 236 exclusions retained; same lock. FFmpeg only external
oracle/fixture tooling, not runtime. Prior MP4 clip unchanged. No general
whole-process memory quota, patent clearance or runtime carrier/container
support implied by external use.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: debug and release each 692/692 Rust tests,
391/391 checker invocations, 9,254 grouped scenarios + 15,787
separately counted expected rejections = 25,041/25,041 each.
Five new checker invocations: 460 positives and 274 rejects.
Frozen manifest 8,092 paths SHA256
`f50cd4e2ba1014d4a05bc7bad1759078b263ea1a9bbd57e36678b1ed479da1f9`.
Lock SHA256 `87e2be3ddcef371a6021423396cd5d9d651749b11c96a71fea7473086681cd92`.
Debug candidate `f30fbd8fe6ce5434d1c6c33739832f09da992276fe43d96b8a5139d3f8d8b508`;
release candidate `d12a04ca40c3b878e4a4fe901102d3efdac344e8d02907c708c7fba5aa51a0ae`.
Independent separate debug verifier
`d190481ac843d4aa471ae8198aacfc6589d0994495e774cbea54fded7fcdbbf8`:
692/692 Rust tests, 99 checker invocations (5 new +94 regressions),
2,992 groups +5,532 rejects, manifest all exact pre/post, three
byte-identical catalogs. Provenance: 125 locked registry packages,
11 pristine upstream patch admissions and 236 declared non-product
exclusions. Prior AAC strict patch unchanged, all AAC PNS/mono/stereo,
AVC previous profiles and QOA regression pass. No outstanding scoped
findings.

436 registered codec profiles /311 unique native directions, of which
307 map to observed FFmpeg registrations (+1), 33 parser (+1), 38 BSF.
PSX, CSCD, VBLE and QOA encoders native-only extensions. Full R03 OPEN;
full release checker BLOCKED, zero gates verified, no release authorization.
Diagnostic coverage not a complete upstream feature denominator.
[Evidence](evidence/R03_LINUX_WAVE69/).
