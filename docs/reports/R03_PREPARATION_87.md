# R03 Wave87: VIMA, TSCC1, low-delay HEVC, lower-bitrate DTS, HEVC trace and AVS3 framing

Bounded native Rust implementation, using external FFmpeg 9.1 for qualification only.
No full R03, API/ABI, all-platform or release acceptance claim.

- Native LucasArts VIMA variable-width ADPCM decoder, mono/stereo S16LE,
  8/11.025/16/22.05/32/44.1/48kHz. Adaptive 4–7 bit widths derived
  from independent documented wire facts and exhaustive black-box
  probes, direct IMA shift prediction (no copied lookup table), ordinary
  and extended Wave marker, 12..4096 samples. 102 groups/23 strict
  rejects,4,314 actual external packets and178,083 scalar PCM samples
  exact,6,381 signed keyframe escapes. All89 initial indices and each
  first code plus adaptive continuation tested. No SANM demux or encoder.
- Native TechSmith TSCC1 decoder and independent native encoder,
  named BGR24/BGRX32 wire profiles, canonical BGR24, lossless one-member
  zlib and temporal RLE with run/literal, real skip and EOP-only static
  delta, stable key refresh every8 and complete initialization, 1..1920×
  1..1080 at1..60fps/32 pictures. 72 groups/448 strict rejects,
  514 exact frames (30 foreign hand-authored D +42 native E cross-read)
  including both Full-HD60fps wire cases. Additional uncounted 1×1 at1fps
  32-picture bound exact. Native-only E, no FFmpeg upstream E parity;
  no palette/RGB555, alpha, damaged-packet-as-empty concealment, TSCC2 or
  container I/O. Strict additive `inflate_bounded` shares unchanged
  header/Adler/trailing checks and bounds; prior exact-length path and
  old zlib/PNG regression maintained. Separate external signed-source
  FFmpeg9.1 TSCC reference (no product/runtime FFmpeg or zlib dependency):
  ffmpeg SHA256 `8e4160cf7ccd5492037eb554a9df0b56b12cf0b207c5745c21774a9f3f1015b3`,
  ffprobe `ab4ebec8e706545223dcd99e4e88d0dc434e564fd1165450c6aee80028641d26`.
  Official tarball and detached signature pinned; source unchanged and
  configure profile/license/signature receipts retained in `tscc-reference/`.
- Two native HEVC Main/Main10 weighted P-only low-delay streaming D
  providers, YUV420P8/P10LE, exact PTL1/2 no range extensions; one to
  three active reference frames, zero reorder and exact POC/PTS=DTS;
  immediate output per accepted AU, NeedOutput returns packet ownership.
  8 groups/116 rejects,152 exact frames including144P,130 actual weighted
  multireference P and578,251 Main10 lower-bit P samples. Actual x265
  synthetic streams, independent FFmpeg9.1 decoded planes/PTS exact;
  prior RExt lowdelay/pyramid GOP4/GOP8 regression preserved.
- DTS Core 77 exact named lower-bitrate configurations (512/640kbps
  mono/stereo; 768/1024kbps 3.0/quad/5.0/5.1 at admitted clock subsets),
  311 native source E/D quality groups +61 real matching foreign DCA
  wires =372 groups,890 rejects. Worst fullband noise41.12279713dB,
  impulse33.07138327dB, LFE26.33305483dB; crossread peak2573 S32,
  lane relative4.79204e-5. Sixteen foreign3.0 DCA conversions reject,
  23 attempted source-quality failures explicitly excluded without
  weakening prior gates. Strict fixed profile frame extent, legacy
  default bitrates unchanged; no arbitrary rates or DTS extensions.
- Existing `trace_headers` BSF extends to bounded HEVC Annex-B,
  Main/Main10 with B0/B2 across four geometry/rate configurations,
  selected PTL/reorder/geometry/depth, stable VPS/SPS/PPS, full bounded
  no-extension VPS/PPS, AUD/slice prefix through POC; further syntax
  opaque. 16 groups/17 rejects,192 exact packets and9,104 reference
  fields vs FFmpeg9.1. No complete entropy or logging parity claim.
- Native AVS3 elementary start-code envelope parser: fixed in-epoch
  sequence bytes, I/PB boundaries, one or more opaque slices and optional
  user/extension/EOS. 576 groups/48 rejects,2,496 exact packet
  extent/position/key/hash comparisons against FFprobe on authored
  streams. No geometry, entropy or decoded picture validity claim.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: debug and release each 808/808 Rust tests,
496/496 checker invocations, 18,229 grouped scenarios +29,414 separately
counted expected rejections = 47,643/47,643 each.
Six new invocations: 1,146 positive groups and 1,542 rejects.
Frozen manifest 8,382 paths SHA256
`fa6a1dfde2eb21fd906be569b6520f657986cc7d2541e10a6a0ea0bf5b9fcec6`.
Lock SHA256 `10cf83e675593dede24762daa7538e1ba8461efbc04b28377f57292de123cdd9`.
Debug candidate `f302239abec236590e653314432438fe66e5700cd463e184977d2e32ab7202dd`;
release candidate `6b9a84118297644d7424b6f6667d6ccf06a100d85ab8f494ec5d6f6c47ce8994`.
Independent separate debug verifier `98106367fc660b734962e4615f9c59625f047458d1f5f24ed2e310862d062308`:
808/808 Rust tests, 204 checker invocations (6 new +198 regression),
11,967 groups +19,159 rejects; exact manifest pre/post and three
byte-identical catalogs. Exact new supplemental signed-source TSCC oracle
hashes independently verified and all old zlib/PNG paths maintained.
Provenance 124 locked registry packages, 14 pristine upstream patch
admissions and 236 declared non-product exclusions; no dependency/version/
vendor or patch changes. Historical lock and pristine receipts retained.
Exact 79-path qualified Windows MP4 source manifest verified unchanged.
No scoped findings.

533 registered codec profiles/354 unique native directions, of which
349 map to observed FFmpeg registrations (+2), 51 parser (+1), 48 BSF.
PSX, CSCD, VBLE, QOA and TSCC native-only encoders. Full R03 OPEN;
full release checker BLOCKED, zero gates verified, no release authorization.
Diagnostic coverage is not a complete upstream feature denominator.
[Evidence](evidence/R03_LINUX_WAVE87/).
