# R03 Wave37: ALAC32, WavPack24, AV1 High temporal, ASP matrices and MJPEG-A

Bounded native Rust implementation, independent FFmpeg 9.1 oracle.
No full R03, API/ABI, all-platform or release acceptance claim.

- ALAC PCM32 canonical stereo and 3–7-channel D: compressed shifted
  8/16 CPE, type0 order0/31 unweighted; SCE raw or compressed. FFmpeg9.1
  rejects raw/unshifted CPE, so no broad PCM32 or multichannel encode
  claim. Independent synthetic CAF transport cross-read, 96 groups,
  50,760 scalar samples exact, 42 rejects; 7.1 wide excluded.
- WavPack S24LE D/E: mono/stereo, 3.0/quad/5.0(back)/5.1(back) 44.1/48kHz,
  canonical member-set and layout, sample width and CRC. FFmpeg oracle
  explicitly requests 24-bit raw depth. 12 bidirectional groups,
  41,706 scalar samples bit-exact each direction, 60 rejects.
- MPEG-4 ASP default MPEG quantization matrix progressive half-pel
  I/P/B D, separate named profile, 25Hz <=2B, no custom matrices/QPEL,
  GMC/interlace. 6 groups, 88 pictures incl46 B, 2,774,016 bytes, max
  pixel difference 2, 14 rejections including cross-profile rejection.
- AV1 High YUV444p8 hierarchical temporal E/D: separate named capability,
  actual ALTREF and show-existing, independent FFmpeg9.1/libdav1d.
  Five cases, 71 shown, 25 hidden and 25 show-existing, 1,234,944 bytes
  exact native D vs reference; 7 exact closed-GOP restarts, worst source
  reconstruction peak22/RMS2.465612, 15 rejects.
- Native MJPEG-A header-insertion BSF `mjpegadump` (static source
  `mjpega_dump_header`): single baseline picture validates native MJPEG
  parser before inserting one 44-byte APP1 with exact offsets. One each
  DQT/DHT/SOF/SOS, no pre-existing APP1 or field pairs. 9 byte-exact
  groups and 6 rejects.

No dependency additions or changes. No claim of global allocator quota,
whole-graph memory safety or patent clearance.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: both debug and release 502/502 Rust tests,
223/223 checker invocations, 2,802 grouped scenarios + 1,583 separate
rejections = 4,385/4,385 each. Five new invocations added 128 groups
and 137 rejects. Checkers executed in separate temporary directories
with bounded concurrency; all raw statuses retained. Frozen manifest
7,594 paths SHA256 `b039068e2d4152515fc8994060bf5f27487d5e74e3223f79cb40e7f0371294aa`.
Lock unchanged `fd39584675b6a4c68416abbef2950b0fe162fce326cf7d32e1cc68294b18c2a9`.
Debug `67d575ba729c4a45a762abef86d32d783a1b88b0cb5aaf5b1390989de2385871`;
release `70ac68298bac076950df4a2217d9c2d81ab4f3209c17ddcf51eb95b88eff157f`.
Independent separate debug verifier
`5f8e456ec1b1727c26f9a4d4f10063735ef2bb3e0265614c3b0c9e609b8a084d`:
502/502 tests, 23 oracle invocations, 346 positive groups +383 rejects,
manifest matched pre/post, provenance unchanged; three catalogs
byte-identical across independently compiled binaries. All new checks
and 18 prior regressions passed. No outstanding scoped findings.

254 registered codec profiles /210 native directions, of which 209
map to observed FFmpeg registrations (unchanged); 23 parser and
24 BSF registrations (+1). New profiles expand existing mapped directions.
PSX E remains native-only extension. Full R03 OPEN; full release checker
BLOCKED, zero gates verified, no release authorization.
[Evidence](evidence/R03_LINUX_WAVE37/).
