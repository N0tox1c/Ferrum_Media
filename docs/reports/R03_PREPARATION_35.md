# R03 Wave35: CD-XA, H.261/HEVC/VP9 temporal decode, MJPEG framing

Bounded native Rust implementation, independent FFmpeg 9.1 oracle.
No full R03, API/ABI, all-platform or release acceptance claim.

- Native CD-XA ADPCM D: canonical 4-bit normal group payload, 18.9/37.8 kHz mono/stereo, 18×128-byte groups per 2304-byte packet, duplicated parameter checks, persistent clipped history and explicit sample clock. No CD-XA container provider; synthetic PSXSTR wrapping only for the external oracle.
- Native mono PSX ADPCM E extension: raw aligned 16-byte flag-zero blocks, fixed five predictors and 13 scales, bounded search with reconstructed history. Independent FFmpeg 9.1 cross-decode; no upstream `adpcm_psx` encoder registration, explicitly excluded from mapped FFmpeg directions. No loop/multichannel or VAG container claim.
- H.261 persistent I/P D: QCIF/CIF, explicit 30000/1001 fps, full GOB completeness for intra anchors, P picture motion compensation and filtered residuals via pinned safe Rust backend, and strict temporal reference checks. Independent system FFmpeg fixture generation, external verified FFmpeg9.1 reconstructed output; four closed GOP restarts. Not a generic H.261 implementation.
- HEVC Main/Main10 weighted multi-reference I/P D: separate explicit `multiref-ip` coding hint, 25Hz and 16–320×16–240, <=32 pictures, progressive 4:2:0 and up to three active short-term L0 references. Closed one-GOP admission, no B, long-term refs, arbitrary ref-list modification or midstream IDR renewal. Independently generated x265 weighted P fixtures, three actual active reference slots and 78 luma weighting flags confirmed with reference trace.
- VP9 temporal 4:2:2 10-bit, 4:2:0 12-bit and 4:4:4 12-bit decode: independent libvpx generated sequences, real hidden ALTREF and show-existing, explicit profile/chroma/depth/geometry/clock and sample cap, separate named profiles. 4:4:4 10-bit is unsupported in current pixel API despite backend probe.
- Native `mjpeg2jpeg` BSF: exact fixed AVI1 APP0 (16 bytes), baseline 8-bit three components single scan, absent DHT, normative JPEG Annex K standard Huffman tables. No optimized Huffman entropy, arbitrary AVI headers or field pairs. Wire comparison and decoded RGB parity against FFmpeg9.1.
- Native `mjpeg` elementary parser: fixed-shape baseline single-scan complete JPEG; validates DQT/DHT references and marker framing; no progressive, restarts, AVI1, entropy decode or invented timestamps.

No dependency additions or changes. Existing source admission receipts remain unchanged. No claim of global allocator quota, whole-graph memory safety or patent clearance.

## Final Linux qualification

Scope qualification uses frozen Rust 1.85.1 x86_64 Linux source plus
independent FFmpeg 9.1 oracle (7.1.6 only fixture generation). Expected
full release checker BLOCKED, zero verified gates: full R03 remains OPEN.

PASS_BOUNDED_LINUX_SCOPE: both debug and release 500/500 Rust tests, 212/212 checker invocations and 2,584 grouped scenarios + 1,369 separate rejections = 3,953/3,953 per profile.
Debug candidate `d6a94993ed25ec3d8b65de3ebda48bfcb54039943487588550a6f917ba035249`;
release candidate `34b9af2f03e18a3360d23b429546ab617e6cd3f939f230192e0725b7ef49cade`.

New actual release evidence: 100 grouped scenario checks + 133 rejected
cases across 9 checker invocations. Independent debug replay of all new
checkers and 13 prior regressions: 391 positive groups + 300 rejects.

- CD-XA: 12 groups /48 payloads /193,536 scalar samples exact, 8 rejects.
- PSX E extension: 24 groups /40,992 samples exact native-vs-reference
  decoded output, max reconstruction error 4095 and RMS1341.513 vs source,
  6 rejects; no reference encoder exists.
- H.261 I/P D: 4 groups /32 pictures (24 P), max oracle delta2; 4 exact
  closed-GOP restarts; 24 rejects.
- HEVC weighted multireference D: 6 groups /84 pictures exact, 3 active
  reference slots per vector, 78 luma weight flags; 48 rejects.
- VP9 temporal YUV422p10LE, YUV420p12LE and YUV444p12LE: 9 independent
  two-pass clips /264 shown pictures, 87 hidden and 72 show-existing,
  14,696,448 bytes exact, three closed GOP restarts and 30 rejects.
- MJPEG parser: 6 streams /30 frames, 36 chunking groups exact FFprobe
  boundary comparison, 9 rejects.
- MJPEG2JPEG: 9 byte-exact wire and RGB comparisons, 8 rejects.

Frozen 7,581 source paths SHA-256
`189fc4f088aba066f5d263666625dcecefbb735af616fe359e1546db438ee555`.
Lock unchanged `fd39584675b6a4c68416abbef2950b0fe162fce326cf7d32e1cc68294b18c2a9`.
Independent separate debug verifier
`438313dd15727ac17104b8dedc4b86cb9d3d504f705e0a1f9101f37874eccb61`:
500/500 Rust tests, 22 oracle invocations, exact 7,581 source hashes before
and after, unchanged lock/provenance, three catalogs byte-identical.
Initial pre-integration catalog test failures retained in the independent
prefreeze receipt; corrected integration verified on frozen source. No
outstanding scoped findings.

248 registered codec profiles /210 distinct native directions, of which
209 map to observed FFmpeg registrations (+1 XA decode); PSX E is a native
extension only. 22 parsers (+1), 23 BSF (+1). New H.261/HEVC/VP9 profiles
extend prior mapped directions. Diagnostic mapping is not full upstream
parity, nor a frozen denominator. [Evidence](evidence/R03_LINUX_WAVE35/).
