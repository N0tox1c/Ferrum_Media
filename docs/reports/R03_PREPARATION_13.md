# R03 Wave13: HEVC/AV1/VP8 I/P decode, MPEG intra decode, PCM wire formats and image profiles

Base: GitHub main bdb9355795c3ac7eb68734afb76f0c06e35aa5be219e57ded112b6f3e5027bc6.
Requirements CODEC-01–08; isolated development workspace, not a released product.

## Actual implementation and boundaries

| Provider / operation | Implemented narrow scope |
|---|---|
| rusty_h265 HEVC sequence decode | Main, 8-bit YUV420p limited, 25fps, macroblock-aligned 16–320 × 16–240, <=32 pictures per epoch, one initial IDR then low-delay single-active-reference P pictures, bounded short-term DPB, delayed output drained at finish, no reorder, in-stream IDR or general HEVC conformance. |
| fabric_av1 AV1 sequence decode | Main 8-bit YUV420p limited, 25fps, even 16–320 × 16–240, <=32 pictures per epoch, shown low-delay I/P, single operating point, untimed header or exact 25fps fixed timing, equal interval, no decoder model, initial delay, unsupported color/grain/rescale/reorder. |
| fabric_vp8 VP8 sequence decode | Version0 shown I/P, 8-bit YUV420p BT.601 limited, 16–320 × 16–240 including odd sizes, 25fps, <=32 pictures per epoch, no hidden pictures, geometry change or reorder. RFC reference zero-fill entropy behavior is not strict entropy validation. |
| MPEG-1/2 intra decode | Native independent I-only elementary sequence, one slice per macroblock row, YUV420p8 16–256 MB-aligned, 25Hz square pixel, default/custom matrix and bounded table-zero EOB/escape plus five short VLCs, MPEG2 Main main/high. Independent IDCT reference tested; no P/B or full VLC conformance. |
| PCM wire formats | S24BE, S32BE, F32BE, F64BE, U16LE/BE, U24LE/BE and U32LE/BE, both encode/decode. Packed typed canonical signed/float little-endian lanes, byte reversal and unsigned sign-bit transform, no new internal sample layout or resampling. |
| PAM | P7 MAXVAL255, single image Gray8/RGB24/RGBA8 straight alpha, exact header/raster, both native encode/decode. No other tuple types or bit depths. |
| Existing image/AVC provider profile extensions | H264 Main/High CABAC independent IDR YUV420p8 aligned/bounded right-bottom crop; grayscale progressive JPEG SOF2 8-bit Huffman DCT via jpeg-decoder (<=16384 pixels, no restart/arithmetic/EXIF/ICC); simple one-chunk lossy WebP VP8 YUV420p8 limited BT.601, not extended/alpha/animated. Same existing registrations. |
| E-AC-3 framing | Byte-preserving independent substream0 bsid16 full-rate 48/44.1/32k, 1/2/3/6 coded blocks, exact clock/offset and epoch continuity, no dependent stream/CRC/entropy/transport parsing. Real FFmpeg six-block fixtures; header-only tests cover other block counts. |

117 distinct mapped codec directions (93+24: 20 PCM, two PAM, two MPEG decode), 125 registered profiles (98+24+three persistent sequence profiles). Existing JPEG/WebP/AVC provider capabilities broadened without double-counting registration. Ten partial parser/BSF source rows: E-AC-3 extends ff_ac3_parser, not a new source row. No frozen denominator or wrapper/API parity. Native code and exact independent Rust crates, no C/FFmpeg runtime.

## Actual Linux qualification

Rust 1.85.1 x86_64 GNU locked/offline. 110 registry entries (+2, all 108 prior unchanged), eight pristine upstream directory sources for local patches unchanged, two new source archives and 62 original files verified, six old non-product exclusions unchanged. Lock SHA 84888183ca7c9b7348f73c849f941ac19d53828fceea5d23834cf9ccb2e78c69. Fabric VP8 and jpeg-decoder exact notices preserved, optional Rayon disabled. See dependency-provenance/WAVE13_CODECS.md. No broad patent/security clearance or complete scratch-allocation accounting.

