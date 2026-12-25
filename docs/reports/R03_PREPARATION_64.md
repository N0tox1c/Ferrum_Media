# R03 Wave64: DVD LPCM20, exact Dolby 44.1k cadence, VBLE, HEVC RExt12, VC-2 parser

Bounded native Rust implementation, independently checked with FFmpeg 9.1.
No full R03, API/ABI, all-platform or release acceptance claim.

- DVD LPCM 20-bit D/E, mono/stereo 48/96kHz, S32LE high-aligned,
  interleaved high16 + low4 nibble packing in whole two-frame groups,
  strict zero low12 bits. 20 groups and 60 rejects; independently
  authored VOB packet transport decodes exact and emitted native
  packets cross-read exactly. FFmpeg encoder produces 24-bit even if
  configured for 20-bit: no FFmpeg 20-bit encoder parity asserted.
  Prior 16/24-bit 40 groups and 116 rejects preserved. No native VOB mux.
- AC3 mono and EAC3 mono/stereo at 44.1kHz CBR384 corrected to choose
  835 or 836 16-bit words (45/49 long) prior to allocation, frame sizing
  and AC3 CRC. 49/98-frame cycles exact cumulative bitrate, trim metadata,
  12 positives and 48 rejects, SNR 32.028–82.96 dB (25dB gate). Prior
  short rates checker remains 24 positives and 96 rejects, same quality
  threshold. 24 previous 32/48 groups' full transcripts byte-identical
  to rebuilt predecessor. No new direction, no wider surround encode claim.
- VBLE lossless YUV420p8 intra decoder and independent native encoder:
  bounded even geometries including 320x240/1920x12, widths 0..8,
  wrapped median predictor, exact unary lengths and signed folding.
  24 groups/48 exact crossreads and 125 rejects. Public format note
  and independent black-box inference. Encoder native-only, no equivalent
  upstream encoder registration, no temporal/container support claim.
- HEVC RExt 12-bit 420/444 two distinct registered native encoding
  providers. Transform intra single independent IDR QP12/CTB16, no PCM,
  geometry 16..128 aligned16, strict VPS/SPS/PPS/IDR validation and
  canonical sample bounds. Ten scenarios, 13 rejects, 292,608 exact
  native reconstruction vs FFmpeg decoded bytes; peak61/RMS15.242
  12-bit samples, equivalent 3.813/0.953 8-bit. 42210 explicitly
  unregistered due backend chroma quality failure; no inter or general
  RExt decoder qualification. Existing `libx265` mapping not incremented.
- VC-2 HQ Dirac structural parser, `native.parser.dirac`, fixed
  independent sequence + aux + HQ picture + EOS units, validated
  forward/backward offsets and picture numbers. 10 independent coded
  streams 420/422/444 8/10bit, 25 and 29.97fps; 60 positives, 48
  rejects, exact packet hashes/extents/key and original byte positions,
  intermediate EOS omitted as in FFmpeg parser. No entropy/inter/timing claim.

Same-version oxideav-ac3 0.0.11 patch update, unchanged lock and source
archive `efb5f931133bf47e30ed9d809ae1cc6b2c95f5643a73b39fc75fffc0329184be`.
Preserved Wave60 prior exact diff
`711ea1b30b7637ff4f49d071878e3740d4c38cf599f3e2dbadacf2c51874cf79`,
current strict diff `6c494da9f7d3bf1c98f9c38fafa640c67e51e4293357b5e85be85d370afc3452`.
Machine receipt binds exact two modified source files and prior lock;
no dependency additions. FFmpeg only external test use, not runtime.
Prior core and MP4 clip unchanged. No general memory quota, patent clearance,
or native carrier/container support implied by external oracle transport.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: debug and release each 663/663 Rust tests,
365/365 checker invocations, 7,834 grouped scenarios + 13,337
separately counted expected rejections = 21,171/21,171 each.
Five new checker invocations: 126 positives and 294 rejects.
Frozen manifest 7,982 paths SHA256
`3aadc21a72130a7d7bc3964f60cca61be47980d10ebb28beb25016b4f0d0dfc0`.
Lock SHA256 `4abec0ba398f06106817a901409988a8e84b81c0be2a6f6fd177634cae953c31`.
Debug candidate `64c01166db07060b69486e6f39dfda9d8fdffca78656f549d560af075269d235`;
release candidate `3874906665b8b18545c0379b39ae1ee1afdb726d70e9372ae4a1b8acd68a0c15`.
Independent separate debug verifier
`8f212c21fb65fbeb35dfffc236b8b2e85d93a7f28e80f20574ea8e99dfb66c2d`:
663/663 Rust tests, 71 checker invocations (5 new +66 regressions),
1,553 groups +3,077 rejects, all source hashes exact pre/post,
three byte-identical catalogs. Provenance: 124 locked registry packages,
11 pristine upstream patch admissions and 235 declared non-product
exclusions. Independently exact prior/current AC3 diff replay (zero fuzz),
unchanged lock; 20 E +8 D prior Dolby digests match immutable Wave63
receipts. MP3 patch replay remains exact. No outstanding scoped findings.

415 registered codec profiles /302 unique native directions, of which
299 map to observed FFmpeg registrations (+1), 31 parser (+1), 34 BSF.
PSX, CSCD and VBLE encoders are native-only extensions. Full R03 OPEN;
full release checker BLOCKED, zero gates verified, no release authorization.
The diagnostic coverage fields are synchronized to actual catalogs;
not a complete upstream feature denominator.
[Evidence](evidence/R03_LINUX_WAVE64/).
