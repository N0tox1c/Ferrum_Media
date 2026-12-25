# R03 Wave83: Ulead DV audio, Deluxe Paint ANM, high-depth AV1 GOP16, SBC and packet diagnostics

Bounded native Rust implementation, independently checked with FFmpeg 9.1.
No full R03, API/ABI, all-platform or release acceptance claim.

- Native Ulead DV audio-only DIF decoder, 48kHz locked linear 16-bit
  stereo, separate named NTSC/PAL profiles, canonical audio DIF ID/order
  and AAUX source pack. NTSC 1600/1602 and PAL1920 sample counts.
  Independently authored shuffle equations verified by synthetic
  unique-marker black-box comparisons and primary ITU-R BT.1618
  (SMPTE314M-1999) §4.6.2.2–3, PDF pp.16–19:
  [standard](https://www.itu.int/dms_pubrec/itu-r/rec/bt/R-REC-BT.1618-0-200305-S!!PDF-E.pdf).
  25 groups/21 rejects, 60 distinct complete audio DIF frames and
  208,080 scalar PCM values bit-exact versus FFmpeg9.1; canonical
  audio-only WAV packing tags 0x215/216 used for independent oracle.
  No whole DV demux, nonlinear 12-bit, arbitrary rates or streaming
  parser acceptance.
- Independently authored native Deluxe Paint ANM/LPF sequential
  animation D: fixed exact1152-byte BGR0 palette, indexed raster
  expansion to RGB24, dimensions1..640×1..480, integer1..60fps,
  maximum64 frames, short/long literal/fill/skip (extended skip
  through32767) and explicit stop retaining old suffix; complete
  initialized first raster, transactional next state.
  48 groups/583 rejects/216 frames exactly match independently
  constructed LPF oracle including 640×480. No page demux, looping
  records, palette cycling, random seek or error concealment.
- Six distinct high-depth native AV1 temporal E/D profiles: closed
  hierarchical GOP16 with actual hidden references and show-existing
  beyond previous GOP8, YUV420P10LE/YUV420P12LE/YUV444P12LE,
  25fps through64 displayed frames. 9 groups/39 rejects, 342 displayed
  frames, 147 hidden+147 show-existing frames, 27 independently
  restartable GOPs, 984,903 nonzero low-bit reconstruction samples.
  Native exact decoded planes and packet/display PTS/key schedule
  against pinned external FFmpeg9.1/libdav1d; actual key16/32/48;
  prior quality bounds preserved (10-bit worst peak63/RMS3.62107,
  12-bit peak39/RMS4.83129), previous GOP8 separate and retained.
  No libav wire encoder equality or arbitrary profile claim.
- Native lower bitrate standard SBC adds 128 exact named four-band
  configurations: four rates16/32/44.1/48kHz, mono/dual/stereo/joint,
  loudness/SNR, 4/8/12/16 blocks; bitpool16 mono/dual or32
  stereo/joint via explicit suffix p16/p32, legacy profiles retained.
  384 native cross-read patterns (noise/pulse/silence) plus 17 actual
  same-profile foreign D =401 groups/145 rejects. Source max
  RMS865.125193, correlation>=.988990855; native/external S16
  abs<=4/RMS<=1.260580224, unchanged PCM/source quality gates.
  Also genuine raw mSBC named **decode-only**: 16kHz mono120 samples,
  57-byte AD0000 header and zero terminal pad bits. Four actual
  FFmpeg9.1 foreign patterns/16 rejects, max S16 abs4 RMS1.34938257.
  E explicitly excluded: direct fullband-noise source RMS1664.3086
  >1500 and corr.960492<.97, despite other patterns passing.
  Evidence retained as excluded trial, not counted PASS. No H2
  transport, separate streaming mSBC parser, arbitrary bitpool or
  Bluetooth conformance certification.
- Native showinfo and explicit null BSFs. ShowInfo structured packet
  index, extent, signed/unknown exact rational PTS/DTS/duration and
  seed-zero Adler32; Null identity; both preserve shared payload
  pointer, ordered metadata/side-data, flags/position/timing and
  lifecycle/epoch. 40 groups/14 expected rejects, 388 actual packet
  comparisons (194 each): synthetic binary, MPEG2, MPEG4 B-frame
  MP4 negative DTS/reordering, WAV PCM mono/stereo and SRT.
  Exact FFmpeg9.1 raw packet output/checksum; no global log text
  formatting compatibility claim.

No dependency/version/vendor or patch changes. Historical exact
lock/provenance chain retained, 124 locked registry packages, 14
pristine upstream patch admissions and 236 declared non-product
exclusions. FFmpeg only external oracle/fixture tooling, not runtime.
Core/R02 and previously qualified Windows x64 MP4 cutter/workflow
unchanged. No general carrier, patent clearance or process-wide
memory budget inferred.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: debug and release each 782/782 Rust tests,
472/472 checker invocations, 15,289 grouped scenarios +24,904 separately
counted expected rejections = 40,193/40,193 each.
Six new checker invocations: 527 positive groups and 818 rejects.
Frozen manifest 8,343 paths SHA256
`7ed3d38bf0071871e16736655e5f606142f1849ed726f63e0d007f9e8ccc3d33`.
Lock SHA256 `10cf83e675593dede24762daa7538e1ba8461efbc04b28377f57292de123cdd9`.
Debug candidate `200b0d63399070a201112d7961fe4c5d860e85b0a8a7ab9ff5554eda57e792ea`;
release candidate `bdba144b4849a2585e38d33b6b573d45a328665786dfd0d76897ae3ef4518dbb`.
Independent separate debug verifier
`9b001dd7ed346f516cc6f0b5c0fde0a20d03a20d62afc32d99b97eeba7e43b0f`:
782/782 Rust tests, 180 checker invocations (6 new +174 regression),
9,027 groups +14,649 rejects; exact manifest pre/post and three
byte-identical catalogs. Provenance 124 locked registry packages,
14 pristine upstream patch admissions and 236 declared non-product
exclusions; no dependency/version/vendor or patch changes. Historical
lock and prior pristine receipts retained. Exact 79-path qualified
Windows MP4 source manifest verified unchanged. No scoped findings.

494 registered codec profiles/342 unique native directions, of which
338 map to observed FFmpeg registrations (+2), 47 parser, 47 BSF (+2).
PSX, CSCD, VBLE and QOA native-only encoders. Full R03 OPEN;
full release checker BLOCKED, zero gates verified, no release authorization.
Diagnostic coverage is not a complete upstream feature denominator.
[Evidence](evidence/R03_LINUX_WAVE83/).