**Debug and release each: 288/288 Rust tests, zero ignored/fails. 494/494 scenario checks** (427 groups + 67 separately enumerated rejections, 393 prior + 82 new positive groups + 19 separate rejections). Additionally 63 nested negative checks within the new groups (JPEG30/WebP18/VP815), not counted twice. All 92 build/test/checker exit receipts zero. 125 actual catalog rows, 117 distinct name/direction pairs. Final manifest 6,150 paths SHA256 24cdfb5a6b9a3d919888e3225e027e32290f8af98c13a1e771842686e881b01b; all verified.

- HEVC: three independent x265 clips, 44 I/P pictures (3,773,952 components) exactly equal pinned FFmpeg9.1; 16 explicit negative scenarios. Scope includes one-picture latency and final drain.
- AV1: four independent libaom and four Ferrum rav1e sequences, 48 pictures (38 P, 10 I), 1,155,336 exact bytes against FFmpeg9.1/libdav1d. Fixed timed header support was added after independent testing caught rejection of valid Wave09 rav1e input.
- VP8: five real libvpx sequences, 85 frames, 72 inter, 4,538,649 exact sample components vs independent reference. 15 nested negative checks; no general entropy corruption guarantee.
- MPEG: 10 I-picture decode groups with genuine AC content, odd coefficient values and native Wave12 encoders; max error 1 against reference. Six independent additional orientation fixtures, 29,184 components with max error 1, not counted in 494.
- PCM: 20 mono/stereo groups, each bidirectional independent encode/decode comparison (2,752 sample lanes per direction), including extreme integer values and opaque float NaN/signed-zero bit patterns.
- PAM: 12 bidirectional per-format/geometry reference checks, 5,184 exact component comparisons.
- H264 CABAC: six actual x264 Main/High IDR fixtures, 54,636 exact components, including bounded crop.
- JPEG SOF2: six libjpeg progressive grayscale files, 14,792 compared pixels, max absolute 1, total absolute 467; 30 nested reject checks. Limits max2 and MAE≤1; no color progressive claim.
- Lossy WebP: six libwebp simple VP8 files, 31,563 exact component bytes vs FFmpeg9.1, 18 nested rejections.
- EAC3: six real FFmpeg9.1 generated streams, 60 packets, 92,160 sample ticks, 89,982 payload bytes; eight chunk sizes, three explicit rejections. Compare exact decoded reference nb_samples and packet position; 44.1k sample count is not inferred from rounded demuxer duration. Header-only tests cover other block sizes.

Exact candidate SHA256:
- Debug: 99ffe4324d554c10add6050f88bf496eb9a658ae2fa0279901de5d6eecd7a279
- Release: 0bec02f5c1e5199f26ff96cef291cebbefd2fbbce8111f634a8cbef74ac7f

Independent reviewer rebuilt candidate de6c20208fc98c8d2b3e5140ca3b5d622adf3dc3783c6bad0210826b7c424561; 288/288 tests, ten new checkers, 82 positive groups and 82 negative invocations (19 separate +63 nested), six extra MPEG comparisons, final 6,150 source paths and original two archives verified. No open scoped blocker after corrections. Raw receipts in evidence/R03_LINUX_WAVE13. Reference base FFmpeg9.1 and separate AV1/dav1d/PNG profiles unchanged; system FFmpeg7.1.6 and image fixture libraries used only for generation. No fresh GitHub CI/Windows/macOS/iOS/Android claims.

## Gate conclusion

PASS_BOUNDED_LINUX_SCOPE. Full R03 OPEN independently of R00–R02. Remaining examples: broader inter/reordered AVC/HEVC/AV1/VP8/VP9 profiles, VP8 and HEVC encode, MPEG inter and wider VLC, MPEG4, HuffYUV, pro codecs, numerous mandatory audio/subtitle and parser/BSF entries, normative/FATE corpus, full metadata/timing and cross-platform acceptance. Full release checker BLOCKED, verified_gates=0, release_authorized=false. No release or tag.
