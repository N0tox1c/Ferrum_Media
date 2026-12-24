# R03 Wave46: ZMBV, ADPCM CUNNING, FFV1 high-bit four-slice, WavPack float, AV1 split

Bounded native Rust implementation, independent FFmpeg 9.1 oracle.
No full R03, API/ABI, all-platform or release acceptance claim.

- Native ADPCM IMA CUNNING D: mono/stereo S16LE 8/16/22.05/32/44.1/48kHz,
  channel-major planes, low-first signed nibble residual, independently
  derived geometric step/index recurrence (terminal index60 zero step),
  clipped persistent history and reset, bounded 4096-byte packets/64KiB
  fixture, explicit timing/identity/epoch. 60 groups, 108 reference packets,
  430,836 exact scalar comparisons, 48 expected rejects. No container or
  encoder. Forced-codec synthetic raw test carrier only.
- Native ZMBV v0.1 format8 BGRX wire independent keyframe D/E, BGR24
  input/output, dimensions 1..512, canonical 16x16 block metadata, bounded
  fresh zlib sync flush; no X preservation, palette, delta/inter or carry.
  12 dual cross-read comparisons, 721,467 BGR bytes exact per direction,
  8 rejects. Supplemental independently verified signed FFmpeg 9.1 source
  SHA `1a4d394ae63d190a526cd052eb4415c156b5c5e2df37efab41a7de0b8fde2433`,
  prior pinned key fingerprint FCF986EA15E6E293A5644F10B4322F04D67658D8.
  Oracle ffmpeg SHA `8a15c2bd5299aa298228270c1cccc0dad6c64328844e41a82e9c9959035d7d6d`,
  ffprobe SHA `09a5e60766d63c961882b1dcd243fac2987076d4039a4b4671f15375b41edfab`.
  Oracle retained separately, not distributed/runtime product dependency.
- FFV1 v3 strict 2x2 raster YUV420p10LE/YUV422p10LE/YUV444p16LE D/E:
  six added profiles, fixed25fps independent keyframe, complete aligned
  raster coverage, CRC/status, canonical extradata, width/height divisible4,
  42010/42210 <=1,048,576 pixels, 44416 <=524,288 pixels, <=4MiB packet.
  30 groups, 1,414,400 raw bytes exact source==native D(native E)==FFmpeg
  D(native E)==native D(FFmpeg E), 240 valid CRC slices, 199 rejects
  (42010 10/68 and 326,400 bytes; 42210 10/68 and 435,200 bytes; 44416
  10/63 and 652,800 bytes). Full unsigned 16-bit range tested. No arbitrary
  slicing, inter, RGB/alpha. Strict patch predecessor receipts immutable;
  independently replayed all 34 pristine upstream files. Diff
  `7b2ec60841c6cdc4b213d6565f00faf63c118d98242a0e36e9e39de517a47002`,
  decoder `f272113ea98f61c8a3d0acd7d311b8edc672bcafb6bf9dc401918023a72c287c`.
- WavPack strict FLOAT_DATA F32LE mono/stereo 44.1/48kHz, 44 encoder /
  native roundtrip groups, 65,538 exact scalar IEEE-754 bit patterns for
  native encoding and FFmpeg decode, including signed zeros, subnormals,
  infinity and NaN payloads. 36 accepted foreign decode groups, 53,622
  exact patterns, eight foreign low-exponent anchor cases explicitly
  rejected on CRC; 328 rejects total including extension CRC. Encoder
  safe-anchor literal fallback for low-normal exponent; decoder strict
  accepted block subset only, not full FLOAT_DATA foreign decode/hybrid.
  Existing WavPack directions expanded, no new lock dependency.
- Native AV1 frame_split BSF: complement of strict merge, fixed regular
  sequence, base-layer low-overhead sized complete frame OBUs, TD/sequence
  only first piece, hidden frames followed by one shown terminal or
  show-existing header, max16/512KiB, inherited explicit packet timing and
  checked position; no entropy/tile/scalability. Three groups, 96 temporal
  units ->133 frame packets including 37 hidden, exact FFmpeg9.1 framecrc
  PTS/DTS/duration/size/checksum and IVF muxer cross-read normalizing its
  inserted continuation TD only; native split+merge exact, nine rejects.
  No claim of FFmpeg internal AV_NOPTS packet equivalence.

No dependency lock changes. 125 pinned registry packages, 10 pristine
upstreams/local patches and 235 declared non-product exclusions checked.
FFmpeg only an external test oracle; test transport and synthetic fixtures
do not assert runtime container support, patent clearance or whole-process
memory quota. Previously qualified MP4-clip slice preserved unmodified.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: debug and release each 548/548 Rust tests,
274/274 checker invocations, 4,278 grouped scenarios + 4,972
expected rejections = 9,250/9,250 each. Seven new checker invocations,
149 groups and 592 rejects. All raw statuses retained. Frozen manifest
7,746 paths SHA256
`b3a188f8f9f0af3307bb656506582ebbeb5446b33ff4f44e352d5a1fc04caa7d`.
Lock unchanged
`a4d5b960eab28777341c4e92ecd889c6bc66b527c1fefac0ed01d5e46f1fecf4`.
Debug candidate
`12c73d553653053bc516828bd273502470be3e4f9130862b1c4d0344e1b488d2`;
release candidate
`efa2fdf95ebd52725d2655b24bab2bc03e80917740f423a3b4a5e898c44f535d`.
Independent separate debug verifier
`fbc4c217e154ce4760178014af2382a8d6a304462c014a976fac7c04456a6281`:
548/548 tests, 38 selected checker invocations (7 new +31 regressions),
1,411 groups +3,043 expected rejects, exact manifest pre/post, three
catalogs byte-identical across independent and final binaries, provenance
and pristine patch replay plus supplemental signed oracle independently
checked. No outstanding scoped findings. Unified-patch context spaces
preserved; transient pre-freeze concurrent build error is not final status.

329 registered codec profiles /255 native directions, of which 254
map to observed FFmpeg registrations (+3), 25 parser, 26 BSF (+1)
registrations. PSX E remains native-only extension. Full R03 OPEN;
full release checker BLOCKED, zero gates verified, no release authorization.
[Evidence](evidence/R03_LINUX_WAVE46/).
