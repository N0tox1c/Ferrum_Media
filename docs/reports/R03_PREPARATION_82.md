# R03 Wave82: VIDC encoding, native Simbiosis IMAX, HEVC RExt GOP8, standard SBC matrix and VP9 raw reorder

Bounded native Rust implementation, independently checked with FFmpeg 9.1.
No full R03, API/ABI, all-platform or release acceptance claim.

- Native Acorn VIDC signed logarithmic PCM encoder uses the nearest
  reconstruction code, ties toward lower magnitude and canonical silence.
  Acorn Computers Limited VIDC Datasheet (1986), printed p33/PDF p37 §6,
  documents eight linear chords × sixteen steps and doubled steps.
  [Primary datasheet](https://chrisacorns.computinghistory.org.uk/docs/Acorn/Misc/Acorn_VIDC_Datasheet.pdf).
  8 groups, 524,288 scalar S16LE lanes (every signed16 value in each of
  eight tested mono/stereo 8/44.1/48/96kHz groups), 256 4KiB input
  blocks, 6 rejects; every selected code nearest by independent complete
  FFmpeg9.1 decoder level table; reconstructed S16LE bytes exactly
  match its decoder, maximum quantization 644 LSB. Frozen reference
  encoder sentinel [-32768,0,32767] emits 00 ff 80 => [0,-32124,1980];
  native deliberately selects ff 00 fe => [-32124,0,32124]. No
  bitstream equality to FFmpeg encoder asserted; independent quality
  and external decoder cross-read only. Prior VIDC D passed unchanged.
- Independently authored native Simbiosis IMAX sequential video D,
  320×160 packed RGB24 1–60fps, up to 64 frames: indexed raster,
  first complete initialized picture, persistent 32KiB literal-symbol
  dictionary, literal/RLE/short/extended skip and dictionary copy,
  canonical full BGRA 256-entry palette update via explicit opaque
  IMAX type1 packet side data, all alpha255; partial foreign palette
  wire updates independently reconstructed in tested fixture carrier.
  60 groups/484 rejects/420 frames exact against independent
  FFmpeg9.1 and separately calculated expected pixels. Additional
  uncounted 64-frame 60fps boundary test exact 9,830,400 RGB bytes.
  No native IMAX demuxer, random seek, concealment, later key flags,
  LGPL source copied or proprietary codec tables.
- Separate high-depth weighted HEVC RExt reference B-pyramid GOP8 D
  for YUV420P12LE/YUV422P10LE/YUV444P12LE. Single midpoint refB and
  seven B pictures per P interval, up to 33 frames, strict
  reference/POC/DTS/sequence isolation. Genuine foreign x265 RExt
  temporal input; 12 groups/172 rejects, 252 frames /210 B/30 refB/
  189 actually weighted multireference B, 2,746,335 nonzero lower-bit
  B samples, exact independently reconstructed planes and PTS.
  Prior Wave81 weighted GOP4 preserved. No general HEVC RExt E or
  arbitrary temporal profile claim.
- Native scalar SBC normal sync 0x9c named exact configuration
  matrix: 16/32/44.1/48kHz, mono/dual/stereo/joint, loudness/SNR
  allocation, 4/8 bands, 4/8/12/16 blocks; fixed bitpool32/53 (4 bands)
  and40/80 (8 bands) according to mode. 254 admitted combinations
  × deterministic noise/pulse/silence (762 native E/D cross-read) plus
  five true foreign same-profile D (mono at all four rates pool40,
  stereo32kHz pool80), total767 groups/270 rejects. Native/external
  max4 S16 LSB, RMS1.4907702148 <=1.5; source worst RMS499.712876
  <=1500, correlation0.996309 >=.97 after fixed37/73-frame delay.
  Two configurations 16kHz joint loudness 8-band 12/16-block pool80
  excluded because pulse PCM RMS1.50995/1.52257 >1.5; legacy Wave81
  unchanged. Exact named hints, short-frame timestamps, wrong valid
  sibling rejection and state reset validated. No mSBC/arbitrary
  bitpool, codec wire encoder identity or Bluetooth certification.
- Native VP9 raw reorder structural Profile0 filter, raw single-frame
  inputs, first key only, exactly one pending hidden ALTREF refreshed
  slot and future PTS within seven ticks, intermediate contiguous
  shown frames must preserve slot. Synthesizes two-byte show-existing
  packet at display PTS, duration0, preserves original packets.
  10 groups/13 rejects; exact FFmpeg9.1 payload/PTS/key output and
  byte-exact decoded displayed sequence against original ALTREF stream.
  Oracle uses `setts=dts=0:pts=PTS` only after raw reorder to prevent
  CLI output muxer timestamp clamping; no general DTS parity assertion.
  No ingress superframes, explicit show-existing, multiple pending
  references, repeated keys or full entropy validation.

No new dependency/version/vendor or patch changes. Historical exact
lock/provenance chain retained, 124 locked registry packages, 14
pristine upstream patch admissions and 236 declared non-product exclusions.
FFmpeg only external oracle/fixture tooling, not runtime.
Core/R02/MP4 clip unchanged. No general carrier, patent clearance or
process-wide memory budget inferred.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: debug and release each 775/775 Rust tests,
466/466 checker invocations, 14,762 grouped scenarios +24,086 separately
counted expected rejections = 38,848/38,848 each.
Five new checker invocations: 857 positive groups and 945 rejects.
Frozen manifest 8,334 paths SHA256
`37a77d2814b4de72ad4ba30e4dcb7af180296a652476dc5f1805457f88fc7c67`.
Lock SHA256 `10cf83e675593dede24762daa7538e1ba8461efbc04b28377f57292de123cdd9`.
Debug candidate `2ecc88d1e8dc4b6c75fcd210b31eb23064c7fc16df94ab2db9cd225004107353`;
release candidate `21027e28c2ce5765877abf0b61bbd32f9676a52cabeab452cb5ec8277a5a0f57`.
Independent separate debug verifier
`abbeb02188c86b4b30dade30797de396e2e6d32f2ff6db9ae545394b8fb0c51b`:
775/775 Rust tests, 174 checker invocations (5 new +169 regression),
8,500 groups +13,831 rejects; exact manifest pre/post and three
byte-identical catalogs. Provenance 124 locked registry packages,
14 pristine upstream patch admissions and 236 declared non-product
exclusions; no dependency/version/vendor or patch changes. Historical
lock and prior pristine receipts retained. No scoped findings.

486 registered codec profiles/340 unique native directions, of which
336 map to observed FFmpeg registrations (+2), 47 parser, 45 BSF (+1).
PSX, CSCD, VBLE and QOA native-only encoders. Full R03 OPEN;
full release checker BLOCKED, zero gates verified, no release authorization.
Diagnostic coverage is not a complete upstream feature denominator.
[Evidence](evidence/R03_LINUX_WAVE82/).
