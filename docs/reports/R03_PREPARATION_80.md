# R03 Wave80: MTAF ADPCM, RoQ video, adaptive VP9 ALTREF, DTS48k surround E, TrueHD core and JPEG XS

Bounded native Rust implementation, independently checked with FFmpeg 9.1.
No full R03, API/ABI, all-platform or release acceptance claim.

- Native MTAF ADPCM D stereo22.05/32/44.1/48kHz, 16-byte
  header with zero ancillary bytes, LE16 indices/anchors, 32-state
  adaptive predictor, low-first lane-plane nibbles, one complete
  block/packet; all32×8 positive magnitudes independently observed
  via synthetic oracle. 24 groups/48 demux packets/200 coded blocks/
  243,440 scalar PCM samples exact,16 rejects. No native demux/E.
- Native id RoQ video D/E for full-range YUV444P8: complete
  2x2/4x4 frame-local codebooks and intra 8x8/4x4/2x2 VQ
  decode; direct2x2 native I-frame encode using 256-entry farthest-first
  codebook and two centroid fits. 40 groups/106 rejects; exact
  independent FFmpeg9.1 native samples (`yuvj444p`) D/E reconstruction.
  Solid/ramp/structured block synthetic source exact; seeded
  random noise PSNR min13.04dB (threshold12.5), 100dB sentinel
  denotes exact source. Additional uncounted foreign RoQ encoded
 64×64 ramp I-frame exact after separating INFO chunk. No wire
  encoder equality, motion/skip/temporal/native carrier.
- Separate adaptive VP9 Profile0 `rusty_vp9.vp9.adaptive-altref-group8-gop16.encode`,
  true lag8 ALTREF and temporal prefilter strength1, closed GOP16,
  content-adaptive luma motion threshold8, low-motion plain chained
  P vs high-motion hidden/show-existing. Ten groups/158 displayed
  frames,11 actual hidden ALTREF+11 show-existing; 14 standalone
  GOPs independently crossread exact pixels and PTS; source
  peak3/RMS2.034373. Actual threshold7/8 contrast and isolated
  first filtered anchor changes all1536 samples vs forced
  unfiltered same source. Seven rejects, prior fixed group8
  and group4 profiles retained. No high-bit-depth temporal E claim.
- Native DTS core 48kHz 5.0(side)/5.1(side)1536kbps NPR E,
  new rate/distortion scale search: actual reconstruction SSE
  over neighboring quantizer scale factors replaces peak/12
  heuristic in admitted 48k five-primary-channel profiles.
  Twelve groups/19 rejects; full-band 6144/15360 noise min
  40.52515/40.24007dB >40 (prior39.686/39.211), impulse min
 35.18855/39.06207dB, LFE min32.08904dB. Native-external S32
  max peak1968, lane rel4.53106e-5; foreign D included. Prior
  Wave77/78/79 metrics preserved, direct old 24/32k5.0/5.1 wire
  identity. No threshold weakening.
- Native TrueHD FBA `truehd_core` structural BSF, fixed28-byte
  major-sync header and1..4 directory words, strip fourth
  substream only, retain first3 exact payload regions, rewrite
  extent/major CRC/check nibble. 30 groups (18 real 1/2-stream
  encodes and12 synthetic 3/4-directory variants),12 rejects,
  exact external FFmpeg9.1 transformation; synthetic opaque
  third/fourth not asserted decodable, no Atmos/object metadata/
  entropy decode/AC3 interleave.
- JPEG XS segment-envelope parser, SOC, fixed26-byte PIH
  finite Lcod, CDT/WGT optional COM, sequential SLH and
  EOC; opaque synthetic marker-free slice data (no 0xff).
 216 groups (4 geometries×3 components×3 slice counts×6 chunk
  sizes),42 rejects, exact FFprobe9.1 packet framing, no
  entropy/precinct/full normative PIH or decoding claim.

Same-version oxideav-dts0.0.2 (MIT) patch update, official
pristine registry archive SHA256
`9762858ba5165eedaed243808cebbefca285c619bd1a2c337d0f7f02204a2918`,
pristine manifest `b3ea19fb4993c2d29ee1cfae7682d09d7103c18f30bae20ed4dd73bc08acf6ce`.
Immutable Wave79 strict diff
`05ae1839714f6f18f03882b18a8d603e691a1223bf26659654b4f21c7c0f579b`,
current diff
`a489aa8dd993b4c2a022923154fd619a35a462db4f9da3b88042b12a1ac517e8`.
Only encoder.rs changed relative Wave79 (SHA
`91f0343a6655b9e845a020d069624be1575093ad049e1051422eaecb653ab7dc`),
LFE source unchanged. Both cumulative exact pristine diff replays,
previous immutable receipt chain and exact reverse Wave79 lock delta
verified; lock unchanged. No new dependency/version. Core/R02/MP4
clip unchanged. FFmpeg only external oracle/fixture tooling, not runtime.
No full process memory budget, patent clearance or native carrier support inferred.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: debug and release each 764/764 Rust tests,
456/456 checker invocations, 13,713 grouped scenarios +22,676 separately
counted expected rejections = 36,389/36,389 each.
Six new checker invocations: 332 positive groups and 202 rejects.
Frozen manifest 8,257 paths SHA256
`6e1dd8e523c4a21137f4ffb88045a8a76213de28c687a0de552beba8aba2c095`.
Lock SHA256 `a5cd47690697249c029aadbdb3a7b136e50133b5c22cd3d7be06d4f19d4a8667`.
Debug candidate `a8f47a24cee0ea60b853301cd2b4cf470c7bbb47757fce7edd965f9261d54585`;
release candidate `2b6760cd42125451a2a6d22f6d42808a403e369ab0e4bd86090bf558b067adf8`.
Independent separate debug verifier
`bc9fbfe01edfaa5db7c63dbc071539b59319f5e0305434c6f7fff5c41eec8d9e`:
764/764 Rust tests, 164 checker invocations (6 new+158 regression),
7,451 groups+12,421 rejects; exact manifest pre/post and three
byte-identical catalogs. Provenance 124 locked registry packages,
12 pristine upstream patch admissions and 236 declared non-product
exclusions; Wave79/current DTS patch exact pristine zero-fuzz/no-offset
full-tree replay and historical reverse lock delta. No scoped findings.

474 registered codec profiles/336 unique native directions, of which
332 map to observed FFmpeg registrations (+3), 47 parser (+1), 43 BSF (+1).
PSX, CSCD, VBLE and QOA native-only encoders. Full R03 OPEN;
full release checker BLOCKED, zero gates verified, no release authorization.
Diagnostic coverage is not a complete upstream feature denominator.
[Evidence](evidence/R03_LINUX_WAVE80/).
