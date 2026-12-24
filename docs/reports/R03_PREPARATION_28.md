# R03 Wave28: DTS, Theora and inter profiles

Bounded native Rust implementation, FFmpeg 9.1 used only as oracle.
No full R03, API/ABI, all-platform or release acceptance claim.

- DTS Core raw BE, 48 kHz mono/stereo 768 kbit/s, 16 × 32 samples
  one 1024-byte normal frame per packet to S32LE. Exact anchored PTS,
  persistent filterbank decoder, trial-state commit after successful
  reconstruction. Unnormalized amplitude and error thresholds.
  No CRC/extension/LFE, DTS-HD or broader sample rates/bitrates.
- Theora 3.2.1 macroblock-aligned I420 at 25fps: intra-only encoder
  q63, independent external I/P packet decoder, explicit three-header
  extradata, registered codec SPI. No Ogg container implementation or
  general Theora parity. Pristine FrameEncoder intra entry takes &self
  with immutable config; no carried reference state. Epoch reset tested.
- HEVC Main persistent low-delay I/P encode, fixed clock 25fps,
  GOP8, QP12, 16–128 aligned16, one reconstructed reference and
  max 32 frames. No B, rate control/lookahead or open GOP.
- MPEG-4 Part2 persistent progressive I/P D, macroblock-aligned
  16–256 extent, one exact VOL configuration and 25fps, explicit
  caller clock, bounded packet/reference retention. No B/ASP,
  unsupported tools or VOL changes.
- PCM rechunk BSF mono/stereo PCM16LE, no padding, fixed output
  samples, anchored contiguous sample clock, charged carry and partial
  EOF tail, discontinuity/metadata rejection.

New exact historical MIT Rust codec packages DTS0.0.2 and Theora0.0.12.
Theora fixture_data.rs is test-only textual upstream packet/YUV material
under cfg(test); original archive notice retained, upstream corpus README
not packaged. No claim to rerun upstream tests. Independent source checks
verified official archive members and unchanged earlier lock graph.
26 DTS non-product binary fixtures excluded with exact hash manifest.
[Dependency evidence](../../drafts/r03/dependency-provenance/WAVE28_CODECS.md).

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE; R03 remains OPEN. Both final offline builds
(Rust 1.85.1 x86_64 Linux): 435/435 Rust tests, 163/163 checker
invocations, 2,063 grouped scenarios + 823 separate rejection checks =
2,886 per profile. No failures. New comparisons 118 groups + 53
separate rejection checks.
- DTS D: six groups of mono/stereo 16 × 512 samples, max S32 absolute
  error 1751 and relative RMS 2.6886e-5; no gain correction or alignment
  shift; five rejected inputs.
- Theora D/E: six differential comparisons including 30 reconstructed
  frames (10 external inter), 184,320 bytes exact native/reference,
  max source peak 10, RMS 1.217; seven rejected inputs.
- HEVC E: four clips 26 frames including 20 real P, 78,720 bytes,
  max source peak 4, RMS 0.623; four rejects.
- MPEG-4 D: six sequences, 48 pictures incl 36 P, 1,843,200 bytes
  reconstructed, max difference two levels; 31 rejected cases.
- PCM rechunk: 96 comparisons across rates/channel counts/sample
  counts/fragment lengths, exact reference framehash/clock;
  six invalid scenarios refused.

Frozen 6,937 source paths manifest SHA-256
`91a3bce47ff08762d12e7f94b617d041ee66b587622fd3b429e66aac1b1387ec`.
Lock SHA
`c77a19c14003843a41e8c72361719fa6ce168da28cb86ed49206f829a71c9c8e`.
Debug binary
`1911a10fa5248ff7a58161e49e11cb47ca26cabbceb5b10a0e236ddbbdd910da`;
release
`b991a9a24769720cc99a2fa22e82fb08827f921f89d2be73f294c9fbad107e2b`.

Independent separate debug verifier
`5c1e8eccbbf55ec489104e6052dc62e78c6afb2e6ee68470e20bf7ef37ea03e2`:
435/435 tests, 27 checker invocations (507 grouped + 279 separate),
exact 6,937 source hashes before/after, two official admissions,
old lock graph and all three catalogs verified. No outstanding
findings in bounded scope. [Evidence](evidence/R03_LINUX_WAVE28/).

211 registered codec profiles / 195 distinct mapped directions (+3);
13 parsers and 16 BSFs (+1). HEVC E and MPEG4 D inter paths extend
existing directions. Diagnostic mapping is not full upstream parity.
Full release checker BLOCKED, zero verified gates, release not authorized.
