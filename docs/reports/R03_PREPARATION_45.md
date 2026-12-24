# R03 Wave45: FFVHuff 10-bit, FFV1 v3 2x2 grid, WavPack 6.1/7.1, DAT4, AV1 merge

Bounded native Rust implementation, independent FFmpeg 9.1 oracle.
No full R03, API/ABI, all-platform or release acceptance claim.

- Native FFVHuff 10-bit progressive left YUV420p10LE/YUV422p10LE D/E
  explicit registration, complete reverse-canonical length tables of 1024
  symbols max24 bits, planar whole-plane left residues modulo1024, even
  2..512 x 2..288. Reject high input bits, no YUV444p10 PixelId, interlace,
  median/gradient/adaptive/other depths. 18 dual FFmpeg9.1 groups, all 18
  wire-byte-exact native packets, 1,693,440 raw bytes each direction
  (420725760/422967680), two custom fixed10 table E crossreads with
  4,032 bytes exact, 22 rejects. No new dependency.
- FFV1 v3 2x2 raster YUV420p8 D/E: fixed25fps independent keyframe,
  CRC range-default, W/H divisible by4, <=1,048,576 pixels, <=4MiB packet.
  Each of four slices must cover one distinct cell in raster order and
  consistent progressive/unknown picture structure/normalized SAR; checked
  complete luma/chroma plane coverage and exact footer extents. Ten groups,
  163,200 bytes exact source==native D(native E)==FFmpeg9.1 D(native E)==
  native D(independent FFmpeg E); 80 valid slice groups across native and
  reference packets, 63 rejects incl duplicate/reordered/missing slices
  with valid per-slice CRC, CRC/status/offset/profile/unaligned geometry.
  Canonical caller encode configuration SHA
  `9125967bb96ef5c546ed173e5be8d0fcec40716f099bc7441e128b43dcd95d87`.
  Two added profiles, existing FFV1 directions.
- WavPack canonical 6.1 (0x70f FL/FR/FC/LFE/BC/SL/SR) and 7.1
  (0x63f FL/FR/FC/LFE/BL/BR/SL/SR) D/E for PCM16/24/32 at 44.1/48kHz.
  Two-byte mask metadata odd-length/pad canonical; no invented speakers or
  core changes. 84 groups (993 frames, seven patterns x3 depths x2 rates x2
  layouts), 625,590 scalar samples exact in each direction and native
  roundtrip, ffprobe confirms width/rate/layout; 780 rejects incl 60
  extension CRC, high-byte mask, noninitial index, last member/main CRC.
  Existing row expanded; prior unsupported channel count 7→9 in WavPack
  32-bit mono/stereo and surround checkers because 7/8 now supported.
- Native ADPCM IMA DAT4 D: mono/stereo S16LE 8/16/22.05/32/44.1/48kHz,
  equal channel-major regions per packet, each four-byte opaque prefix,
  MSB-first product IMA, clipped persistent history across packet boundaries,
  zero initialization and reset; max4096B packet and 64KiB fixture. 48
  groups, 96 actual reference packets, 411,540 scalar samples byte exact;
  each group independently replays zero-vs-random prefix invariant through
  both decoders. 54 rejects. Forced independent FFmpeg9.1 synthetic raw
  carrier, explicit packet durations. No prefix semantics/encoder/container.
- Native AV1 frame_merge BSF: low-overhead sized base-layer complete
  frame OBUs, regular fixed sequence, TD-started units one shown terminal
  frame (incl show-existing), up to16 parts/512KiB, same explicit PTS/DTS/
  duration; bounded reset/flush, no entropy/tile/scalability. Three groups,
  synthetic libaom clips 25+32+39=96 TUs, 133 frame packets, 37 hidden.
  FFprobe split packet PTS/size/hash before filtering, then independent
  FFmpeg9.1 BSF exact original TU merge plus native byte and PTS equality;
  nine rejects. Base oracle and pinned system generator test only.

No dependency additions or lock change. Existing codec_ffv1 0.1.0 strict
patch extends prior wrappers for a distinct fixed 2x2 independent raster
slice profile; prior Wave41/43/44 receipts immutable. Exact independent
pristine replay of 34 files; updated diff SHA
`220ad7eee73d26422d23891040bbd25d718f7880044537ae7954a600e5befc94`,
patched decoder SHA `9599a4715a32209f0902dbe20d2207776a7b4c570bfc90f419be22897a907f49`.
See `drafts/r03/dependency-provenance/wave45-ffv1-patch.json`.
Generated unified-diff context spaces preserved; product source diff check clean.
FFmpeg only an external test oracle; test transport and synthetic fixtures do
not imply runtime container support. No patent clearance or whole-process
memory-quota claim. Previously qualified MP4-clip slice preserved unmodified.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: both debug and release 543/543 Rust tests,
267/267 checker invocations, 4,129 grouped scenarios + 4,380 separate
rejections = 8,509/8,509 each. Five new invocations added 165 groups
and 928 rejects. All raw statuses retained. Frozen manifest 7,733 paths
SHA256 `4ac5c2350a4b1411ad65fcdac73c70047390458efe935ca681dd67ebd9e5d832`.
Lock unchanged `a4d5b960eab28777341c4e92ecd889c6bc66b527c1fefac0ed01d5e46f1fecf4`;
125 pinned registry packages, 10 pristine upstreams/local patches.
Debug `542035b23c6f5b0f32343b51776f5ea80f8070a06cfa84b8cb81fd39a42b5c13`;
release `419106cec5a8d2ed946924bfa7e6be5bac1ac3a230f3d80769fc2d00e0ea6eb1`.
Independent separate debug verifier
`80ef95c1ad3c65f2ba3299e8d6cf72b48587525c3ca99d263b35b0f743c20d50`:
543/543 tests, 28 oracle invocations, 1,166 positive groups +2,442 rejects,
manifest matched pre/post, final FFV1 patch exact pristine replay, three
catalogs byte-identical across independently compiled binaries. All five
new checkers and 23 prior regressions (including modified prior WavPack32
checks) passed. No outstanding scoped findings. Transient pre-freeze
concurrent build error not final qualification.

320 registered codec profiles /252 native directions, of which 251
map to observed FFmpeg registrations (+1); 25 parser, 25 BSF (+1)
registrations. PSX E remains native-only extension. Full R03 OPEN;
full release checker BLOCKED, zero gates verified, no release authorization.
[Evidence](evidence/R03_LINUX_WAVE45/).
