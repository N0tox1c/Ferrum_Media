# R03 Wave57: CBD2 DPCM, DTS quad, temporal QTRLE, AVC Main B2, E-AC-3 core

Bounded native Rust implementation, independent FFmpeg 9.1 oracle.
No full R03, API/ABI, all-platform or release acceptance claim.

- Native CBD2 DPCM D: mono/stereo signed cubic truncated transfer, even
  absolute or odd delta, persistent saturated per-channel predictor,
  interleaved S16LE, 8/16/22.05/32/44.1/48kHz. Strict packet geometry
  and sample clock. Sixty oracle groups, 180 native partitions exact,
  48 rejects. Authored AIFC carrier qualification-only, no native mux,
  container or encoder claim.
- Native DTS Core D/E adds named quad(side) at 32kHz 1536kbit/s,
  canonical FL,FR,SL,SR channel order. Five positive groups including
  foreign FFmpeg encode-to-native decode and seven rejects. Existing
  provider registration and previously qualified 48kHz profile retained.
- Native QTRLE temporal RGB24/ARGB32 direct public function and CLI
  fixture decodes previous-frame partial-line updates, skips, repeats.
  Eight sequences, 96 foreign MOV frames exact, 56 rejects. This is
  **not a registered temporal provider**; catalog count unchanged for
  QTRLE and native MOV demux/encoder not claimed.
- Native AVC Main CABAC closed single GOP B2 E: distinct Main SPS 77,
  I0/P3/B1/B2 order with two non-reference B pictures per anchor, signed
  packet clocks at 25fps, 4/7/10/13/16 frames, 16..128 16-aligned I420.
  Four sequences/37 frames including 22 B pictures, 353,280 native
  reconstruction bytes match FFmpeg9.1 exactly, peak10/RMS1.55, eight
  rejects. FFprobe reorder depth one, not two reference pictures.
- Native E-AC-3 core BSF: bsid16 full-rate independent zero plus
  optional same-clock dependent zero, removes dependent coded payload;
  12 exact externally compared synthetic groups, 72 rejects. Structural
  only; no dependent audio/CRC validation or AC-3 conversion claim.

No dependency lock or patch changes. FFmpeg only an external test
oracle; test transport and synthetic fixtures do not assert runtime
container support, patent clearance or whole-process memory quota.
Core and previously qualified MP4-clip slice unchanged.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: debug and release each 625/625 Rust tests,
330/330 checker invocations, 6,770 grouped scenarios + 11,085 separately
counted expected rejections = 17,855/17,855 each. Five new checkers,
89 positive groups and 191 rejects (including the QTRLE checker
`reject_count` field). Frozen manifest 7,846 paths SHA256
`4f82cd825698b8d8a7387e421c1515c798f4adb0d9eb6fadf88187960547320e`.
Lock unchanged `a4d5b960eab28777341c4e92ecd889c6bc66b527c1fefac0ed01d5e46f1fecf4`.
Debug candidate `e342f42bdadc5e95e26e4595fa245e3c2641e027fe783dbf56e2ab0e6d088a4c`;
release candidate `9c354c68b5a5d3e8015b7ac034b4214de7e4aa659965a59e12938965ce5d49f4`.
Independent separate debug verifier
`99ade19ce888deff4165b96178f4218d468f815973699678762efa85f4f0a930`:
625/625 tests, 37 checker invocations (5 new +32 regressions),
1,071 positive groups +1,698 expected rejects; exact manifest pre/post,
three byte-identical catalogs. Provenance: 125 pinned registry packages,
10 pristine upstreams/local patches, 235 declared non-product exclusions.
No outstanding scoped findings. QTRLE temporal provider registration
remains unimplemented; only direct module/fixture qualified.

391 registered codec profiles /290 unique native directions, of which
289 map to observed FFmpeg registrations (+1), 25 parser, 33 BSF (+1).
PSX E remains native-only extension. Full R03 OPEN, full release checker
BLOCKED, zero gates verified, no release authorization.
[Evidence](evidence/R03_LINUX_WAVE57/).
