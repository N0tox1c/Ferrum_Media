# R03 Wave34: GSM libgsm profile, PSX ADPCM and expanded temporal decode

Bounded native Rust implementation, independent FFmpeg 9.1 oracle and
explicit named libgsm-reference profile. No full R03, API/ABI,
all-platform or release acceptance claim.

- GSM FR native decoder under explicit named `libgsm-compatible`
  profile: 8kHz mono raw 33-byte frames, 160 samples/frame, stateful
  transactional history, caller timestamps, bounded input. Same pinned
  oxideav-gsm0.0.10 used for Wave33 encode; no vendor or runtime
  dependency change. Diagnostic mapping is FFmpeg's `libgsm` decoder
  direction, **not FFmpeg's internal `gsm` decoder parity**. See actual
  divergence below; no silent selection or normative standard claim.
- Native PlayStation ADPCM mono raw elementary blocks: 16-byte aligned
  packet, 28 samples/block, all five filter coefficients/13 shifts,
  exact FFmpeg-compatible integer prediction/unclipped history and
  clipped S16 output, flag0 only. Rates 1–192k admitted (checked
  8/22.05/44.1/48k); no loop flags, multichannel, VAG container claim.
- H.261 persistent I/P encoder: QCIF/CIF, fixed QP3, closed GOP8,
  30000/1001 fps, zero-motion inter residual and decoded reconstructed
  reference, picture freeze-release indicator for I refresh. No
  motion search or arbitrary H.261 inter profile.
- HEVC Main and Main10 B-pyramid decode: actual reference and
  nonreference B, closed GOP with decoding order 0,3,2,1…, DTS lead2,
  max31, 25Hz and 32–128 aligned16, POC/PTS/order/list checks, no WPP,
  tiles, weighted/long-term refs or arbitrary lists. Separate named
  profiles, old single B paths preserved.
- AV1 Main10 hierarchical GOP8 decode: actual hidden references and
  show-existing, explicit profile, same strict TU preflight and
  temporal order/geometry/clock checks, wrong bit-depth rejected in
  both directions, 8bit path preserved. Native produced Wave33 10-bit
  hierarchical bitstream independently decoded by FFmpeg9.1/libdav1d.
- VP9 Profile2 temporal10 decode: fixed YUV420p10LE limited BT601,
  independently generated two-pass libvpx 10-bit temporal clips,
  actual ALTREF and show-existing, exact frame boundaries/refs, named
  separate profile, old 8-bit path retained.
- GSM elementary parser: 33-byte fixed raw FR frame, magic validated,
  aligned initial packet, known 8kHz/160-sample clock, position/carry
  checks, no invalid partial frame accepted.
- JPEGAPP BSF: bounded baseline single-scan JPEG, inserts exactly
  one validated APP1–APP15 sidecar record immediately after SOI;
  FFmpeg9.1 byte placement and decode equivalence. Multiple records
  explicitly rejected (oracle processes only first); no recommpression.

No dependency additions or changes. G.726 candidate oxideav-adpcm0.0.7
not admitted: longer independent seeded synthetic tests revealed
numerical mismatch even where short 2/4-bit probes passed. No claim
of global allocator quota, whole-graph memory safety or patent clearance.

## Explicit GSM interoperability distinction

New six-group qualification compares native PCM against live pinned
libgsm (`48b02117a3edb6834a2063e1f17fb1e50ac8354e1a9c309b20303ef47294c2aa`).
All 126 frames /20,160 samples exact to libgsm. Internal FFmpeg9.1 GSM
four groups exact, full-scale noise differs 606/4960 samples and
randomized fields 2685/3360 (peak 65528 in each).
Independent frozen-candidate replay additionally confirmed all seven
100-frame signals (112,000 samples) exact to libgsm. Five of seven
matched internal FFmpeg; full noise seeds 9381/9382 differ 3,011/5,659
samples (first discrepancies 32760→−32768 and −32768→32760). Both
internal FFmpeg divergence rows preserved, not reclassified PASS.
The named provider is alternate libgsm-compatible arithmetic, not
strict internal FFmpeg decoder behavior or certification. Evidence:
`independent-gsm-variance-frozen.json` and `independent-gsm-frozen.py`.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE; R03 remains OPEN. Both final offline builds
(Rust 1.85.1 x86_64 Linux): 492/492 Rust tests, 203/203 checker
invocations, 2,484 grouped scenarios + 1,236 separate rejection checks =
3,720 per profile. No failures in tested scope. New 82 groups +106
rejects (GSM parser and JPEGAPP `reject` JSON lists counted).
- GSM D: 6 live libgsm exact groups, 126 frames/20,160 samples, 7 rejects;
  internal FFmpeg discrepancy documented above.
- PSX D: 12 exact reference VAG-wrapped fixture groups, 780 elementary
  blocks/21,840 samples, 9 rejects; no VAG container provider.
- H261 I/P E: 3 sequences, 48 frames (40 P), 5 exact closed GOP restarts,
  source peak46/RMS2.0375 worst tested, 7 rejects. No MPEG4-identical
  quality claim.
- HEVC pyramidal D: 6 vectors /84 frames, 52 B including 26 reference B,
  exact reference planes and display timestamps in both 8/10bit,
  48 rejects incl cross-depth.
- AV1 Main10 hierarchical D: 5 clips /71 shown, 25 hidden/ref,
  25 show-existing, 1,234,944 bytes exact; 7 restarts and 10 rejects.
- VP9 Profile2 temporal D: 3 independent 10bit clips, 88 shown,
  31 hidden and 26 show-existing, 3,391,488 decoded bytes exact; 10 rejects.
- GSM parser: 5 original streams/105 frames, 35 chunking groups,
  exact FFprobe boundaries/sample clock, 6 rejects.
- JPEGAPP: 12 insertion/decode comparisons, exact wire and RGB decode,
  9 rejects; only one record supported.

Frozen 7,568 source paths SHA-256
`eb75ffff8efaec34981bd0d617d306a64dfd3bdb6053ac12313e44eba199fa8b`.
Lock unchanged `fd39584675b6a4c68416abbef2950b0fe162fce326cf7d32e1cc68294b18c2a9`.
Debug `ebe036390704fbe1adec0d9b8baad1a4a672e9e760e723d3e2fe86b6073f9ae5`;
release `614ec12dffdda2ca0996decdea65a2ad3cadade4a4efd429457cc579922b9673`.
Independent separate debug verifier
`4d8d1e1cd997fde45de024fe05fb820c62f0ba1f48c6e336f4f395c2c11d1964`:
492/492 tests, 17 oracle invocations (202 grouped +239 rejects),
exact 7,568 source hashes before/after, unchanged lock/provenance and
three exact catalogs. Independent alternate GSM replay and divergence
receipt retained. No outstanding scoped findings. [Evidence](evidence/R03_LINUX_WAVE34/).

241 registered codec profiles /208 distinct mapped directions (+2);
21 parsers (+1), 22 BSF (+1). H261/HEVC/AV1/VP9 extend existing
directions. Diagnostic mapping is not full upstream parity.
Full release checker BLOCKED, zero verified gates, release not authorized.
