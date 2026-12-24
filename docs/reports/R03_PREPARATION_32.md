# R03 Wave32: FLAC interoperability, H.261/JPEG2000, B/temporal decoding

Bounded native Rust implementation, FFmpeg 9.1 used only as oracle.
No claim of full R03, API/ABI, all-platform or release acceptance.

## FLAC correction

Wave31 found that FFmpeg 9.1 emits frames where partition size equals
predictor order and its own decoder handles them; existing Ferrum decoder
rejected them. **Correction to the Wave31 note:** RFC 9639 §9.2.7
(https://www.rfc-editor.org/rfc/rfc9639.html#section-9.2.7) actually
requires partition size strictly greater than predictor order. These
particular frames are reference-compatible but not strictly conforming.
The decoder now supports a narrow interoperability exception: exact
equality with a nonzero evenly dividing partition size, still consuming
its first Rice/escape parameter and reading zero residual values for
that partition. Smaller-than-order, zero or non-divisible partitions,
invalid CRC and truncation remain rejected. No blanket standards claim.
Original reported 24-bit mono frame SHA e5977ebfa9d566006c6abfe51aa768136e31636c9498e49134baeab7f980e6ff
reproduced; independent checker confirmed 36 actual equality subframes
in 24/32-bit mono/stereo and reference losslessness. Wave31 report
corrected transparently in this commit. No padding or silent samples.

## New codec and parsing scope

- H.261 first native D/E: QCIF/CIF 176×144/352×288 independent complete
  intra 8-bit I420 pictures, fixed q3 encode, strict full GOB and all
  macroblock addresses, no inter/Annex D or extra picture. External
  FFmpeg-generated native intra decode independently compared.
- JPEG2000 first native D/E: raw bare J2K RGB24, 16–128 dimensions,
  single tile/part/layer, LRCP, reversible 5/3 no MCT, bounded marker
  grammar, size, component, decomposition and codeblock preflight,
  no JP2 boxed input, lossy 9/7, multi-tile or other color profiles.
- HEVC Main B-frame decode: explicit named `b-reorder` profile,
  aligned16 32–128, one closed GOP odd count3–31, initial IDR_N_LP,
  single non-reference B between anchors, actual POC-PTS/DTS check,
  display-order output, complete-pair drain, no weighted prediction,
  B-pyramid, arbitrary GOP, long refs, WPP, tiles or other layers.
- MPEG-4 Part2 ASP I/P/B decode: explicit named advanced-simple-ipb,
  25fps, decoded display order and delayed anchor, up to 2 B between
  anchors, exact VOP time and caller PTS/DTS, complete drain, repeated
  I and second rollover verified; no QPEL, arbitrary packed VOP or
  unsupported tools. Actual independent FFmpeg9.1-generated streams.
- VP9 Profile0 temporal superframe decoder: explicit `altref-temporal`
  profile, 8bit fixed I420 limited BT601 (bitstream code1), max320×240
  even, 32 displayed TUs and cap512KiB, exact superframe index and
  reference-slot validation, hidden ALTREF and show-existing support,
  one shown final picture, closed restart, caller TU-level timing.
  Independent two-pass libvpx synthetic clips generated only for oracle.
- ProRes parser and metadata BSF: version0 progressive 422 alpha-free
  up to 1920×1080 with framing header/picture/slice extents checked and
  fixed geometry per epoch, arbitrary chunk boundary, byte offsets,
  no invented timing. Color primaries/transfer/matrix header byte rewrite
  only; preserves packet timing and payload beyond those fields, no pixel
  conversion, raw container demux or expanded codec profile claim.

Two exact MIT Rust1.80 historical source admissions (H2610.0.7 and
JPEG20000.0.17), 49/34 original text members verified, zero omissions,
previous graph unchanged. VP6 candidate not admitted due provenance
concern noted separately. No global memory safety/allocator quota or
patent clearance claim. [Dependency evidence](../../drafts/r03/dependency-provenance/WAVE32_CODECS.md).

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE; R03 remains OPEN. Both final offline builds
(Rust 1.85.1 x86_64 Linux): 474/474 Rust tests, 188/188 checker
invocations, 2,288 grouped scenarios + 1,029 separate rejection checks =
3,317 per profile. No failures in tested scope. New 74 groups + 76
rejects; JPEG2000 four groups cover eight directions.
- FLAC correction: 13 groups, 130 packet decodes, 190,000 PCM values
  bit-exact (six forced equality + six strictly positive plus original
  repro), 16/24/32 mono/stereo, Rice4/Rice5; 18 rejects including CRC-valid
  per<order per profile. Unit tests cover zero residual Rice/escape
  parameter and reject zero-size partitions. [RFC caveat above.]
- H261: 12 comparative cases, 1,140,480 reconstruction bytes,
  native vs FFmpeg peak1/RMS0.174; source RMS≤0.551; 4 rejects.
- JPEG2000: four RGB geometries (16×16,33×21,64×48,127×65), eight
  bidirectional real lossless comparisons bit-exact, 7 rejected cases.
- HEVC B D: three external clips, 39 displayed frames incl 18 B,
  474,624 plane bytes bit-exact, 21 rejects.
- MPEG4 IPB D: six ASP streams, 88 displayed frames incl 46 B,
  2,774,016 I420 bytes, max delta2; 11 rejects.
- VP9 temporal D: three external ALTREF clips, 88 displayed frames,
  31 hidden and 26 show-existing, 1,695,744 bytes bit-exact; 9 rejects.
- ProRes BSF/parser: 33 groups (21 chunkings, 12 metadata combinations),
  9 authored source frames, 36 transformed frames/112,644 bytes exact,
  6 rejects.

Frozen 7,495 source paths SHA-256
`be53e3fb5c7877e5e6118dfbc65c131f20b6d17e4c9162e57a2acd21381f3542`.
Lock `fb9a70e02627857ad59c0c41d12b5f2abce3f91dca716d86eeef6071b369ad9c`.
Debug `27938b342db85daaa02338b8cae649592221cd772a3b6e3d332d89917311b309`;
release `e89fde21c624cf97edbc4cb90afc802040fa932d3e898729b7c2a7223001659d`.
Independent separate debug verifier
`cde2ada6d6efec753bc4c0ee13b5146c47e2f46acb21884670c609882259f009`:
474/474 tests, 36 oracle invocations (278 grouped + 350 rejects),
exact 7,495 source hashes before/after, two official archive admissions,
lock/provenance and three catalogs. Independent FLAC reproducer included.
No outstanding scoped findings. [Evidence](evidence/R03_LINUX_WAVE32/).

230 registered codec profiles / 205 distinct mapped directions (+4);
18 parsers (+1) and 21 BSFs (+1). New MPEG4/HEVC B and VP9 temporal
profiles extend existing directions. Diagnostic mapping is not full
upstream parity. Full release checker BLOCKED, zero verified gates,
release not authorized.
