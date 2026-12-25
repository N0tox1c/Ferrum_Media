# R03 Wave63: DVD LPCM, MP3 fractional padding, compressed Fraps, VP8 ALTREF decode, AMR parser

Bounded native Rust implementation, independent FFmpeg 9.1 oracle.
No full R03, API/ABI, all-platform or release acceptance claim.

- DVD LPCM native D/E, 16/24-bit packed PCM at 48/96kHz mono/stereo,
  variable whole packet <=240 frames, strict canonical three-byte
  header, 24-bit mono packs 2 scalar samples high16 then low8 and
  stereo packs 4. 40 groups exact native encoded wire/decoded PCM
  cross-compared through qualification-only VOB transport, 116 rejects.
  No native VOB demux/mux, 20-bit or other layouts/flags.
- MP3 native 44.1kHz CBR128 E, same-version rusty_mp3 1.7.0 local
  padding correction, actual per-frame fractional accumulator before
  reservoir coding and exact header/extent/Info/trim handling.
  Eight positive scenarios, six rejects, min lane SNR25.9687dB
  (15dB minimum unchanged). Direct backend 56,543 sample mono/stereo:
  exact gapless count, 47 of 50 audio frames padded; serial, chunked
  and parallel API byte-equal (44.1k API falls back to causal serial
  encoding, not actual parallel computation). Prior 32/48k native
  bytes unchanged from pristine in direct comparison, both revised
  prior checkers independently PASS. No other MP3 rate/mode claim.
- Fraps compressed Huffman intra D, named native.fraps.huffman-intra.decode,
  versions2/4 YUVJ420 BT709 and3/5 BGR24, 4/8-byte header and
  nonuniform/zero-frequency trees, vertical prediction, exact bounded
  bit-word handling. 60 synthetic frames beyond prior raw v0/v1,
  364 rejects. Public format documentation and independent black-box
  oracle; no copied FFmpeg implementation, no repeat/palette/encoder.
- VP8 version0 real hidden ALTREF registered temporal D,
  fabric_vp8.vp8.altref-temporal.decode, strict ALTREF-only refresh.
  Fixed even I420 dimensions <=320x240, <=64 shown/32 hidden,
  hidden no timing or frame delivery, signed visible contiguous
  PTS at 25fps, key reset, no consecutive/dangling hidden.
  Seven groups (four independently produced libvpx two-pass and
  three native interop, including multi-key reset), 177 displayed +
  16 hidden packets; 6,692,640 decoded bytes exact; 63 rejects.
- AMR-NB 8kHz and AMR-WB 16kHz mono storage parser, all speech modes,
  valid SID/NO_DATA DTX, variable FT and exact 20ms PTS/DTS/duration
  under explicit anchor. 48 packet hash/byte/timing scenarios,
  60 rejects. Pinned local libopencore-amrnb/vo-amrwbenc fixture
  generators are external test-only, no native AMR entropy decode,
  RTP, Q0, lost-frame or gapless claims.

MP3 dependency local patch admission: pinned pristine 1.7.0 archive
`b1bb87dc727fcee22c4ff325b07a021b6892967095fbc950ce37649d406e0a04`
unchanged; Apache-2.0 and libm license preserved, only src/lib.rs
modified, strict diff SHA256
`6e75126d2cdecda4dcb002f173b0a10020b64fb7274f7abce56f2ce56163a91e`.
Independent exact zero-fuzz replay, copied code files byte-equal,
only two registry lock fields removed (source/checksum), same version.
Machine receipt wave63-mp3-patch.json and prior lock chain enforced.
No new dependency package. FFmpeg only external test oracle;
independent linkage check confirms no libav or external AMR runtime
libraries. Qualification-only transport and synthetic fixtures do not
assert runtime container support, patent clearance or whole-process
memory quota. Core and previously qualified MP4-clip slice unchanged.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: debug and release each 659/659 Rust tests,
360/360 checker invocations, 7,708 grouped scenarios + 13,043
separately counted expected rejections = 20,751/20,751 each.
Five new checkers, 163 positive scenarios and 609 expected rejects
(including separated MP3 named accepts/rejects).
Frozen manifest 7,972 paths SHA256
`e961f6f6f6e824d8b0e0c866f9d5ba432b570e3d3863be77356f785e918b1491`.
Lock SHA256 `4abec0ba398f06106817a901409988a8e84b81c0be2a6f6fd177634cae953c31`.
Debug candidate `020616d692b4687b58a5b4cf0befe72e9af45fdf376b0eead23aaf3f77f42202`;
release candidate `7c197a0222ff6559491923c3c4a0f7566738312227d84aa8372a9af0d54d80a1`.
Independent separate debug verifier
`abc04d33f8b1908c93503b6af92b0ba41c6a4c2cfab0c4ce35e934a34a75329c`:
659/659 tests, 66 checker invocations (5 new +61 regressions),
1,427 positive scenarios +2,783 expected rejects, exact manifest pre/post,
three byte-identical catalogs. Provenance: 124 pinned registry packages,
11 pristine upstreams/local patches, 235 declared non-product exclusions.
No outstanding scoped findings.

411 registered codec profiles /300 unique native directions, of which
298 map to observed FFmpeg registrations (+2), 30 parser (+1), 34 BSF.
PSX and CSCD E are native-only extensions. Full R03 OPEN, full release
checker BLOCKED, zero gates verified, no release authorization.
[Evidence](evidence/R03_LINUX_WAVE63/).
