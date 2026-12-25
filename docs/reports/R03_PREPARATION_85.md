# R03 Wave85: HCOM, VMnc, AV1 GOP32, DTS clocks, MPEG2 trace and XBM framing

Bounded native Rust implementation, using external FFmpeg 9.1 for qualification only.
No full R03, API/ABI, all-platform or release acceptance claim.

- Native HCOM mono U8 decoder: independently authored bounded Huffman
  dictionary (max511 nodes, max depth32), direct and modulo-delta modes,
  explicit initial seed and complete-code packet splitting at byte boundaries;
  clocks5512/7350/11025/22050; 40 groups, 71,210 exact output scalars,
  48 external oracle packets and 25 malformed-input rejects. Authored
  synthetic MacBinary/HCOM fixture wrappers, wire behavior cross-read with
  FFmpeg9.1; no container demux, initial seed emission at codec boundary,
  encoder, runtime SoX or FFmpeg dependency.
- Native VMware VMnc sequential screen-video D: RFC6143 RFB Raw/Hextile
  rectangle semantics, 32-bit wire RGB888 LE/BE, WMVi full-coverage key,
  RGB24 output, strictly bounded background/foreground/subrectangle state,
  1..1920×1..1080 up to60fps/32 pictures. 50 groups, 585 rejects,
  292 exact frames (including two Full-HD endian cases), partial edge tiles,
  descriptor refresh and temporal updates. Header layout observed using
  synthetic AVI; independently authored rectangle arithmetic, no copied
  source/tables; no cursor, palette/16bit, resizing or network.
- Eight native AV1 closed hierarchical GOP32 paired E/D profiles:
  YUV420P8/10/12 and YUV422P10, up to 96 shown frames at the prior
  shape/clock bounds. Actual 33/96-frame sequences; 8 groups, 51 rejects,
  516 shown frames, 240 hidden+240 show-existing, 20 independently
  restartable GOPs, 600,878 genuine lower-bit samples. Native exact
  FFmpeg9.1/libdav1d decoded planes and PTS/key schedule.
  Worst peak/RMS by format: 4208 13/1.263, 42010 38/3.731,
  42012 47/4.893, 42210 48/4.337, unchanged quality gates.
  Earlier GOP8/16 retained, no general wire encoder equality.
- DTS Core 32 further indexed-clock configurations within prior
  fixed-rate profile: 8/11.025/12/16/22.05/44.1kHz for mono/stereo/3.0/
  quad-side/5.0-side; 5.1-side at22.05/44.1kHz. Strict exact native
  floor-even and independently verified FFmpeg ceiling-four frame sizes,
  no arbitrary FSIZE. 156 groups +330 rejects:130 native source E/D
  quality groups,26 actual matching foreign DCA streams. Worst source
  fullband noise42.61495656dB, impulse35.50560572dB, LFE26.33305483dB;
  crossread max S32 peak2405, lane relative5.00764e-5. Six foreign
  3.0 DCA conversions rejected; lowest four 5.1 rates excluded due
  LFE quality. Existing DTS regression retained. No arbitrary bitrate
  or DTS-HD/extension claim; dependency patch unchanged.
- `trace_headers` bounded MPEG2 progressive Main 4:2:0 structured
  trace: sequence and extension, GOP, I/P/B picture and picture coding
  extension, row-slice prefixes, sequence end. 36 groups/21 rejects,
  432 exact packet passthrough comparisons, 27,954 exact field names,
  bit offsets, widths and values vs pinned FFmpeg9.1 trace_headers.
  No macroblock/entropy, optional matrix, unsupported extension,
  interlace, nonrow slice or global log formatting claim.
- XBM parser: canonical X11 byte literal images without raster
  reconstruction, exact #define start and };LF end, dimensions and
  literal extent validated, no X10/comment/C expression. 96 groups/
  48 rejects, 272 exact packet/hash/dimension comparisons across
  encoder-generated and authored images, odd widths,8 chunk partitions.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: debug and release each 795/795 Rust tests,
483/483 checker invocations, 16,520 grouped scenarios +26,899 separately
counted expected rejections = 43,419/43,419 each.
Six new invocations: 386 positive groups and 1,060 rejects.
Frozen manifest 8,361 paths SHA256
`8cb16a0d1316d2947fe7d0f24bb1fe81230467d9d52c1616052aafb32af5425d`.
Lock SHA256 `10cf83e675593dede24762daa7538e1ba8461efbc04b28377f57292de123cdd9`.
Debug candidate `1a47208e5dbb84b32f086c895fa899ed8e77d4202865855b80a16fdcfc4f66b4`;
release candidate `8350f454dde74e27f2d1725d3e9660d33233bfa9edf815a539eb1d4bf06321a6`.
Independent separate debug verifier `c9e13b4c801146f840d1cceb5b448a931b478cfbed618f7ff955c2576783a69e`:
795/795 Rust tests, 191 checker invocations (6 new +185 regression),
10,258 groups +16,644 rejects; exact manifest pre/post and three
byte-identical catalogs. Provenance 124 locked registry packages,
14 pristine upstream patch admissions and 236 declared non-product
exclusions; no dependency/version/vendor or patch changes. Historical
lock and pristine receipts retained. Exact 79-path qualified Windows
MP4 source manifest verified unchanged. No scoped findings.

521 registered codec profiles/349 unique native directions, of which
345 map to observed FFmpeg registrations (+2), 49 parser (+1), 48 BSF
(+1). PSX, CSCD, VBLE and QOA native-only encoders. Full R03 OPEN;
full release checker BLOCKED, zero gates verified, no release authorization.
Diagnostic coverage is not a complete upstream feature denominator.
[Evidence](evidence/R03_LINUX_WAVE85/).
