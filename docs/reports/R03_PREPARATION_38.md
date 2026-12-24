# R03 Wave38: SWF/ADX ADPCM, ASS, Cinepak, AV1 Professional temporal

Bounded native Rust implementation, independent FFmpeg 9.1 oracle.
No full R03, API/ABI, all-platform or release acceptance claim.

- Native ADPCM SWF D/E, exactly 4-bit independent anchor groups of
  4096 samples/channel, interleaved S16 mono/stereo 11025/22050/44100Hz.
  18 groups, 110,592 scalar samples exact FFmpeg D vs native D and
  native E cross-read vs native D; max source RMS331.684, 30 rejects.
  Synthetic FLV test transport only, no FLV provider.
- Native ADPCM ADX D/E, Type3 v3 explicit `adx-v3-500hz` profile,
  18-byte blocks/32 samples, 8/16/22.05/32/44.1/48kHz mono/stereo.
  36 groups, 1,512 blocks/48,384 scalar samples, D exact FFmpeg and E
  independent decode exact vs native D; source peak17279/RMS3594.094
  worst synthetic signal, smooth RMS128.347; 36 rejects. No header,
  EOF, encryption or container implementation.
- Native ASS D/E: canonical UTF8 elementary event with default ASS v4+
  style header, preserved read order/TextFormat::Ass, zero layer and
  margins, no overrides or rendering. 6 groups, 16 rejects. FFmpeg9.1
  SRT→ASS MKV and ASS decode/reencode exact bytes; no arbitrary styles,
  SSA, or Plain→ASS rendering/stylesheet conversion.
- Cinepak native intra RGB24 D/E: independently admitted oxideav-cinepak
  0.0.3 optional framework disabled; 16–128 four-aligned dimensions,
  a single intra strip, full V1/V4 codebooks, strict indexed vector flags
  and extent, no inter/gray/container. 8 bidirectional comparisons, 98,304 raw RGB bytes in each direction
  exactly matching independent FFmpeg; 7 rejects, max source peak5
  and RMS2.537907. No full Cinepak conformance claim.
- AV1 Professional YUV422p10LE hierarchical E/D: 5 groups, 71 shown,
  25 hidden and 25 show-existing, 1,646,592 bytes native D exact
  FFmpeg9.1/libdav1d, seven exact closed GOP restarts, reconstruction
  peak76/RMS4.109187 worst vs source; 16 rejects. Named separate profiles,
  existing AV1 directions unchanged.

Cinepak exact MIT source admission: see `drafts/r03/dependency-provenance/`
`WAVE38_CODECS.md`, `wave38-vendor.json`, `wave38-official-index.json`.
No patent clearance or global memory-quota claim.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: both debug and release 507/507 Rust tests,
228/228 checker invocations, 2,875 grouped scenarios + 1,688 separate
rejections = 4,563/4,563 each. Five new invocations added 73 groups
and 105 rejects. Checkers executed in separate temporary directories
with bounded concurrency; all raw statuses retained. Frozen manifest
7,665 paths SHA256 `7375d3ba573d9f3aa29694c61e2cd34518bceddc856a191e71576da44a5f99b2`.
Lock `a4d5b960eab28777341c4e92ecd889c6bc66b527c1fefac0ed01d5e46f1fecf4`;
125 pinned registry packages, 10 pristine upstreams/local patches.
Cinepak archive 59 exact text members (57 vendor+2 registry extras), no
omissions; official index checksum and non-yanked status, MIT license,
no active optional framework dependency, no build scripts.
Debug `2b34d675ce6572752ae8ff06a1039d3a5648caac63b850bcfa5c6923cdc1e291`;
release `83a162bd423dfad6a60ed3a8d2702967cda51a06c2ddaa669ef0d46c97583eb1`.
Independent separate debug verifier
`94e87eed32321aa94e4a7cce76d568046ff392b631671d4120f36b69bf8ece84`:
507/507 tests, 25 oracle invocations, 364 positive groups +443 rejects,
manifest matched pre/post, new archive admission independently verified;
three catalogs byte-identical across independently compiled binaries.
All new checks and 20 prior regressions passed. No outstanding scoped
findings; transient pre-freeze builds observed dependency integration,
not classified as final qualification.

264 registered codec profiles /218 native directions, of which 217
map to observed FFmpeg registrations (+8); 23 parser and 24 BSF
registrations unchanged. PSX E remains native-only extension. Full R03
OPEN; full release checker BLOCKED, zero gates verified, no release authorization.
[Evidence](evidence/R03_LINUX_WAVE38/).
