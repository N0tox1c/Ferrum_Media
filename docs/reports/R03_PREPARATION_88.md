# R03 Wave88: Shorten, TSCC1 low-bit profiles, AV1 GOP32, Dolby LFE, AV1 trace and IPU framing

Bounded native Rust implementation, using external FFmpeg 9.1 for qualification only.
No full R03, API/ABI, all-platform or release acceptance claim.

- Native Shorten v2 lossless decoder, explicit `shorten-v2-pcm16-whole`
  self-contained whole-stream packet, canonical minimal WAV header,
  mono/stereo signed16 at8/16/22.05/32/44.1/48/96kHz. DIFF0..3, ZERO,
  bounded QLPC1..8, running means0..8, round-bound bitshift0..15 and
  nonincreasing blocksize, max16,384 sample frames and block2048.
  Independently authored predictor decoder from public wire grammar and
  Robinson report; 70 groups/26 rejects,649 external raw SHN oracle
  packets,560 channel rounds,388,773 exact PCM scalar samples. No
  incremental raw-stream packetization, seek table/tag, arbitrary metadata,
  non-S16LE or QLPC0 parity claim.
- Four additional named TSCC1 temporal D/E profiles `rgb555-temporal`
  and `palette8-temporal`, canonical BGR24, 16-bit RGB555LE bit
  replication (unused high bit ignored) and fixed1024B BGR0 palette,
  odd literal pad accepted, exact representable-color-only E. Real
  temporal update, deterministic periodic keyframe, complete initialized
  picture, signed-source FFmpeg9.1 supplemental reference unchanged.
  74 groups/455 rejects/516 exact sequence frames, 30 foreign D and
  42 native E cross-read plus2 exhaustive D/E tests, all32,768 RGB555
  combinations and256 palette entries; both max1920×1080 at60fps.
  Prior TSCC BGR24/BGRX32 regression72/448/514 exact preserved.
  No dynamic palette change, lossy quantization, TSCC2, carrier or
  FFmpeg E parity claim (TSCC native-only E remains one direction).
- Ten paired AV1 GOP32 native E/D profile registrations for remaining
  five formats: YUV444P8/P12 and Gray8/10/12. Actual 33/96 shown-frame
  sequences, 44412 96×64 and gray8 max160×128, 12 groups/67 rejects,
  711 exact displayed frames,330 hidden+330 show-existing,29 independent
  restartable GOPs,1,240,574 genuine high-depth lower-bit samples.
  All exact with FFmpeg9.1/libdav1d planes/PTS/key schedule.
  Worst peak/RMS by format: 4448 21/2.487,44412 43/4.260,gray8 16/2.311,
  gray10 41/6.243,gray12 148/21.983; unchanged previous gates. All nine
  previously admitted format variants now have bounded GOP8/16/32
  named profiles. Prior GOP32 regression8/51,516 frames exact.
- Ten additional named AC3/EAC3 extra-LFE D configurations (each
  FC+LFE at32/44.1/48kHz and FL+FR+LFE+BC at32/48kHz); avoid unintended
  backend stereo downmix by leaving requested channels unset only for
  exact FC+LFE, validate header geometry and PCM extent, explicit
  canonical lane ordering. 40 foreign positives /202 rejects, worst
  lane SNR72.300dB at unchanged40dB gate, nonzero actual PCM. Back-center
  LFE at44.1kHz unqualified due tail mismatch, excluded. No new E,
  dependent stream or backend patch/lock. Prior Dolby checks unchanged.
- Existing `trace_headers` BSF extends to bounded sized base-layer
  AV1 low-overhead OBU Main8/10bit 4:2:0 regular I/P or reduced still,
  single operating point without timing model/frame IDs/film grain.
  OBU headers, complete admitted sequence, one visible key/inter frame
  prefix through order_hint; remaining frame/tile entropy opaque.
  32 groups/19 rejects,144 exact packet passthrough and4,912 bit
  position/width/name/value fields directly compared to FFmpeg9.1,
  actual libaom synthetic sequences and color variants. No complete
  syntax or global logging parity claim.
- Native Sony IPU elementary nonempty opaque picture envelope terminated
  000001B0. 320 groups/24 rejects,960 exact packet comparisons across
  authored 16-byte ipum oracle wrapper and demux/parser chunk sizes.
  No container header/probe, geometry, entropy or sample reconstruction.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: debug and release each 813/813 Rust tests,
502/502 checker invocations, 18,777 grouped scenarios +30,207 separately
counted expected rejections = 48,984/48,984 each.
Six new invocations: 548 positive groups and 793 rejects.
Frozen manifest 8,391 paths SHA256
`143162717580ace44bd10d62bf64ae0f2b80623b7ab3b4a9822907e2f56261f7`.
Lock SHA256 `10cf83e675593dede24762daa7538e1ba8461efbc04b28377f57292de123cdd9`.
Debug candidate `19db0dcdd82b76b201f7553c34a497a1f29cf0b81ddde4886989d02521015e50`;
release candidate `cf695a95f7f8c10d9a660222d4d8bdb13cfc15660203eb94ac7821b79498c6e7`.
Independent separate debug verifier `74f50b4295a153e010ff69e3e58609b044fa380490774fdecd9b84025e3f9c4a`:
813/813 Rust tests, 210 checker invocations (6 new +204 regression),
12,515 groups +19,952 rejects; exact manifest pre/post and three
byte-identical catalogs. Exact supplemental TSCC reference retained.
Provenance 124 locked registry packages, 14 pristine upstream patch
admissions and 236 declared non-product exclusions; no dependency/version/
vendor or patch changes. Historical lock and pristine receipts retained.
Exact 79-path qualified Windows MP4 source manifest verified unchanged.
No scoped findings.

548 registered codec profiles/355 unique native directions, of which
350 map to observed FFmpeg registrations (+1), 52 parser (+1), 48 BSF.
PSX, CSCD, VBLE, QOA and TSCC native-only encoders. Full R03 OPEN;
full release checker BLOCKED, zero gates verified, no release authorization.
Diagnostic coverage is not a complete upstream feature denominator.
[Evidence](evidence/R03_LINUX_WAVE88/).
