# R03 Wave50: HEVC hierarchical B encode, UtVideo multislice/RGB, ALAC wide, Zork ADPCM, PGS color

Bounded native Rust implementation, independent FFmpeg 9.1 oracle.
No full R03, API/ABI, all-platform or release acceptance claim.

- Native HEVC Main hierarchical closed mini-GOP4 E: pinned PyramidEncoder,
  actual future-reference B pictures reordered 0,4,2,1,3; exact PTS/DTS
  start t0-2, one initial IDR, 3 B and one P per interval, complete
  5..29-frame sequence, progressive YUV420p8 Main, 16..128 dimensions
  multiples16, QP12+layer, fixed25fps, reset. Four groups, 32 frames
  (4 IDR,7 P anchors,21 B), 21 used-by-current future-ref flags independently
  checked in FFmpeg9.1 trace_headers, reorder depth2 verified via packet
  positions and decoded frames, 167,808 raw bytes, peak4/RMS0.602206,
  8 rejects. Actual CU bidirectional selection separately checked in
  Rust. One added existing-direction profile; no full HEVC conformance.
- Native UtVideo left-yuv-rgb-multislice8-progressive D/E: YUV420/422/
  444P8 2..4 slices and RGB24/RGBA8 1..4 slices, even 2..512x2..288,
  fixed25fps, exact extradata & progressive left prediction. RGB
  differential G/B-G/R-G/A planes, slice reset, shared per-plane adaptive
  Huffman, cumulative bounded offsets. 135 dual groups, 9,774,432 exact
  raw bytes per direction, 86 wire equal, 65 rejects, total coded bytes
  native3,921,328/reference3,921,344. 8-slice not admitted (external
  peer decode failure). Two new registered profiles, existing directions.
- ALAC canonical 7.1(wide) 8ch: distinct FrontLeftOfCenter and
  FrontRightOfCenter speakers added to fm-core, not aliased to side
  channels (one explicit no-alias remap test). Apple element order
  FC/SCE0,FLC+FRC/CPE0,FL+FR/CPE1,BL+BR/CPE2,LFE/SCE1 independently
  proven. 16 D/E groups PCM16/24, 410,528 scalar samples exact per
  direction (28 packets); 16 PCM32 D shifted CPE authored/external
  groups, 15,040 exact (16 packets); 38 rejects, FFprobe confirms
  7.1(wide) both directions. Existing ALAC registration expanded;
  prior four ALAC checkers pass. Additive enum API change in draft,
  no ABI compatibility assertion. Core/root workspace regression and
  R02 requalification below.
- Native Zork ADPCM D: independently derived sign+7-bit weighted
  individually truncated delta, existing IMA step table, magnitude>>4
  adaptation [-1,-1,-1,1,4,7,10,12], per-lane persistent predictor/index,
  interleaved mono/stereo S16LE 8/16/22.05/32/44.1/48kHz; packet<=4096B,
  fixture<=64KiB, strict contiguous clock/identity/duration/annotations/
  quota/reset. 60 groups, 102 reference packets, 209,088 scalar samples
  exact across three packetizations (627,264 comparisons), 48 rejects.
  No container or encoder.
- Native PGS named color decode profile: limited-range YCbCr BT.601 for
  canvas <=720x576 or BT.709 >=1280x720, standard rounded 10-bit fixed
  point, arbitrary alpha preserved including transparent RGB, ambiguous
  dimensions rejected. Four groups SD64x48/720x480 and HD1280x720/
  1920x1080, seeded 1,000 palette pixels, four clear events; FFmpeg9.1
  sub2video RGBA canvas/framecrc timing byte-exact, ten rejects. Prior
  grayscale default profile retains separate strict bounds and checker.
  Existing pgssub direction, one new registered profile; no general
  fragment/cache/SUP demux or renderer claim.

No dependency lock or patch changes. 125 pinned registry packages, 10
pristine upstreams/local patches and 235 declared non-product exclusions
checked. FFmpeg only an external test oracle; test transport and synthetic
fixtures do not assert runtime container support, patent clearance or
whole-process memory quota.

## Shared-core and R02 regression

Two additive core speaker labels and a specific permutation test.
Root workspace 238/238 Rust tests in debug and release; R02 draft
63/63 tests in both. The MP4 clip draft source is unchanged. Actual
rebuilt rffmpeg and rffprobe run prior WAV CLI 43 checks and MP4 clip
synthetic crossread qualification (5 positives, 8 expected rejects)
in both profiles. Explicitly limited to the previously qualified Linux
clips, no generalized MP4 or drop-in ABI claim.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: debug and release each 574/574 Rust R03 tests,
295/295 checker invocations, 5,739 grouped scenarios + 8,946
expected rejections = 14,685/14,685 each. Five new checker invocations,
235 groups and 169 rejects. All raw statuses retained. Frozen manifest
7,785 paths SHA256
`f8f621b80fc31aa61b1bd46236c4acaad8b9e8d81b05d9d846a1f5081051aae7`.
Lock unchanged
`a4d5b960eab28777341c4e92ecd889c6bc66b527c1fefac0ed01d5e46f1fecf4`.
Debug candidate
`b842d5af8250af383cfef26ce57783fd1389bfa8983272e1f3d10df7695a7af4`;
release candidate
`9bdbcbc67a48f393523d7e350892139508fafbeec132a461b0382dcef7f239f0`.
Independent separate debug verifier
`d1d14987bee5c06b42fe0310d314e5e32e59b1530c53fdde20411a5c4908995a`:
574/574 Rust R03 tests, 40 selected checker invocations (5 new +35
regressions), 2,122 groups +4,643 expected rejects, independent core
238/238, R02 63/63, WAV43 and MP4 5+8 external checks all PASS.
Exact manifest pre/post, three catalogs byte-identical across independent
and final binaries, provenance and unchanged FFV1 strict-patch pristine
replay (34 files) verified. No outstanding scoped findings. Transient
pre-freeze concurrent build error is not final status.

356 registered codec profiles /266 native directions, of which 265
map to observed FFmpeg registrations (+1), 25 parser, 28 BSF
registrations. PSX E remains native-only extension. Full R03 OPEN;
full release checker BLOCKED, zero gates verified, no release authorization.
[Evidence](evidence/R03_LINUX_WAVE50/).
