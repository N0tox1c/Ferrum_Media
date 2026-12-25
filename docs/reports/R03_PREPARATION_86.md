# R03 Wave86: Smacker audio, BFI, low-delay HEVC, DTS, AVC trace and XMA2 framing

Bounded native Rust implementation, using external FFmpeg 9.1 for qualification only.
No full R03, API/ABI, all-platform or release acceptance claim.

- Native Smacker Huffman DPCM audio decoder (`smackaud` / `smackaudio`),
  mono/stereo U8/S16LE, 8/11.025/22.05/44.1/48kHz, per-lane-byte
  bounded Huffman trees including constant/pair/variable/full256,
  explicit terminal tree bit, seed anchors and modulo reconstruction,
  max32KiB PCM. Independent MultimediaWiki format description and
  authored SMK fixtures, not a copied decoder. 140 groups/25 rejects,
  380 independently cross-read packets, 616,980 exact PCM scalar
  samples. No carrier demux or encoder.
- Native BFI (Brute Force & Ignorance) indexed video decoder,
  top-down RGB24 from fixed 768-byte RGB6 palette. Literal,
  alternating-pair, true overlapping LZ-style backward copy from
  reconstructed prefix, persistent previous-picture skip and stop,
  short/extended lengths, strict bounds and initial full coverage.
  48 groups,631 rejects,216 exact frames including640×480. Independently
  authored wire grammar and synthetic BFI oracle packet/palette fixtures;
  no copied source/tables, carrier/audio/seek/concealment. Additional
  uncounted 1×1 at1fps,64-frame bound exact.
- Three new RExt HEVC weighted P-only low-delay streaming D profiles
  (YUV420P12LE, YUV422P10LE, YUV444P12LE). Actual I/P with1..3 active
  references, zero reorder, weighted_pred=true/weighted_bipred=false,
  no forward references, exact POC/DTS=PTS. Native immediate frame output
  after each accepted AU, repeated push returns packet ownership and
  backpressure; no final GOP buffering. 12 groups/172 rejects,228 exact
  shown frames incl216P,195 actual weighted multireference P and
  2,929,951 P-plane lower-bit samples, actual x265-generated synthetic
  sequences read independently by FFmpeg9.1. Prior GOP4/GOP8 regression
  passed. No general HEVC temporal qualification.
- Six more alternate fixed-rate DTS Core native E/D configurations:
  2.1/3.1/4.1-side at22.05/44.1kHz. Strict floor-even frame extent only;
  ceiling-four foreign alternative explicitly rejected. 30 groups/
  76 rejects, worst source fullband noise52.87294357dB, impulse39.50449869dB,
  LFE26.33305483dB; reference peak1923 S32 lane relative4.53387e-5.
  Additionally independent foreign 16kHz5.1 D-only, 5 groups/13 rejects,
  peak1710 and lane relative5.048639e-5. Low rates8/11.025/12kHz5.1
  D failed prior LFE relative1e-4 gate, excluded; 16kHz5.1 E remains
  unsupported. No arbitrary sample rate/bitrate or DTS-HD extension.
- Existing `trace_headers` BSF extends to bounded AVC Annex-B
  Baseline/Main/High, B0/B2, four geometry/rate configurations,
  cropped82×50 and color/SAR VUI. Structured NAL/SPS including
  non-HRD VUI, PPS through signed QP and optional8x8, AUD and slice
  prefix through frame_num/POC; SEI NAL header only. 40 groups/
  17 rejects,480 packets unchanged,14,432 exact FFmpeg9.1 reference
  fields. No entropy or broad log formatting/full syntax claim.
- Native XMA2 single-stream packet envelope parser, 2048 bytes each,
  six-bit frame count1..63 times512 sample duration, zero offset,
  metadata and skip; 32/44.1/48kHz mono/stereo. 288 groups/39 rejects,
  1,152 packet byte and timeline comparisons against FFprobe on
  authored XMA2 WAVEFORMATEX. Entropy payload opaque; no audio decoder.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: debug and release each 801/801 Rust tests,
490/490 checker invocations, 17,083 grouped scenarios +27,872 separately
counted expected rejections = 44,955/44,955 each.
Seven new invocations: 563 positive groups and 973 rejects.
Frozen manifest 8,372 paths SHA256
`7efc1cdc1cd02115cc86821d2f9aef1053f610a0a82fa83a645bca16928d8d06`.
Lock SHA256 `10cf83e675593dede24762daa7538e1ba8461efbc04b28377f57292de123cdd9`.
Debug candidate `815f3b7da3bf6b0a06ffb4c62e80c329e7af2aa35fc2c312ca331d3b749b870d`;
release candidate `4e6facf7678818a76dcb393c0538eab13d025a228b26e1c2d69973f27e46d7bf`.
Independent separate debug verifier `4f148e80bbb85640425dc50f6268aab942dd51ccd9ffedc72d83eae957a16038`:
801/801 Rust tests, 198 checker invocations (7 new +191 regression),
10,821 groups +17,617 rejects; exact manifest pre/post and three
byte-identical catalogs. Provenance 124 locked registry packages,
14 pristine upstream patch admissions and 236 declared non-product
exclusions; no dependency/version/vendor or patch changes. Historical
lock and pristine receipts retained. Exact 79-path qualified Windows
MP4 source manifest verified unchanged. No scoped findings.

526 registered codec profiles/351 unique native directions, of which
347 map to observed FFmpeg registrations (+2), 50 parser (+1), 48 BSF.
PSX, CSCD, VBLE and QOA native-only encoders. Full R03 OPEN;
full release checker BLOCKED, zero gates verified, no release authorization.
Diagnostic coverage is not a complete upstream feature denominator.
[Evidence](evidence/R03_LINUX_WAVE86/).
