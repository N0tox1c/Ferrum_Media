# R03 Wave59: Interplay DPCM, Dolby encoder clocks, temporal QTRLE encoding, AVC Main B2 multi-GOP, PNG parser

Bounded native Rust implementation, independent FFmpeg 9.1 oracle.
No full R03, API/ABI, all-platform or release acceptance claim.

- Interplay DPCM packet-level D at 22050 Hz, mono/stereo, S16LE,
  anchored packets <=1024 bytes. Independently measured all 256
  transfer values per lane from pinned forced raw reference transport,
  including irregular central range, checked exact anchors, length,
  saturation and random deterministic patterns. 12 groups (512
  isolated transfer probes included) and 13 rejects. No MVE demux
  or encoder claim.
- AC-3 mono and E-AC-3 mono/stereo encoder clocks extended from
  48 kHz to 32/44.1 kHz. Existing six-block/1536-sample profile,
  256-sample leading and 1280-sample trailing skip metadata.
  24 groups and 96 rejects; FFmpeg cross-read per-lane SNR
  31.477–82.057 dB (25 dB minimum enforced).
  44.1 kHz fixed-floor frame size, effective ~383.578 kbps;
  exact 384000 bps padding cadence and long-run clock drift
  not qualified. AC-3 stereo encoder remains excluded.
- QTRLE RGB24/ARGB32 temporal E now registered at
  native.qtrle.rgb-argb-temporal.encode. Actual partial delta rows,
  bounded skips and literal runs, repeat frames, fixed eight-frame
  GOP; exact native and FFmpeg 9.1 cross-read in qualification-only
  MOV carrier with verified sample offsets and sync indexes.
  Eight sequences, 96 displayed frames, 27 rejects.
  No native MOV demux/mux, other bit-depth or palette claim.
- AVC Main CABAC B2 multi-GOP E, fixed seven-frame GOP x2/x3,
  25fps, 16..128 16-aligned I420, global signed PTS/DTS and local
  SPS/PPS/POC resets. Five clips, 84 frames (12 IDR/24 P/48 B),
  854,784 reconstruction bytes exact versus FFmpeg9.1; all 12
  GOP independently decoded standalone; peak14/RMS1.973, 25 rejects.
  No generic AVC conformance.
- PNG structural parser: incremental bounded noninterlaced 8/16-bit
  gray/RGB/RGBA IHDR, CRC-checked consecutive nonempty IDAT, optional
  pre-IDAT pHYs, IEND; 24 groups across six split sizes (144
  scenarios, packet hashes/length cross-compared), 54 rejects.
  No inflate, APNG or general ancillary-chunk acceptance claim.

No dependency lock or patch changes. FFmpeg only an external test
oracle. Qualification-only transport and synthetic fixtures do not
assert runtime container support, patent clearance or whole-process
memory quota. Core and previously qualified MP4-clip slice unchanged.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: debug and release each 634/634 Rust tests,
340/340 checker invocations, 7,027 grouped scenarios + 11,536
separately counted expected rejections = 18,563/18,563 each.
Five new checkers, 193 positive scenarios and 215 expected rejects.
Frozen manifest 7,863 paths SHA256
`f8b4b612283689ae39deeaea406ea8fae94961d41e049087d8258eac11c7d5a1`.
Lock unchanged `a4d5b960eab28777341c4e92ecd889c6bc66b527c1fefac0ed01d5e46f1fecf4`.
Debug candidate `aa541c073cb8d21e44b454aa797c1c9e29065d23546ab9d6609c19492a1c3434`;
release candidate `760ccdca950dae2ea84a013c88c7a7194feccb9aab1a67add6acb6eb81bd4737`.
Independent separate debug verifier
`9eb7b3d48ad6d33286d8f42b0f83fa2486ab7bdfc2969d47bb581d9edc172c35`:
634/634 tests, 39 checker invocations (5 new +34 regressions),
800 positive scenarios +1,307 expected rejects, exact manifest pre/post,
three byte-identical catalogs. Provenance: 125 pinned registry packages,
10 pristine upstreams/local patches, 235 declared non-product exclusions.
No outstanding scoped findings.

397 registered codec profiles /292 unique native directions, of which
291 map to observed FFmpeg registrations (+1), 26 parser (+1), 34 BSF.
PSX E remains native-only extension. Full R03 OPEN, full release checker
BLOCKED, zero gates verified, no release authorization.
[Evidence](evidence/R03_LINUX_WAVE59/).
