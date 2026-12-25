# R03 Wave66: VC-2 HQ lossless encode, Gremlin DPCM, AAC surround expansion, HEVC gray/4448, GIF parser

Bounded native Rust implementation, independently checked with FFmpeg 9.1.
No full R03, API/ABI, all-platform or release acceptance claim.

- VC-2 HQ registered native encoder `native.dirac.encode` using the
  previously admitted oxideav-dirac. Reversible Haar0 depth2 qindex0,
  default quant matrix, independent sequence/aux/HQ frame/EOS, 25fps.
  8-bit 420/422/444 and 10-bit 420/422 up to1280x720, 24 source-bit-exact
  independent FFmpeg9.1 crossreads and native D, parser64 framing exact,
  including full-code extremes and 1280x720 noise. 61 rejects. No LD,
  inter, fragments, other rate control or broad encoder parity.
- Gremlin DPCM native stereo decoder at 22050/44100Hz, independently
  characterized all 256 transfer values, two persistent wrapping i16
  predictors, strict packet bounds/reset/backpressure. 12 groups /36
  differently partitioned reference sequences exact PCM, 20 rejects;
  forced packet oracle only, no native GDV demux, mono or encoder.
- AAC-LC no-PNS surround D expanded 3.0, 5.0(back), 5.1(back) to
  32/44.1kHz and added 4.0, 7.1 at 32/44.1/48kHz. Exact ASC config12
  canonical FL FR FC LFE BL BR SL SR and ordered elements, config7
  and PCE excluded, no-PNS constraint retained. 36 positive groups,
  96 rejects, min lane SNR129.9687dB, peak4.4145e-7 vs oracle.
  Prior 9 groups/27 rejects retain identical metrics. No surround E.
- Six registered HEVC RExt gray10/gray12/4448 encode/decode profiles,
  limited-range single-IDR profile4, 16..128 16-aligned, transform
  QP12 CTB16 E, independent single-IDR D, no PCM/inter/tiles/WPP.
  30 groups (15 native encode crossread +15 independently produced
  x265 decode), 29 rejects, 455,168 exact reconstructed bytes.
  Native max error/RMS 10-bit14/3.652, 12-bit61/14.822, 8-bit4/0.981;
  existing normalized 6 peak/1.5 RMS 8-bit-equivalent gate maintained.
  Explicit full-range gray negative retained; 42210 E remains excluded.
- GIF87a/89a still/animated structural parser `native.parser.gif`,
  single logical screen, global/local palettes, GCE, initial Netscape
  loop, bounded image rectangles and LZW subblock framing. 72 exact
  FFprobe9.1 gif_pipe packet cases and 48 rejects, 3 geometries × still
  and 3 animated disposal/transparency profiles. Exact packet hashes,
  first key, canvas dims, final trailer included. No entropy/compositing,
  comments/plain-text/other app variants, concatenated GIF or timing.

AAC same-version symphonia-codec-aac 0.5.5 local patch update, exact
pristine archive `4c263845aa86881416849c1729a54c7f55164f8b96111dba59de46849e73a790`,
immutable Wave65 strict diff `bc2fd647b04310fb6c4bdc51ec6759fcccbf3b14288d9547d6b0d070ac0d7d58`,
current strict diff `a1d9543cbe96c8abc68780e825f1e105c569c7e38d78ccedd10532a5f4b284db`.
Three cumulative pristine modified files; only mod.rs/common.rs change
since Wave65, cpe.rs unchanged. Machine receipt replays entire Wave65
strict diff against pristine and historical verifier, then verifies
current exact diff and unchanged lock. No dependency additions.
FFmpeg only external oracle/fixture tooling, not runtime. Core and prior
MP4 clip unchanged. No general whole-process memory quota, patent
clearance or runtime carrier/container support implied by external use.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: debug and release each 671/671 Rust tests,
375/375 checker invocations, 8,236 grouped scenarios + 14,323
separately counted expected rejections = 22,559/22,559 each.
Five new checker invocations: 174 positives and 254 rejects.
Frozen manifest 8,068 paths SHA256
`0a2dd93405da929b9aa338ffac8560aca1c7c6563ec6eb2f10f361b1f71139bc`.
Lock SHA256 `87e2be3ddcef371a6021423396cd5d9d651749b11c96a71fea7473086681cd92`.
Debug candidate `db934d4e149211f5f07846b9261f5e92401cf02ed38dd8119ab1d49076daff54`;
release candidate `c9fcd79728f57b103a7e6fb021935b8ae4c128ecd79f935fe16aaf61529afce2`.
Independent separate debug verifier
`ef5f992b3636da71ccf91dbe48d83a24097f7fd352edb33bd4dca789a5ec5b49`:
671/671 Rust tests, 83 checker invocations (5 new +78 regressions),
1,974 groups +4,068 rejects, manifest all exact pre/post, three
byte-identical catalogs. Provenance: 125 locked registry packages,
11 pristine upstream patch admissions and 236 declared non-product
exclusions. Independently exact prior/current AAC zero-fuzz patch
replay from pristine, unchanged lock; three actual prior PCM hashes
and 72 group packet/metric receipts exact, including all nine Wave65
surround cases. Dirac receipt and hashes retained, native linkage no
external multimedia libs. No outstanding scoped findings.

427 registered codec profiles /305 unique native directions, of which
302 map to observed FFmpeg registrations (+2), 32 parser (+1), 36 BSF.
PSX, CSCD and VBLE encoders native-only extensions. Full R03 OPEN;
full release checker BLOCKED, zero gates verified, no release authorization.
Diagnostic coverage not a complete upstream feature denominator.
[Evidence](evidence/R03_LINUX_WAVE66/).
