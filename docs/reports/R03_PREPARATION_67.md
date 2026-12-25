# R03 Wave67: PCM SGA/LXF, all indexed AAC surround rates, AVC B4, VC-2 12-bit, HAP QA extraction

Bounded native Rust implementation, independently checked with FFmpeg 9.1.
No full R03, API/ABI, all-platform or release acceptance claim.

- Native PCM SGA decoder, mono/stereo 8/22.05/44.1/48kHz, unsigned
  8-bit output from sign-magnitude wire, all 256 transfer codes,
  bounded full packets up to4096 bytes. 32 positives and 6 rejects,
  exact FFmpeg9.1 forced packet comparison. No native carrier/encoder.
- Native PCM LXF decoder, mono/stereo 32/44.1/48kHz, packed planar
  20-bit pairs to interleaved S32LE, independently verified signed-bit
  expansion and complete two-sample groups. 30 positive groups and
  6 rejects, math reference and FFmpeg exact, packets up to2560 bytes.
  Oracle packet transport only; no native LXF container/encoder.
- AAC-LC no-PNS D expands previous 32/44.1/48kHz to remaining ten
  indexed rates for named 3.0/4.0/5.0-back/5.1-back/7.1, all13 rates
  at 7350..96000Hz. Accepts exact real five-byte foreign MP4 ASC
  `syncExtensionType=0x2b7`, AOT5, sbrPresent=0, zero padding as well
  as equivalent two-byte LC ASC. Rejects active SBR/other extensions,
  PCE/config7/PNS; unsupported status for PNS. Foreign synthetic raw-AU
  comparisons at every added rate/layout (3 families), 150 positives,
  502 rejects, worst lane SNR129.203dB, max peak4.17233e-7.
  No native MP4 transport claim from oracle extraction; no surround E.
- AVC Main/High CABAC `rusty_h264.h264.b4-reorder.decode` independent
  profile for 3/4 consecutive nonreference B and spatial or temporal
  direct prediction, each slice flag independently checked. 8 real
  x264 groups, 158 exact decoded I420 frames/PTS, including 98 B frames;
  80 rejects (B5, legacy B2 admission, reference B, weighted bipred,
  IDR/clock/key corruption). Prior B2 8 exact groups+72 rejects pass,
  no changed registration of mapped upstream H264 D.
- VC-2 HQ actual 12-bit 420/444 native D/E extension using already
  admitted oxideav-dirac. Native reversible Haar0 depth2 qindex0,
  full-code samples and low bits preserved. 42 positive groups (18
  native source bit-exact and 24 foreign exact) and 180 rejects;
  geometry32x24/66x50/128x96, four foreign symmetric wavelets and
  depths1..4. Additional 1280x720 random 44412 source crossread exact
  in development, not counted in frozen groups. No LD/inter/fragments.
- `native.hapqa_extract`, bounded color+alpha dual short-section HapM
  BC3-YCoCg/BC4, independent raw or single raw-Snappy block, validates
  sizes/offsets and entire decompressed extent without texture allocation,
  preserves original selected section and packet metadata/timing.
  36 independent synthetic MOV inputs decoded by oracle and 72 exact
  extraction comparisons (both textures), 38 rejects including
  reversed order rejected by FFmpeg decoder, extended/chunk headers,
  invalid Snappy. Dimensions1..4096; no native HAP decode/GPU/container.

No dependency/patch/core changes; prior 125 pinned registry, 11 pristine
upstreams and 236 exclusions retained; same lock. FFmpeg only external
oracle/fixture tooling, not runtime. Prior MP4 clip unchanged. No general
whole-process memory quota, patent clearance or runtime carrier/container
support implied by external use.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: debug and release each 678/678 Rust tests,
381/381 checker invocations, 8,570 grouped scenarios + 15,135
separately counted expected rejections = 23,705/23,705 each.
Six new checker invocations: 334 positives and 812 rejects.
Frozen manifest 8,075 paths SHA256
`6e0dd3ca360ffd893eb076a9cd1cdab329cfa086885f7bc01aebc7afc0843262`.
Lock SHA256 `87e2be3ddcef371a6021423396cd5d9d651749b11c96a71fea7473086681cd92`.
Debug candidate `5b0ace758f3db12fc4e601793c145639a7b0b7336131c785a3d44885608be562`;
release candidate `e63608efc16b027911b155da409d714a3db415ff649f02ab0687e2d561784ce6`.
Independent separate debug verifier
`d1b88cfd3049e116e4bea9137ed1817e8026f4eaf13b61d28fbfc7c4cc58e803`:
678/678 Rust tests, 89 checker invocations (6 new +83 regressions),
2,308 positive groups +4,880 rejects using the same near-regression
counting convention as Wave66, manifest all exact pre/post, three
byte-identical catalogs. Provenance: 125 locked registry packages,
11 pristine upstream patch admissions and 236 declared non-product
exclusions. All existing AAC, AVC B2 and VC2 checks pass.
No outstanding scoped findings.

430 registered codec profiles /307 unique native directions, of which
304 map to observed FFmpeg registrations (+2), 32 parser, 37 BSF (+1).
PSX, CSCD and VBLE encoders native-only extensions. Full R03 OPEN;
full release checker BLOCKED, zero gates verified, no release authorization.
Diagnostic coverage not a complete upstream feature denominator.
[Evidence](evidence/R03_LINUX_WAVE67/).
