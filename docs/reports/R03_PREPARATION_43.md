# R03 Wave43: HuffYUV, FFV1 v3 42210, WavPack S32, MAXIS XA, text subtitles

Bounded native Rust implementation, independent FFmpeg 9.1 oracle.
No full R03, API/ABI, all-platform or release acceptance claim.

- Native HuffYUV v2 left YUV422P8 progressive D/E, independently written
  from stream-supplied canonical lengths, explicit immutable extradata
  `[0,16,0x20,0]` prefix and complete max16-bit length tables. Even width
  2..512, height 1..288. 15 bidirectional comparisons, 559,104 raw bytes
  exact each direction, 15 native encoded packets wire-byte-exact to
  FFmpeg9.1 with the same stream tables. Additional custom complete fixed8
  tables crossread 1,088 bytes exact, no FFmpeg encoder parity for that
  custom table; nine rejects. No other predictors, FFVHuff, interlace,
  adaptive tables or v1 defaults. Candidate crate with uncertain proprietary
  v1 table provenance not admitted; no external dependency.
- FFV1 v3 configured YUV422p10LE D/E `v3-single-crc-42210`: fixed 25fps
  independent keyframes, range-default single-slice CRC, <=1,048,576 pixels,
  packet <=4MiB, caller canonical E extradata SHA
  `c479299e82b62ee343a637c5581538c55299c13a9c3cc03c7a5c87c054802e23`.
  Ten groups, 429,800 bytes (214,900 ten-bit scalar samples) exact source,
  native D(native E), FFmpeg D(native E), native D(independent FFmpeg E).
  52 rejects including >1023 input, profile mismatch, CRC, corrected-CRC
  nonzero status, malformed config/raw, extent and truncation. No broad
  FFV1 conformance claim; two new named profiles, existing directions.
- WavPack full S32LE mono/stereo D/E 44.1/48kHz, full i32 range, plain/
  INT32 redundancy and literal extension, existing <=32768 frames/2MiB
  limits. Standards-valid identity term1 delta0, zero weights/history
  added to native output to ensure independent decoder compatibility.
  28 groups (seven patterns x two rates x two layouts), 41,706 scalar
  samples exact each direction plus native roundtrip, 164 rejects including
  eight extension CRC failures. FFprobe verifies 32-bit descriptor.
  Existing WavPack catalog row expanded, no new registration.
- Native ADPCM EA MAXIS XA D: mono/stereo S16LE 8/16/22.05/32/44.1/48kHz,
  header byte/lane and coded bytes interleaved by channel group, high nibble
  first, four verified filters x16 shifts and combined Q6 rounding, clipped
  history. Reject filter>=4, malformed extents/metadata/identity/timestamps;
  max4096 bytes/packet, 64KiB fixture. 72 groups, 816 actual reference packets,
  6,494,940 scalar samples byte exact; 60 rejects. No container or encoder.
  G.726 candidate remains unadmitted because independent parity is unproven.
- Native SubViewer/MPL2/PJS elementary D plain UTF8, frame clock 1/1000 for
  SubViewer and 1/10 for MPL2/PJS; [br] or pipe to LF respectively, strict
  rejection of styles/italic/slashes/tags/quotes/physical newline. 21 groups
  (seven per codec) exact FFmpeg9.1 raw SRT decode text and packet hash,
  timebase and framecrc final timing/checksum; 33 rejects. No encode/file demux.

No dependency lock changes or additions. Existing codec_ffv1 0.1.0 strict
patch extends prior wrappers for separate 4:2:2 10-bit configured decode;
predecessor Wave41 receipt unchanged. Exact independent pristine replay
of 34 patched files; diff SHA
`a6ddc9af2633ba28841875e5559fb2c89b33947b96d3b452c327683d92e0c7ea`,
patched decoder SHA `c8366b9939b97a6a974320a003230673117d1dd1e4521bbdbaa8e4541c15195b`.
See `drafts/r03/dependency-provenance/wave43-ffv1-patch.json`.
Generated unified-diff context spaces preserved; product source diff check
clean. FFmpeg only an external test oracle; test transport and synthetic
fixtures do not imply runtime container support. No patent clearance or
whole-process memory-quota claim.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: both debug and release 534/534 Rust tests,
256/256 checker invocations, 3,729 grouped scenarios + 2,686 separate
rejections = 6,415/6,415 each. Five new invocations added 147 groups
and 318 rejects. All raw statuses retained. Frozen manifest 7,712 paths
SHA256 `be055e9c809947f4a68c72fc50b24911495464f17cd9f5c484abecac1bd222b9`.
Lock unchanged `a4d5b960eab28777341c4e92ecd889c6bc66b527c1fefac0ed01d5e46f1fecf4`;
125 pinned registry packages, 10 pristine upstreams/local patches.
Debug `b7ff29fcba7a46e36c4cf11a4c97fe8793d105e08c1fd742d44a8b5a558d9cb5`;
release `f044ba144f39245ab7e518a75861ec094289b3aa42a276d42fdd7d8221d66290`.
Independent separate debug verifier
`e5102a3fb2a22b9474680caa51fac700e784160e1fe6ac55a91ede950985cf8a`:
534/534 tests, 29 oracle invocations, 980 positive groups +1031 rejects,
manifest matched pre/post, final FFV1 patch exact pristine replay, three
catalogs byte-identical across independently compiled binaries. All five
new checkers and 24 prior regressions passed, including legacy FFV1 and
configured 420p8; no outstanding scoped findings. Transient pre-freeze
integration build race not final qualification.

305 registered codec profiles /245 native directions, of which 244
map to observed FFmpeg registrations (+6); 25 parser and 24 BSF
registrations unchanged. PSX E remains native-only extension. Full R03
OPEN; full release checker BLOCKED, zero gates verified, no release authorization.
[Evidence](evidence/R03_LINUX_WAVE43/).
