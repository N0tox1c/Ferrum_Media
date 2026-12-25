# R03 Wave78: Sierra VMD audio, ATI VCR1, true weighted HEVC GOP8, DTS24k surround, VC1 parser

Bounded native Rust implementation, independently checked with FFmpeg 9.1.
No full R03, API/ABI, all-platform or release acceptance claim.

- Native Sierra VMD 16-bit DPCM `vmdaudio` D, normal type1
  independent blocks, mono/old stereo22.05/32/44.1/48kHz,
  all128 magnitudes/signs swept. 48 genuine synthetic VMD groups/
  152 demuxed reference packets/85,428 scalar PCM samples exact,
  14 rejects. No silence/multi-block packets/native VMD demux/E.
- Native ATI VCR1 D, input frame-local complete 16-entry delta
  table, 4-line groups and chroma, modulo256 luma, width multiple8,
  height multiple4, exact coded extent. 24 groups/144 rejects,
  exact external YUV410P8; extra uncounted 1920×1080 exact.
  Minimal append-only core `Grid::QuarterXY`/`PixelId::Yuv410p8`
  with ceil-divided chroma and odd-dimension unit coverage; rawvideo
  actual D/E roundtrip exact for every positive fixture (48
  subchecks within groups), format set 39→40. No native VCR1
  carrier/E.
- Two actual HEVC Main/Main10 weighted GOP8 single-midpoint
  B-pyramid D providers `rusty_h265.hevc.main-b-pyramid8-single-mid-weighted.decode`
  and `rusty_h265.hevc.main10-b-pyramid8-single-mid-weighted.decode`.
  Seven B per P interval, reference B4 and six leaves, x265
  foreign 9/17/25/33 frames, 1/2/3 configured refs, up to 3
  active. Eight groups/168 frames incl140 B,20 ref B; 126 actual
  weighted multi-ref B slices,34 P/460 B nonzero luma terms,
  6 P/48 B chroma,540,761 actual 10-bit B samples have nonzero
  low two bits. Exact independent FFmpeg9.1 I420/I42010LE+PTS;
  80 rejects. Earlier profiles preserved. No Main10 temporal E claim.
- DTS Core 24kHz quad(side)/5.0(side)1536kbps raw BE native D/E,
  actual foreign D also, ten groups/19 rejects. Noise min84.108/
  76.440dB, impulse min41.713/41.695dB; native independent
  S32 crossread peak1997/max per-lane relative4.49011e-5.
  24/48kHz 5.1 E and 48kHz5.0 E still excluded. Isolated
  exploratory LFE decimation history offset correction improved
  standalone 24kHz5.1 LFE SNR24.059→28.9106dB, 32kHz26.058→29.6247;
  48kHz LFE32.089 but fullband39.2109<40. This is NOT a
  qualified production change: offset patch and dependency admission
  remain unintegrated, no existing profile behavior altered by it.
- SMPTE VC1 Advanced Profile progressive elementary Annex-B parser,
  fixed coded geometry, sequence/closed entry point headers, one
  frame NAL per AU with optional final EOS, shallow I key vs
  P/B/skipped non-key, repeated sequence headers. 210 groups/51
  rejects exact FFprobe9.1 hashes/classifications; BI rejected
  (inconsistent reference synthetic classification), no fields/
  slices/display/HRD extensions, entropy decode, time inference
  or simple/main RCV. Synthetic opaque payload tests framing
  only; no VC1 decoder coverage.

No dependency or patch changes. FFmpeg only external oracle/fixture
tooling, not runtime. Core append-only YUV410P8; R02 source and
prior MP4 clip implementation unchanged. No general process memory
budget, patent clearance or native carrier support inferred.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: debug and release each 751/751 Rust tests,
445/445 checker invocations, 12,784 grouped scenarios +22,075 separately
counted expected rejections = 34,859/34,859 each.
Five new checker invocations: 300 positive groups and 308 rejects.
Frozen manifest 8,186 paths SHA256
`58eced5df51c71530508bd6aeb9d8a9b25effd197d19828d4284e3eadc12f3bd`.
Lock SHA256 `87e2be3ddcef371a6021423396cd5d9d651749b11c96a71fea7473086681cd92`.
Debug candidate `ea288eac25f016ef2e5e624d550655fdeb9b6213f9344ec3468401b5f83e4510`;
release candidate `ade563315221642d334349c379482473b2b817803d33839b97b69422afbd8698`.
Independent separate debug verifier
`4037761cfc4fb7bea1e3c42e4bf4af94f4d0f5433a130a783fd9b9b0659a1456`:
751/751 Rust tests, 153 checker invocations (5 new+148 regression),
6,522 groups+11,820 rejects; exact manifest pre/post and three
byte-identical catalogs. Provenance 125 locked registry packages,
11 pristine upstream patch admissions and 236 declared non-product
exclusions; lock/patch/vendor unchanged. No outstanding scoped findings.

Core append-only regression: workspace 238/238 tests, R02 63/63
Rust, WAV vertical 43/43, MP4 clip 5 positive +8 rejects each
in debug and release, all PASS. Independent debug separately
238/238,63/63,43/43,5+8, exact candidate
`1739ea9b4f363e2444bc8cdc9e5252e37af1039643775844e4be214bcce7ecb2`.
Prior MP4 clip source unchanged and bounded Linux path remains qualified.

467 registered codec profiles/331 unique native directions, of which
327 map to observed FFmpeg registrations (+2), 44 parser (+1), 42 BSF.
PSX, CSCD, VBLE and QOA native-only encoders. Full R03 OPEN;
full release checker BLOCKED, zero gates verified, no release authorization.
Diagnostic coverage is not a complete upstream feature denominator.
[Evidence](evidence/R03_LINUX_WAVE78/).
