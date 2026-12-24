# R03 Wave33: GSM, multichannel FLAC, 10-bit temporal video and parsers

Bounded native Rust implementation, FFmpeg 9.1 used only as oracle.
No claim of full R03, API/ABI, all-platform or release acceptance.

- GSM Full Rate first native encode direction: S16LE 8kHz mono,
  exact 160 samples/frame -> raw 33-byte speech packet, persistent
  state, explicit caller PTS/epoch, bounded capacity and backpressure.
  Independent pinned libgsm re-encodes synthetic integer diagnostic
  inputs at test time; product does not link libgsm. GSM decode not
  admitted because preliminary native decode differed from FFmpeg.
- FLAC canonical multichannel encoder/decoder 3–8 channels,
  16/24/32-bit sample formats, exact defined channel order/layout,
  independent channel assignment and supported sample clocks. Frame
  only; existing 64KiB coded cap / 4096 samples retained, packets
  exceeding cap rejected, no parser or container expansion. Prior
  FLAC mono/stereo and Wave32 compatibility exception unchanged.
- H.263 Baseline I/P encoder: real GOP8 zero-motion-vector inter
  residual and reconstructed reference (not a motion search), three
  baseline geometries 128×96/176×144/352×288, explicit 25fps packet clock,
  bitstream temporal reference rounded onto 30000/1001 grid. Independent
  FFmpeg decode, GOP restart, bounded input. No general H263+ claim.
- HEVC Main10 B-frame decoder: distinct Main10 profile, shares verified
  closed GOP reorder state/DPB with Main 8-bit, validates profile/depth,
  actual POC/PTS/DTS and low bits. One non-reference B between anchors,
  no arbitrary GOP/long refs/weighted prediction. Main10 I/P encoding
  not claimed: pinned encoder's reconstructed references are 8-bit.
- AV1 Main 10-bit YUV420p10LE hierarchical GOP8 encode, explicit named
  profile, delayed hidden reference/show-existing output via native
  rav1e Context<u16>, same explicit timing, limited extent and TU cap.
  Existing 8-bit path retained. No Main10 hierarchical native decode
  claim; tested with pinned FFmpeg/libdav1d reference decode.
- H.261 octet-aligned QCIF/CIF elementary parser: full ordered GOBs,
  fixed shape, PSC-delimited packets with arbitrary chunk boundary,
  no macroblock validation, entropy decode, key or timing inference.
- JPEG2000 raw Part1 parser: fixed SIZ, gray/RGB 8-bit single tile/part,
  exact declared Psot extent and marker framing, no JP2 container or
  entropy decode. This is structural framing (not codec profile parity).

One exact MIT/Rust1.80 historical source admission (oxideav-gsm0.0.10),
53 original archive members independently verified: 43 vendor, 2 extras,
8 non-product binary test media excluded with exact path/hash/length.
Previous dependency rows unchanged. No global memory safety, allocator
quota or patent clearance claim. [Dependency evidence](../../drafts/r03/dependency-provenance/WAVE33_CODECS.md).

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE; R03 remains OPEN. Both final offline builds
(Rust 1.85.1 x86_64 Linux): 483/483 Rust tests, 195/195 checker
invocations, 2,402 grouped scenarios + 1,130 separate rejection checks =
3,532 per profile. No failures in tested scope. New 114 groups +101
rejects (the two parser checkers use JSON key `reject`, counted as the
same explicit rejection list).
- GSM E: 5 signals, 105 frames /16,800 samples /3,465 encoded bytes
  exact vs pinned live libgsm; independent FFmpeg cross-decode PCM
  golden hash/extent exact. 5 rejects. No native GSM decode claim.
- FLAC surround: 54 bidirectional cases, 41,526 sample frames,
  216 reference packets, bit-exact lossless reconstruction; 36 rejects.
- H263 I/P E: 3 sequences, 48 frames incl 40 P, 5 independent GOP
  restarts exact vs continuous oracle, native vs FFmpeg max delta2,
  source peak23/RMS1.367; 7 rejects.
- HEVC Main10 B D: 3 externally authored streams, 39 displayed frames
  incl 18 B, exact display timestamps and 949,248 raw bytes bit-exact;
  27 rejects including cross-depth.
- AV1 hierarchical10 E: 5 clips, 71 shown, 25 hidden and 25 show-existing,
  7 GOP restarts byte-identical to full reference suffix, 1,234,944 bytes;
  source peak66/RMS3.394 in 10-bit units; 6 rejects.
- H261 parser: 20 grouped chunkings, 24 distinct pictures/78,251 bytes
  exact vs FFprobe packet size/hash; 9 rejects.
- J2K parser: 24 grouped chunkings, 20 distinct images/60,963 bytes
  exact vs FFprobe packet size/hash; 11 rejects.

Frozen 7,554 source paths SHA-256
`9267f682326772fe29c99be99f00ec29b07476587dac950b4c4f94c5dad42931`.
Lock `fd39584675b6a4c68416abbef2950b0fe162fce326cf7d32e1cc68294b18c2a9`.
Debug `c0f519d2cf18ce43e306b343fcc16cdf27343a5a1aade49245f8d88e16c3fd53`;
release `9cc922e340aa334b0a936d485ac2751ce384b1c7729a91e530f29f6389104eeb`.
Independent separate debug verifier
`488faaf80c7d83a7d6b7c01afca6d11a236d7cb2ffe20433d10afe1884e142e8`:
483/483 tests, 22 oracle invocations (242 grouped + 220 rejects),
exact 7,554 source hashes before/after, archive byte replay, prior
lock graph and exact three catalogs. No outstanding scoped findings.
[Evidence](evidence/R03_LINUX_WAVE33/).

234 registered codec profiles / 206 distinct mapped directions (+1);
20 parsers (+2) and 21 BSFs (unchanged). H263/HEVC/AV1 and multichannel
FLAC extend existing codec directions. Diagnostic mapping is not full
upstream parity. Full release checker BLOCKED, zero verified gates,
release not authorized.
