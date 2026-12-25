# R03 Wave49: UtVideo, classic EA ADPCM, APE profiles, ProRes alpha, PGS decode

Bounded native Rust implementation, independent FFmpeg 9.1 oracle.
No full R03, API/ABI, all-platform or release acceptance claim.

- Native UtVideo D/E: single-slice-left-yuv8-progressive YUV420/422/444P8,
  BT.601 matrix, unspecified range, even 2..512 x 2..288, fixed25fps,
  exact 16-byte ULY0/2/4 stream metadata. Frame-local dynamic Huffman with
  bounded 32-bit complete reverse-canonical tables including single-symbol
  zero bits, E histogram heap, left prediction across rows. 36 dual groups,
  2,096,640 exact raw bytes per direction, 21 wire-identical packets,
  total native/reference coded bytes both 737,232, 36 rejects. No RGB,
  multislice, interlace, median or container.
- Native classic EA ADPCM D: independently derived LE count and two
  history anchors, 28-sample/15-byte groups per lane, mono combined nibble
  control or stereo channel-packed two controls; four predictors x sixteen
  scales using rounded combined Q8, independently anchored packets. Mono/
  stereo S16LE 8/16/22.05/32/44.1/48kHz, 272 groups/channel, <=4096B
  packet, exact extent or zero-fill to4096 under one group's bytes. Strict
  timing/identity/metadata/quota. 48 groups, 60 reference packets,
  280,056 scalar comparisons exact, 12 extra unpadded and 12 independent
  restart comparisons, 144 rejects. No container or encoder.
- APE 3990 D: pinned oxideav-ape0.0.4, all five compression modes 1000–5000
  Fast/Normal/High/ExtraHigh/Insane, U8/S16LE/S24LE mono/stereo 44.1/48kHz,
  version3990/flags0 exact extradata, aligned offset0 packets <=32768
  frames/2MiB, strict sample range and CRC. 300 groups, 993 frames,
  446,850 scalar samples bit exact against FFmpeg9.1 independent decode
  of pinned native vendor-generated synthetic one-frame carriers, FFprobe
  packet/extradata verification, 540 rejects. Qualification-only fixture
  action for synthetic carriers is not a runtime encoder/catalog claim
  (no FFmpeg APE E). Existing decode registration expanded.
- ProRes 4444 alpha16 D/E: pinned backend, progressive version1,
  aligned16x16 macroblocks <=1920x1080, 25fps independent frames,
  QI2 encode, 16-bit coded alpha; explicit alpha run/region extent
  checks and strict boundary chroma TR/BL normalization. Six bidirectional
  groups including 720p, 8,124,416 raw bytes per direction, 1,015,552
  alpha samples exact native roundtrip, 12 rejects including repaired
  outer/frame/picture/slice extent containing an extra alpha byte.
  Source peak177/RMS39.799759, native color cross peak41/RMS18.921005,
  independent stream D cross peak40/RMS16.943643, in normalized 16-bit
  units. Native alpha cross peak0.983429 and external alpha peak0.014420
  in normalized 10-bit opacity. FFmpeg 10-bit decoded oracle only and
  16-bit surfaces do not establish normative 16-bit color bitstream.
  Wave48 non-alpha chroma quadrant targeted crossread independently
  tested (distinct TR/BL, exact on independent spot test). No MOV,
  bitrate/profile certification.
- Native PGS bitmap D: upstream observed pgssub decoder, canonical
  hdmv_pgs_subtitle, alias pgssub. Complete epoch-start single uncropped
  object <=256x256, canvas <=4096x4096, neutral chroma grayscale
  limited-range binary alpha, explicit 90kHz positive timing, literals/
  short+long runs/end rows and clear. Three groups, three bitmap
  rectangles (268 object pixels) plus three clear events, byte-exact
  externally composited RGBA canvas at PTS1s and pre-clear2s, exact
  position + framecrc timing/checksum, 12 rejects. Prior PGS merge
  validator reused with no behavior change. No color/partial alpha/
  fragmented objects/cache/SUP demux/render claim.

No dependency lock or patch changes. 125 pinned registry packages, 10
pristine upstreams/local patches and 235 declared non-product exclusions
checked. FFmpeg only an external test oracle; test transport and synthetic
fixtures do not assert runtime container support, patent clearance or
whole-process memory quota. Previously qualified MP4-clip slice preserved.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: debug and release each 568/568 Rust tests,
290/290 checker invocations, 5,504 grouped scenarios + 8,777
expected rejections = 14,281/14,281 each. Five new checker invocations,
393 groups and 744 rejects. All raw statuses retained. Frozen manifest
7,777 paths SHA256
`4f77586130bd9847b8dc231ff247156149334f1d7a5e84387924de2625a8c1db`.
Lock unchanged
`a4d5b960eab28777341c4e92ecd889c6bc66b527c1fefac0ed01d5e46f1fecf4`.
Debug candidate
`1856fa6328a090c6e122ae6b91243c3c28f2a0edb814dffee0d5022506c849ac`;
release candidate
`3fe22cb881578a97a1fec9885b8e0caf3a64f6b25ae06d49a2448b22e34ef9b4`.
Independent separate debug verifier
`ce4b111a75d8e251710784dd67b0461295247a0a0f59372f68b8532ec8876e06`:
568/568 tests, 35 selected checker invocations (5 new +30 regressions),
1,942 groups +2,662 expected rejects, exact manifest pre/post, three
catalogs byte-identical across independent and final binaries, provenance
and unchanged FFV1 strict-patch pristine replay (34 files) verified.
No outstanding scoped findings. Transient pre-freeze concurrent build
error is not final status.

351 registered codec profiles /265 native directions, of which 264
map to observed FFmpeg registrations (+4), 25 parser, 28 BSF
registrations. PSX E remains native-only extension. Full R03 OPEN;
full release checker BLOCKED, zero gates verified, no release authorization.
[Evidence](evidence/R03_LINUX_WAVE49/).
