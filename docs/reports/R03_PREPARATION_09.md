# R03 Wave09: AVC Baseline, mono Opus CELT, WebP VP8L and AV1 I/P sequence encoding

Base: GitHub main ee8d48a742cf7858a3251ef152ddf096f6b5bf0e3f6252bbd5c1b62309f6eb70.
Development-only isolated workspace. No full R03, release or ABI claim.

## Actual implementation

| Native provider | Scope | Operation |
|---|---|---|
| rusty_h264.h264.encode | Independent Annex-B constrained Baseline IDR AU, CAVLC, SPS/PPS, even 8-bit YUV420p geometry 16–640 × 16–480, fixed QP18, unspecified color, no VUI/time signal or hidden inter prediction | Encode |
| rusty_h264.h264.decode | Constrained Baseline 8-bit YUV420p complete aligned independent IDR AU, CAVLC, 16–640 × 16–480 macroblock-aligned no crop, no inter/reorder; reject unsupported explicit VUI signal/color, chroma-location, overscan, HRD, non-square SAR | Decode |
| Opus via opus-rs | Fullband mono CELT code 0, 48 kHz, single 2.5/5/10/20 ms packet, persistent overlap, explicit duration, F32LE and checked known timestamp continuity | Decode |
| image-webp VP8L | Simple one-chunk lossless still RGB24/RGBA8, 2,097,152-pixel limit, exact RIFF bounds and alpha preservation, conservative 64 Huffman-group cap | Encode + decode |
| rav1e.av1.sequence.encode | Additional profile of the already mapped AV1 direction: actual Main low-delay I/P sequence, 25fps fixed, limited-range even 16–320 × 16–240 YUV420p8; 1–32 frames/epoch, ordered PTS=DTS, one context, complete drain/reset | Encode profile extension |

No FFmpeg runtime dependency or external C codec backend. H264 inter/reordered frames, AVC full profile including crop on decode, Opus stereo/SILK/hybrid/multi-packet/PLC/gapless/encode, lossy/extended/animated WebP, or unbounded/VFR/reordered AV1 and AV1 decode are not claimed. Source provenance does not guarantee codec patents or exhaustive security. Author-written modules forbid unsafe; dependencies can contain unsafe. Codec scratch is not wholly charged to core MemoryBudget: only narrow explicit geometry/count/extent and output quota bounds are claimed.

77 distinct mapped codec directions (72 + 5), 78 registered codec profiles including the second AV1 encoder profile, and eight partial parser/BSF rows; see R03_WAVE09_DIAGNOSTIC_COVERAGE.json. Wrapper names used in observed static source inventory are only algorithm mappings, not wrapper/API/CLI parity. No frozen denominator.

## Dependency and profile

Exact rusty_h264 0.17.4 facade/common/encoder/decoder, no_std + libm-only H264 feature set; no std ambient configuration/diagnostic access, asm, global allocator, or C implementation. Exact BSD-2-Clause source-revision license retained. opus-rs 0.1.42 upstream BSD-3-Clause plus six reviewed local MSRV edits, no FFI. image-webp 0.2.4 upstream MIT/Apache-2.0 plus a separately documented conservative 64 Huffman-group cap. Exact pristine files and patches retained; no blanket relicense.

95 locked registry records, 13 new official crate archives, all 740 original regular members accounted for; previous 84 registry lock entries unchanged, original six non-product exclusions remain. Exact lock SHA f69caee7dcbe8e8ff551a83933a660d8ba330f6207ad664d8938a11e93f1c86d. Independent archive replay and locked offline graph check passed with Rust 1.85.1. See drafts/r03/dependency-provenance/WAVE09_CODECS.md.

## Actual Linux qualification

Rust 1.85.1 x86_64 GNU, locked and offline. Full source manifest 5,114 files SHA256 f4a6ecbe07a25f690a4b6b7209a62d467edb7e12c35b3a85d79474c97ea9bd75; all file hashes verified. Exact debug and release each **217/217 Rust tests, zero ignored/fails. 208/208 scenario checks** (164 historical groups re-run + 41 new grouped cases + 3 separately logged Opus fail-closed cases).

- H264 decoder: 4 independent x264-generated constrained Baseline frames, all 24,960 pixel component bytes match pinned FFmpeg9.1 native decoder.
- H264 encoder: 11 cases including five genuine independent decode comparisons (491,286 samples; maximum tested per-plane peak 5/255, RMS ≤1.088), three independently coded AUs concatenated and decoded in reference (69,120 samples) and own 64×64 encode→decode matching exact 6,144 reconstructed bytes from FFmpeg9.1. Four rejected profile/extent cases emit no output.
- WebP: 10 lossless still cases bidirectionally with independent pinned FFmpeg9.1 decoder and exact libwebp/Pillow reference fixtures; 480,242 component bytes per direction exact (including hidden RGB under zero alpha).
- Opus: 8 real CELT mono tone/gated-noise packet sequences, 80,400 F32 scalar samples; worst SNR 126.4488 dB, max absolute error 5.662441e-7 (acceptance 90 dB, 1e-4). Three explicit rejection cases. **Stereo is intentionally excluded** because intermediate independent comparison found 29.747 dB/0.160529 at 20ms and 33.069 dB/0.111054 at 10ms; these are failures under the selected threshold. Diagnostic raw evidence is not qualification.
- AV1 sequence: 4 actual 9.1/libdav1d external decodes and 4 explicit rejection cases. 54 pictures including 46 genuine inter frames; 589,188 sample values, tested max peak 16/255, RMS 1.488169 (acceptance 50/8). Debug/release fixture packet and decoded results identical. Not an absolute quality/conformance guarantee.

Reference binary hashes unchanged: base FFmpeg 9.1 for H264/WebP/Opus and prior rows, Wave08 separate dav1d 1.5.1 profile for AV1, PNG-specific profile unchanged. System FFmpeg 7.1.6 and Pillow/libwebp are fixture generators only. No fresh GitHub CI claim.

Exact candidate executable SHA256:
debug d80fd980fa290a2c05063de3d70289e431176eb07a223e77f0609a4f91a51eaf
release 0d477d758018c3b2b8e7242dc60a562e0f876da1252d83c934445ed404f103e3

Independent reviewer independently rebuilt exact final graph and passed 217/217 tests; all five new checker scripts passed 41 groups and three explicit Opus rejections on its separately built candidate. No open scoped P0/P1/P2. Raw independent logs and source hashes in evidence/R03_LINUX_WAVE09.

New checker scripts: check_h264_decode09.py, check_h264_encode09.py, check_opus09.py, check_webp09.py, check_av1_sequence09.py. Re-run all old Wave01–08 groups with their reference pins; Opus rejected list is an additional separate count. See evidence/R03_LINUX_WAVE09. Run cargo from drafts/r03 so its .cargo/config.toml resolves offline vendored dependencies.

## Gate conclusion

Full R03 OPEN independently of prior gates. Missing AVC inter/reorder and other profile support, AV1 decode and general video encoding, HEVC, VP8/VP9, actual MPEG2 decode/encode, AC3/EAC3, Opus remaining modes and encoding, AAC/MP3 encode and many other mandatory operations; broader FATE/conformance corpus and Windows/macOS/iOS/Android execution unqualified. Full release checker BLOCKED, verified_gates 0, release_authorized false.
