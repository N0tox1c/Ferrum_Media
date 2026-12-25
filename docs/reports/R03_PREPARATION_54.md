# R03 Wave54: DFPWM1a, Y41P and CLJR, all AAC-LC clocks, dyadic HEVC decode, VVC Annex B BSF

Bounded native Rust implementation, independent FFmpeg 9.1 oracle.
No full R03, API/ABI, all-platform or release acceptance claim.

- Native DFPWM1a D/E: mono U8, 8/16/22.05/32/44.1/48kHz,
  LSB-first persistent adaptive charge/filter, whole-byte geometry.
  30 groups with three native partitions per direction and one cross-read
  (210 comparisons), 995,424 U8 samples and 124,428 coded bytes exact
  per direction; decoder oracle 742 packets and 96 strict rejects.
  No native container or arbitrary rates/layouts.
- Native Y41P D/E and CLJR D: canonical planar YUV411P8 with quarter-X
  chroma grid added to fm-core; previous enum discriminants unchanged.
  Width multiple 8 Y41P or 4 CLJR, strictly complete packets. 43 groups,
  114 rejects; Y41P coded bytes exactly match reference and raster is
  cross-read exact. CLJR all 5/6-bit lane codes tested, no encoder/dither
  or implicit chroma resampling claim.
- Existing AAC-LC E expands to seven lower clocks (7.35/8/11.025/12/16/
  22.05/24kHz): all 13 standard MPEG-4 AAC sample rates now qualified
  for bounded mono/stereo profile, fixed target 256kbit/s/channel subject
  to normative per-AU cap; 42 groups and 5 rejects. Worst source SNR
  28.804 dB, peak error 0.018280; native/reference cross-read minimum
  127.954 dB, peak error 1.79e-7. No other AAC object types or general
  container gapless. MP3 44.1kHz remains excluded: pinned encoder lacks
  rational padding accumulator for fractional CBR frame lengths.
- Native HEVC Main progressive 8-bit fully dyadic closed mini-GOP8 D:
  exact signed presentation timing, all TRAIL_R, VPS/SPS reorder depth3,
  verified dyadic midpoint references. Four native-encoded sequences
  independently decoded with FFmpeg9.1: 84 displayed frames, including
  70 B frames with 70 used future references, planes exact; 40 rejects.
  Main10 fully dyadic not claimed; earlier single-midpoint profiles stay
  distinct. No generic HEVC conformance.
- Native VVC mp4toannexb BSF: fixed Wave29 64x64 vvcC PTL, 4-byte NAL
  lengths, vvc1/vvi1 complete/incomplete array flags, optional canonical
  AUD and exact matching in-band VPS/SPS/PPS. Duplicate config sets before
  PH as observed in the reference; preserves timing/flags/position/tags.
  24 exact oracle groups (wire/packet hashes/pixels) and 288 rejects.
  MOV transport qualification-only; no generic VVC/container support.

No dependency lock or patch changes. FFmpeg only an external test
oracle; test transport and synthetic fixtures do not assert runtime
container support, patent clearance or whole-process memory quota.
Previously qualified MP4-clip slice preserved; core layout extension
requires explicit regression checks below.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: debug and release each 601/601 Rust tests,
315/315 checker invocations, 6,401 grouped scenarios + 10,364 separately
counted expected rejections = 16,765/16,765 each. Five new checkers,
143 positive groups and 543 rejects. Core YUV411P8 extension separately
verified: debug/release root workspace 238/238, R02 63/63 tests, WAV
43 CLI checks, committed MP4 regression 5 positive +8 rejects each.
No generalized MP4/ABI expansion asserted.
Frozen manifest 7,819 paths SHA256
`a9a1a7fc245dcdc4fc81d6117c8a80d3a19e18cfc6401d953ba81b3a0cd95652`.
Lock unchanged `a4d5b960eab28777341c4e92ecd889c6bc66b527c1fefac0ed01d5e46f1fecf4`.
Debug candidate `a9ff6d61b515821a7589c025eb3006ae3d9f1f4a631d9844ac81c0484f6e8a1e`;
release candidate `aa63ff6d4c900654a675191401e932fcec820fff262e0e337ff2cfd51b04ee1a`.
Independent separate debug verifier
`9d62ca2040640877668a64e96091dcd9ad618c28e0bef890f0f267682e8cbd36`:
601/601 tests, 51 checker invocations (5 new +46 regressions),
1,772 positive groups +4,543 expected rejects; exact manifest pre/post,
three byte-identical catalogs. Independently core 238/238, R02 63/63,
WAV43, MP4 5+8 as well. Provenance: 125 pinned registry packages,
10 pristine upstreams/local patches, 235 declared non-product exclusions.
No outstanding scoped findings.

380 registered codec profiles /284 unique native directions, of which
283 map to observed FFmpeg registrations (+5), 25 parser, 30 BSF (+1).
PSX E remains native-only extension. Full R03 OPEN, full release checker
BLOCKED, zero gates verified, no release authorization.
[Evidence](evidence/R03_LINUX_WAVE54/).
