# R03 Wave44: FFVHuff, FFV1 42010/44416, WavPack32 surround, XAS, subtitles

Bounded native Rust implementation, independent FFmpeg 9.1 oracle.
No full R03, API/ABI, all-platform or release acceptance claim.

- Native FFVHuff D/E actual distinct upstream registrations: progressive
  8-bit left YUV420P/YUV422P interleaved v2 and YUV444P planar v3, explicit
  per-format header (00 0c 20 00 /00 10 20 00 /00 70 21 01), immutable
  complete max16-bit length tables, even 2..512 x 2..288. No gradient,
  median, interlace, high-depth, contexts or default tables. 27 bidirectional
  comparisons, 27 wire-byte-exact native packets vs FFmpeg9.1 with same
  tables; 1,572,480 raw bytes exact per direction, three custom fixed8
  table E crossread groups (3,744 bytes exact), 30 rejects. No additional
  dependency; reuses own HuffYUV length table and bit helpers.
- FFV1 v3 restricted YUV420p10LE and full-domain YUV444p16LE D/E four
  additional named profiles, fixed25fps independent keyframe range-default
  single-slice CRC, canonical supplied encoder config, 42010 ≤1,048,576
  pixels, 44416 ≤524,288 pixels, <=4MiB packet. 42010 ten groups, 322,552
  bytes exact, 52 rejects; 44416 ten groups, 643,944 bytes exact, 47 rejects
  (full unsigned domain includes 0/65535/32768/32767). Source == native
  D(native E) == FFmpeg9.1 D(native E) == native D(independent FFmpeg E).
  Config hashes 42010 `cd6ec1e594fb18e059eddff4943fd5b98875e789ba7d752e48506d8e7c693d44`,
  44416 `6ea68d1ce7e4a595318228b1d131d0620561371df451f2b8aba67453488033ca`.
- WavPack full S32LE canonical surround D/E: 3.0/quad/5.0(back)/5.1(back),
  44.1/48kHz, raw int32 lane reduction + existing identity decorrelation term,
  canonical member flags/mask, existing <=32768 frames/2MiB. 56 groups
  (993 frames, seven synthetic patterns), 250,236 scalar samples exact per
  direction and native roundtrip, ffprobe confirms 32 bits and named layout.
  542 rejects including 62 member extension CRC, noninitial index, last CRC,
  mask. Existing catalog row extended. Prior mono/stereo 32-bit checker
  unsupported channel test changed 3→7 because 3-channel now supported;
  earlier 16/24-bit surround and mono/stereo 32-bit regression retained.
- Native ADPCM EA XAS D: mono/stereo S16LE 8/16/22.05/32/44.1/48kHz,
  76B per channel/128 samples, four individually anchored 32-sample groups
  (two signed 12-bit-aligned initial values +15 MSB-first residual bytes),
  four verified filters x16 shifts combined rounding clipped predictor.
  Max4096B packet, 64KiB fixture. 108 groups (36 rate/channel/pattern combos
  x3 groupings; 16 distinct wire sequences), 331,776 scalar samples/2,592
  channel blocks exact with independent forced FFmpeg9.1 decoder synthetic
  raw reference carrier ≤2432 bytes per packet; 60 rejects. No container/E.
- Native SubViewer1, VPlayer and Spruce STL elementary D: plain UTF8 pipe
  to LF, SubViewer1 explicit clock 1/1 and single trailing NUL, VPlayer/STL
  clock 1/100; strict reject styles/markup/control/slash/blanklines/unknown
  duration. 21 positive groups, 35 rejects, exact FFmpeg9.1 decode to raw
  SRT payload plus reference packet hashes and framecrc final timing/checksum.
  VPlayer next cue supplies positive duration; unknown final cue ignored
  in fixture. No file demux or E.

No dependency additions or lock change. Existing codec_ffv1 0.1.0 strict
patch extends prior wrappers for separate 4:2:0 10-bit and 4:4:4 16-bit
configured decode; prior Wave41/43 receipts immutable. Exact independent
pristine replay of 34 files; updated diff SHA
`851ce1225221ce9d70c8a1fa78739e843d0911f07609b7150581d5497250bfc6`,
patched decoder SHA `cda2f96565b75a9b00be92fc3f90fda0b1dac1391829ad6331cb99dfa60a261d`.
See `drafts/r03/dependency-provenance/wave44-ffv1-patch.json`.
Generated unified-diff context spaces preserved; product source diff check clean.
FFmpeg only an external test oracle; test transport and synthetic fixtures do
not imply runtime container support. No patent clearance or whole-process
memory-quota claim. Previously qualified MP4-clip slice preserved unmodified.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: both debug and release 538/538 Rust tests,
262/262 checker invocations, 3,964 grouped scenarios + 3,452 separate
rejections = 7,416/7,416 each. Six new invocations added 235 groups
and 766 rejects. All raw statuses retained. Frozen manifest 7,723 paths
SHA256 `9867047badaf1eb9cfa2913528b4553b54493eec6c44cb860f1e85ec8d1386d5`.
Lock unchanged `a4d5b960eab28777341c4e92ecd889c6bc66b527c1fefac0ed01d5e46f1fecf4`;
125 pinned registry packages, 10 pristine upstreams/local patches.
Debug `30c24d58b9451091d18c6e2bea2ce0886278c9ad277a5a01c4962a5e45ee5d7f`;
release `0eaefb31f80e97f727598f1a18aef2e8fbd0d011c19dccee10b4ebd75fc12bb9`.
Independent separate debug verifier
`66431ad643237ef1a9de0465113ec479a57f2209eea907687df7b90de4c0818f`:
538/538 tests, 34 oracle invocations, 1,179 positive groups +1,761 rejects,
manifest matched pre/post, final FFV1 patch exact pristine replay, three
catalogs byte-identical across independently compiled binaries. All six
new checkers and 28 prior regressions (including modified prior WavPack32
check) passed. No outstanding scoped findings.

315 registered codec profiles /251 native directions, of which 250
map to observed FFmpeg registrations (+6); 25 parser and 24 BSF
registrations unchanged. PSX E remains native-only extension. Full R03
OPEN; full release checker BLOCKED, zero gates verified, no release authorization.
[Evidence](evidence/R03_LINUX_WAVE44/).
