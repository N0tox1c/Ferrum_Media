# R03 Wave36: surround ALAC/WavPack, MPEG4 QPEL, VP9 Profile1, SBC framing

Bounded native Rust implementation, independent FFmpeg 9.1 oracle.
No full R03, API/ABI, all-platform or release acceptance claim.

- ALAC canonical 3.0/4.0/5.0(back)/5.1(back)/6.1(back) PCM16/24 D/E:
  shared bit cursor; exact canonical SCE/CPE instance/element order and one END;
  independent channel-distinct synthetic fixtures. Front-wide 7.1 not supported.
  Explicit unknown `maxFrameBytes=0` cookie in cross-read fixture because some
  FFmpeg surround escape packets exceed reference-reported maximum; strict
  advertised cap remains enforced. 30 exact bidirectional groups.
- WavPack 3.0/quad/5.0(back)/5.1(back) S16LE 44.1/48kHz D/E: explicit
  bounded group member construction from pinned Fast mono encoders with named
  channel mask and CRC. Stock multichannel encoder did not cross-read, so it
  is not used as-is. The muted decode API requires successful group CRC;
  strict flags, index, total, block and exact named layout. 8 bidirectional
  groups and 35,748 scalar samples exact each direction; 40 rejects.
- MPEG-4 ASP QPEL I/P/B D: separate named profile, genuine quarter_sample flag,
  explicit progressive geometry, real B ordering, timing and cross-profile
  rejection. 6 groups, 88 pictures/46 B, 2,774,016 bytes, max pixel delta2;
  12 rejects. No proven 4MV macroblock count or complete conformance claim.
- VP9 Profile1 8-bit temporal YUV422p8 and YUV444p8 D: independent libvpx
  synthetic clips, real ALTREF and show-existing, separate named profiles.
  6 clips /176 pictures/58 hidden/48 show-existing, 5,652,480 bytes
  exact, two GOP restarts and 20 rejects.
- SBC elementary parser: ordinary 0x9c, CRC-checked frame geometry, rates,
  bitpool, bounded chunking. 8 independent streams/256 frames, five chunkings,
  40 groups exact FFprobe boundaries, 5 rejects. No mSBC or SBC decoder/encoder.

No dependency additions or changes. No claim of global allocator quota,
whole-graph memory safety or patent clearance.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: both debug and release 501/501 Rust tests,
218/218 checker invocations, 2,674 grouped scenarios + 1,446 separate
rejections = 4,120/4,120 each. Six new invocations added 90 groups and
77 rejects. Checkers executed in separate temporary directories with
bounded concurrency; all raw statuses retained. The complete frozen
source manifest has 7,588 paths, SHA256
`65f1e2fd1c834f35abcba11613114ba8d40367ddee45f2c02d80f472f39db3e4`.
Lock unchanged `fd39584675b6a4c68416abbef2950b0fe162fce326cf7d32e1cc68294b18c2a9`.
Debug `0354720b75d124b38ce876c771301ca82a30e24ca34d4e679c5a42c4d1a9c772`;
release `79e69a7605ec82fa835ad7383fed4245a8278bced524932092114b26c528307b`.
Independent separate debug verifier
`a55c8d3fc27adefca391123d26dff69958165fd0921f9fcb4ce2a4ce1093bb63`:
501/501 tests and 19 oracle invocations, 421 positive groups +215
rejects; manifest matched pre/post, provenance unchanged; three catalogs
byte-identical across independently compiled binaries. All new checks
and 13 prior regressions passed. No outstanding scoped findings.

251 registered codec profiles /210 native directions, of which 209
map to observed FFmpeg registrations (unchanged); 23 parser (+1) and
23 BSF registrations (unchanged). ALAC/WavPack and video expand existing
mapped directions. PSX E remains native-only extension. Full R03 OPEN;
full release checker BLOCKED, zero gates verified, no release authorization.
[Evidence](evidence/R03_LINUX_WAVE36/).
