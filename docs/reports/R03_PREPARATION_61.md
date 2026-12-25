# R03 Wave61: SOL DPCM, lower Dolby surround clocks, temporal CSCD, VP9 ALTREF, DNxHD parser

Bounded native Rust implementation, independent FFmpeg 9.1 oracle.
No full R03, API/ABI, all-platform or release acceptance claim.

- Sierra SOL DPCM packet decoder, tags 1 (legacy reversed negative
  nibble), 2 (ordinary negative nibble) U8 and 3 nonlinear 8-bit
  S16LE, 22050/44100 Hz mono/stereo. 62 groups/186 native partitions,
  explicit packet tags and exact measured transfer per lane via
  qualification-only SOL carriers (legacy header checked); 22 rejects.
  No SOL demux/encoder.
- AC-3 and E-AC-3 32/44.1 kHz named 5.0(side)/5.1(side) decoder
  expands Wave60 48kHz profile, strict speaker order and clock.
  28 groups/140 rejects, independently qualified SNR >=40 dB.
  E-AC-3 44.1kHz 5.1 remains excluded after failed SNR.
  Experimental AC3/EAC3 surround encoders also not admitted (failed
  LFE/chirp quality); unchanged mono/stereo encoder scope.
- CamStudio CSCD LZO1X registered named temporal BGR24 decoder,
  native.cscd.lzo-bgr24-temporal.decode, modular additive residual,
  key refresh, repeat and bounded LZO, lifecycle/epoch/key flag
  and timestamps/backpressure. 12 sequences/120 exact displayed
  frames up to 1920x1080, 96 rejects. No zlib or encoder claim.
- VP9 Profile0 native ALTREF encoder, rusty_vp9.vp9.altref-group4.encode:
  16..128 8-aligned I420, 4..16 frames at 25fps, lag4 forced ALTREF,
  Q index1, no temporal prefilter, single initial key, streaming
  backpressure and short-tail flush. Seven positive groups/58
  displayed frames, 14 actual hidden+shown superframes, 14
  show-existing, 768,000 decoded bytes identical across native
  and FFmpeg9.1, max source sample error1/RMS0.258. Seven rejects.
  No generic encoder conformance or additional upstream mapped row.
- DNxHD structural parser: seven fixed CIDs 1235/1237/1238/
  1250/1251/1252/1253, 1080p/720p yuv422 8/10bit, 25/29.97/50fps
  qualification transport. Frame extent, header and trailer; ten
  streams over five split sizes (50 exact packet hash/extent/
  key/dimensions/pixfmt scenarios), 26 rejects. No entropy/CRC,
  DNxHR, interlace, timing or decoder/encoder claim.

No dependency lock or patch changes. FFmpeg only an external test
oracle. Qualification-only transport and synthetic fixtures do not
assert runtime container support, patent clearance or whole-process
memory quota. Core and previously qualified MP4-clip slice unchanged.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: debug and release each 648/648 Rust tests,
350/350 checker invocations, 7,398 grouped scenarios + 12,177
separately counted expected rejections = 19,575/19,575 each.
Five new checkers, 159 positive scenarios and 291 expected rejects.
Frozen manifest 7,881 paths SHA256
`c9a002b61c75e446ef8563527d07970b337d3d4ae0a08db1b7866074f41b2c38`.
Lock unchanged `a4d5b960eab28777341c4e92ecd889c6bc66b527c1fefac0ed01d5e46f1fecf4`.
Debug candidate `f1f9b32abd5b98cd3f79ba0cb56742c370fb4a6cc5b0b20be13db38403bae6a8`;
release candidate `b2aff8d25de3cb626ab39e69d037284f4d6a64e05547ff5b72b2a270f1203de7`.
Independent separate debug verifier
`49ab3fa9a9050c16adca41178a58bde15fbe1a7319a8e3b0f99b388a331d981f`:
648/648 tests, 50 checker invocations (5 new +45 regressions),
1,080 positive scenarios +1,868 expected rejects, exact manifest pre/post,
three byte-identical catalogs. Provenance: 125 pinned registry packages,
10 pristine upstreams/local patches, 235 declared non-product exclusions.
No outstanding scoped findings.

403 registered codec profiles /295 unique native directions, of which
294 map to observed FFmpeg registrations (+1), 28 parser (+1), 34 BSF.
PSX E remains native-only extension. Full R03 OPEN, full release checker
BLOCKED, zero gates verified, no release authorization.
[Evidence](evidence/R03_LINUX_WAVE61/).
