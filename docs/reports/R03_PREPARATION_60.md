# R03 Wave60: WADY DPCM, Dolby side-surround decode, CamStudio CSCD, AVC B2 decode, AAC LATM parser

Bounded native Rust implementation, independent FFmpeg 9.1 oracle.
No full R03, API/ABI, all-platform or release acceptance claim.

- WADY DPCM decode, 22050/44100 Hz mono/stereo, persistent checked
  wide i32 predictor with saturation only at PCM output; absolute
  signed 7-bit and nonlinear delta symbols; exact raw packet reference
  transfer, overflow/underflow rollback, partition/reset lifecycle.
  24 groups/72 native partitions, 16 expected rejects.
  No WADY container or encoder claim.
- AC-3 and E-AC-3 48 kHz named 5.0(side)/5.1(side) decoder;
  explicit ordered speaker layout (FL, FR, FC, optional LFE, SL, SR),
  strict acmod/LFE, CRC and extent. Tested 384/640 kbps, 16 positive
  groups and 80 rejects, per-lane SNR 60.989–78.394 dB. Surround
  encoding remains unavailable.
- CamStudio CSCD LZO1X BGR24 independent keyframe D; bounded literal
  and overlapping match tokens, exact terminator, DWORD-aligned
  bottom-up rows. 20 independent positive cases up to 1920x1080,
  104 rejects, exact FFmpeg cross-read including M2/M3/M4, short-state
  and far matches. No delta/zlib/encoder/AVI demux claim.
- AVC Main/High CABAC B2 reorder D, named main-cabac-b2/high-cabac-b2,
  non-reference up to two B pictures between anchors. Progressive
  I420, 25 fps, <=32 pictures, closed IDR, single slice; cropped
  162x98 and maximum 320x240 verified. Eight groups/158 frames
  (86 B), 5,930,676 reconstructed bytes exact, display-order and
  signed packet timestamps checked, 72 rejects; no weighted refs,
  pyramid, FMO or generic AVC claim. Pinned external producer only.
- AAC LATM/LOAS parser: version0 single layer/stream/raw block AAC-LC
  fixed config mono/stereo, 6 sample rates 8–96 kHz, config repeat
  1/3, structural length and zero padding checks. 24 groups over
  six chunk split sizes (144 scenarios) with exact packet hashes,
  lengths and rate/channels vs pinned FFprobe, 78 rejects.
  No AAC entropy decode or timing claim.

No dependency lock or patch changes. FFmpeg only an external test
oracle. Qualification-only transport and synthetic fixtures do not
assert runtime container support, patent clearance or whole-process
memory quota. Core and previously qualified MP4-clip slice unchanged.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: debug and release each 643/643 Rust tests,
345/345 checker invocations, 7,239 grouped scenarios + 11,886
separately counted expected rejections = 19,125/19,125 each.
Five new checkers, 212 positive scenarios and 350 expected rejects.
Frozen manifest 7,872 paths SHA256
`1c64f5a09c657ed738adfd457dc3f55cba979f148dbc1214700f61c63dc3ae8e`.
Lock unchanged `a4d5b960eab28777341c4e92ecd889c6bc66b527c1fefac0ed01d5e46f1fecf4`.
Debug candidate `e82a03332007529518454b981ba4902eb0aace4c252704cf634868a3e327503d`;
release candidate `96435990de2db034d33670eee60495cd8e67dfe4969ef66dc448cdfc15b2f441`.
Independent separate debug verifier
`87426324393aeb4b2ad4cf2850b18bac38fff6a5bdc2f99de333e3cd3be08923`:
643/643 tests, 43 checker invocations (5 new +38 regressions),
909 positive scenarios +1,564 expected rejects, exact manifest pre/post,
three byte-identical catalogs. Provenance: 125 pinned registry packages,
10 pristine upstreams/local patches, 235 declared non-product exclusions.
No outstanding scoped findings.

400 registered codec profiles /294 unique native directions, of which
293 map to observed FFmpeg registrations (+2), 27 parser (+1), 34 BSF.
PSX E remains native-only extension. Full R03 OPEN, full release checker
BLOCKED, zero gates verified, no release authorization.
[Evidence](evidence/R03_LINUX_WAVE60/).
