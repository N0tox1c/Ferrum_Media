# R03 Wave11: AV1 decoder, H264 I/P sequence, VP8, FFV1, Opus encoding and VP9 superframes

Base: GitHub main 920daf664377ac8a12d89aa6860db0359a237379126c421ad3428e7b7a9b2889.
Requirements CODEC-01–08; isolated development workspace, not a released product.

## Actual implementation and boundaries

| Provider / operation | Implemented narrow scope |
|---|---|
| fabric_av1 AV1 decode | Main reduced still_picture, complete independently decodable low-overhead OBU packet, 8-bit YUV420p limited range, even 16–640 × 16–480, no inter, render rescale, explicit unsupported color or film grain. |
| rusty_h264 H264 sequence encode | Persistent constrained Baseline I/P encoder, one reference and closed GOP8, CAVLC, fixed QP18, MB-aligned 16–320 × 16–240, 1–32 frames/epoch, caller's contiguous 25 fps clock; no B/VFR, rate control/lookahead or VUI. |
| image-webp VP8 decode | Direct elementary VP8 shown keyframes (version0), 8-bit YUV420p BT.601 limited, bounded geometry and partition extent, including odd dimensions. Not a WebP wrapper, no inter decode. |
| codec_ffv1 FFV1 encode/decode | Lossless independent keyframes, legacy self-describing v0/v1 range-default coder, YUV420p8; encoder fixed v1. <=1,048,576 pixels and 4 MiB packet, no inter, multislice, CRC, RGB/alpha or container extradata. |
| opus-rs Opus encode | Fullband CELT code0 mono/stereo, 48 kHz F32LE exact 960-sample submissions, 192 kb/s/channel fixed CBR, explicit 120 leading and 840 trailing samples, one zero flush block. No stereo/SILK/hybrid decoder or container-mux claim. |
| VP9 superframe split BSF | Native atomic zero-copy slicing, 1–8 frames and 1–4-byte LE length index, matching markers and exact extent, ordinary packets passed through. Inherit DTS/duration/position/flags and shown PTS; remove PTS for invisible indexed pictures. No recomputed timings, bitstream entropy validation or opaque annotation duplication. |

87 distinct mapped codec directions (82+5), 89 registered profiles, nine partial parser/BSF source rows. H264 sequence is an additional profile of existing direction, not a new codec direction. VP9 splitter is one new partial BSF registration. Static wrapper observations such as libdav1d/libopus refer only to wire algorithm mappings and are not wrapper API/CLI compatibility. No frozen denominator.

The two new exact Rust engines are independently pinned packages, not an external C/FFmpeg runtime. Fabric AV1 MSRV adjustments and strict entropy-exit validation, FFV1 bounded legacy profile and numerical/EOF checks are exact documented patches, with original sources and license/patent notices preserved. Separate original AOM patent notice for Fabric decoder retained. See dependency-provenance/WAVE11_CODECS.md. Third-party source reuse disclosed; no broad provenance/security or patent clearance, global dependency scratch allocations not all charged to payload budget.

## Actual Linux qualification

Rust 1.85.1 x86_64 GNU locked/offline, unchanged 104 registry entries, seven pristine upstream directory sources for local patches, two new original archives (72 regular members), six old non-product exclusions. Lock SHA 5c20b8d21f990973f8b7fdf196085daaa3b51a4d30b29af1973c4afca31f2024. Offline and locked metadata/tree from empty Cargo home and full builds passed; independent archive replay passed.

**Debug and release each: 247/247 Rust tests, zero ignored/fails. 313/313 scenario checks** (299 grouped + 14 separate fail-closed cases; 257 historical + 56 added). All 60 build/test/checker exit receipts zero. 89 actual catalog rows, 87 distinct name/direction pairs. Final manifest 5,765 paths, SHA256 1bcde4a9ff90ac852bfa0d5bf36cd03ed78c146a1aad292892e86ac35a6c5ec2; all checked.

- AV1 decoder: four independent libaom-generated reduced-still pictures + three actual Ferrum rav1e stills; all 43,872 component bytes match pinned FFmpeg 9.1/libdav1d exactly.
- H264 sequence: four independently decoded real sequences, 64 pictures including 54 P and 10 IDR, 3,871,488 sample values. Maximum reconstruction peak 10/255 and plane RMS 1.281378. Static 32×32 ×12 scenario yielded ten true P slices where all four macroblocks skip, 9 coded bytes per P and 18,432 reconstructed bytes exact. Six invalid profile/extent scenarios rejected.
- VP8: ten independently libvpx-encoded fixtures at two quality settings and five geometries; all 161,276 component bytes match native FFmpeg9.1 decoder exactly.
- FFV1: ten v0/v1 range-coder groups with five source geometries, including odd dimensions. 161,276 exact component comparisons per direction (80,638 distinct source component bytes, repeated across versions); native encoder emits v1.
- Opus: six real mono/stereo tone, gated and noise groups, 86,400 audible scalar samples; explicit delay/tail verified through untrimmed and Ogg-trimmed FFmpeg decoding. Tonal/transient minimum SNR 38.7230 dB. Noise waveform SNR 7.548/7.681 dB is compared to same-profile libopus generator reference (7.543/7.678 dB); not a perceptual quality or bit-exact encoder claim. Native *mono* decoder cross-read min SNR 126.0197 dB, max absolute difference 4.321337e-7. Four explicit invalid input rejections. Stereo decode via alternate opus-decoder 0.1.1 rejected after external comparison and ordinary debug failure, not shipped. Existing mono SILK/hybrid decoder diagnostic did not meet reference tolerance; remains unsupported.
- VP9 split: six groups including genuine two-pass alternate-reference stream, 52 input → 72 output packets, nine hidden frames, 18,700 bytes, FFmpeg9.1 independent BSF payload hashes and pre-mux PTS/DTS/duration/size comparison exact. Three invalid index cases rejected atomically; all index count/length combinations checked in unit tests.

Exact candidate SHA256:
- Debug: aef081cbf675b02b9f91b901c56778c064af95175e53ed609222ca597c15dab6
- Release: 6c4344de3eab653df06fd63cbbba7040c0f62b62917096956c1a2ec92628f82c

Independent reviewer rebuilt candidate eaf7ae86f1bc833b09e41a8810647dd7520177e7c0add49e9af4534631965a47; 247/247 tests, all six new checkers (49 grouped + seven distinct rejects), 5,765 path manifest and original archive checks pass. No open scoped P0/P1/P2. Raw independent logs and pinned reference comparisons in evidence/R03_LINUX_WAVE11. Base FFmpeg9.1 and separate PNG and AV1/dav1d reference profiles unchanged; system FFmpeg7.1.6 used only for fixture generation. No fresh GitHub CI or other target claims.

## Gate conclusion

PASS_BOUNDED_LINUX_SCOPE. Full R03 OPEN independently of R00–R02. Still missing general/interframe AV1/AVC/HEVC/VP8/VP9 decode, broader video encoding profiles and variants, MPEG1/2/4, broader FFV1, HuffYUV, pro codecs, AC3/EAC3, Opus stereo/SILK/hybrid decoding, numerous audio/subtitle directions and parser/BSF entries. Frozen source/build/profile inventory, comprehensive normative/FATE corpus, full metadata/timing behavior and cross-platform acceptance absent. Full release checker BLOCKED, verified_gates=0, release_authorized=false. No release or tag.
