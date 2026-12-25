# R03 Wave62: Blu-ray LPCM, DTS 5.1 decode, native temporal CSCD encode, VP8 ALTREF, WebP parser

Bounded native Rust implementation, independent FFmpeg 9.1 oracle.
No full R03, API/ABI, all-platform or release acceptance claim.

- Blu-ray LPCM native D/E, 16/24-bit packed PCM at 48/96/192kHz
  mono/stereo, whole 240/360-frame blocks, strict wire header and
  zero mono padding. 48 groups covering 12 rate/channel/width
  combinations; exact native encoded packets and source/reference PCM
  cross-compared through qualification-only M2TS transport; 150 rejects.
  No native M2TS demux/mux, 20-bit, other channel layouts or short-tail padding.
- DTS Core 5.1(side) named D, 32/48kHz 1536kbps AMODE9 LFE mode2,
  explicit FL/FR/FC/LFE/SL/SR permutation; eight groups, 12 rejects,
  max absolute deviation1683 S32 and relative RMS <=4.2644e-5
  against pinned reference (existing thresholds8192/1e-4 retained).
  E not admitted after insufficient LFE/primary quality.
- CamStudio CSCD LZO1X BGR24 temporal E, native-only extension
  native.cscd.lzo-bgr24-temporal.encode. Greedy 16KiB hash-match M3
  compression, literals and tails, modular additive delta, fixed GOP8.
  12 sequences/120 exact frames up to 1920x1080 cross-read by
  FFmpeg9.1 decoder, 39 rejects. Technical screen pattern 244,219
  coded bytes vs 62,208,000 raw bytes; noise/change pattern
  25,127,388 coded bytes vs 62,208,000 raw bytes. These are fixture
  results, not generalized compression/performance claims. Upstream
  has no CSCD encoder registration, so no additional mapped E row;
  no zlib or native AVI container claim.
- VP8 Profile0 native ALTREF E, oxideav-vp8.vp8.altref-group4.encode:
  16..128 8-aligned I420, four-frame lookahead and 1/2/3 tails,
  4..16 source frames at 25fps, genuine invisible ALTREF, GOLDEN
  promotion, single initial key. Hidden PTS/DTS/duration absent,
  visible signed caller PTS/duration exact, DTS unset. Seven
  groups/58 displayed+15 hidden packets; 768,000 decoded bytes
  exact between independent fabric_vp8 and FFmpeg9.1, max source
  error7/RMS1.452, 14 rejects. All six moving groups independently
  show decoded changes when hidden packets removed (static control
  unchanged). Reconstruction helper is qualification-only; no new
  decoder advertisement, generic encoding or additional mapped row.
- WebP structural parser fixed geometry/form, RIFF extent/padding,
  VP8 lossy, VP8L lossless RGB/RGBA, VP8X ALPH VP8 alpha-only framing.
  12 groups across six chunk split sizes (72 exact packet hash,
  length/key/geometry scenarios), 42 rejects; no animation, metadata,
  entropy or timing claims.

No dependency lock or patch changes. FFmpeg only an external test
oracle. Qualification-only transport and synthetic fixtures do not
assert runtime container support, patent clearance or whole-process
memory quota. Core and previously qualified MP4-clip slice unchanged.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: debug and release each 653/653 Rust tests,
355/355 checker invocations, 7,545 grouped scenarios + 12,434
separately counted expected rejections = 19,979/19,979 each.
Five new checkers, 147 positive scenarios and 257 expected rejects.
Frozen manifest 7,890 paths SHA256
`66cac056694b4726302df73e13d1afbd5d8a3c621352bbfc30f63134a5e49109`.
Lock unchanged `a4d5b960eab28777341c4e92ecd889c6bc66b527c1fefac0ed01d5e46f1fecf4`.
Debug candidate `4e8f2322fb29116beb86ff3aabbdbbaf76df3c790d0503060aeb572dab6d5da7`;
release candidate `2b3da1370632e42fd8c7a350cffab3e7f9635f9aedfb2f1075625d359f63ec5c`.
Independent separate debug verifier
`2482c1e6d87489b82e14feec794f08c6b532b3d706486c48b47cad60346b7f01`:
653/653 tests, 59 checker invocations (5 new +54 regressions),
1,252 positive scenarios +2,162 expected rejects, exact manifest pre/post,
three byte-identical catalogs. Provenance: 125 pinned registry packages,
10 pristine upstreams/local patches, 235 declared non-product exclusions.
No outstanding scoped findings.

407 registered codec profiles /298 unique native directions, of which
296 map to observed FFmpeg registrations (+2), 29 parser (+1), 34 BSF.
PSX and CSCD E are native-only extensions. Full R03 OPEN, full release
checker BLOCKED, zero gates verified, no release authorization.
[Evidence](evidence/R03_LINUX_WAVE62/).
