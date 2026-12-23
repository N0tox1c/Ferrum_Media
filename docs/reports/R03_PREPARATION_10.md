# R03 Wave10: HEVC, VP9, MP3/AAC encoding and MPEG audio framing

Base: GitHub main 3876d366ae03844382b62e04fa7c95bbacd7bd34d34cebae7398ba6b200915b3.
Requirements CODEC-01–08; isolated development workspace, not a released product.

## Actual implementation and boundaries

| Provider / operation | Implemented narrow scope |
|---|---|
| rusty_h265 HEVC decode | Main, 8-bit 4:2:0, one independent IDR AU, uncropped aligned 16–640 × 16–480, limited range, SPS/PPS/VPS preflight, no inter, tiles, WPP, fields or reorder. |
| rusty_vp9 VP9 decode | Profile 0 8-bit 4:2:0, BT.601 limited, independent shown keyframe; up to 1,048,576 pixels, including odd geometry. No superframe, inter, resize or unsupported color metadata. |
| rusty_vp9 VP9 encode | Profile 0 independently decodable shown keyframes, 16–512 axes, 8-bit 4:2:0 BT.601 limited, fixed qindex64 speed4; no inter, lookahead or adaptive time budget. |
| rusty_mp3 MP3 encode | MPEG-1 Layer III CBR128, 48 kHz mono/stereo S16LE, 1,152–96,000 samples/epoch, finite buffer and drain. Exact 1,057-sample priming and trailing padding exposed through SkipSamplesV1; no MP3 mux or VBR claim. |
| rust-motion AAC-LC encode | 44.1/48 kHz mono/stereo normalized F32LE, exact 1,024-sample submitted blocks, high target 256 kbit/s/channel, long windows, explicit 1,024-sample SkipSamplesV1 priming and one overlap tail packet on drain. No partial-frame padding, bitrate conformance, other AAC object types or container gapless parity. |
| MPEG audio parser | MPEG-1/2 Layer I/II alongside existing MPEG-1/2/2.5 Layer III. Explicit selected layer, aligned non-free-format complete frames, slot-aware lengths and coded sample clock, no payload conformance/CRC verification, sync scan or tag handling. |

82 distinct mapped codec directions (77+5), 83 registered profiles, eight partial parser/BSF source rows. Layer I/II expand an already-mapped parser, not additional source registry rows. Source wrapper names such as libvpx_vp9/libmp3lame map only the codec direction, not wrapper/API/CLI compatibility. No frozen denominator.

Third-party Rust sources are reused explicitly; production does not call or link FFmpeg. Local strict HEVC patch rejects incomplete CTB decode and unsupported VUI, disables ambient debugging/ablation knobs. AAC encoder one-line MSRV shim preserves positive divisor checking. Original exact sources, licenses, MPL tables, HM and libvpx attribution retained. See dependency-provenance/WAVE10_CODECS.md. No assertion of comprehensive provenance/security auditing or patent clearance. Core MemoryBudget accounts payloads, not every dependency scratch allocation.

## Actual Linux qualification

Rust 1.85.1 x86_64 GNU locked/offline. 104 registry entries (95 versions/checksums preserved, 9 new), five pristine upstream directory sources for local patches, 11 newly admitted archives and 412 exact original regular members. Original six non-product exclusions remain. Exact Cargo.lock SHA a5da90bd3f143883bd86d139b098ae7d6ef9bb70603b848f336d37a526841392. Fresh empty-Cargo-home check passed; independent archive replay passed.

**Debug and release each: 232/232 Rust tests, zero ignored/fails. 257/257 scenario checks** (250 grouped cases + seven separately reported AAC/Opus fail-closed cases; 208 historical + 49 additional). All 48 build/test/checker exit receipts zero. Additional nested rejection checks are included within their respective groups, not counted twice. 83 actual catalog rows, 82 distinct name/direction pairs. Final manifest 5,600 files, SHA256 671acc57514c8ee7a2c5bd6f3365bab215bc80aad936785fe82e844ccbb705aa. All verified.

- HEVC: 4 x265-generated Main IDR fixtures, 31,872 exact component bytes against FFmpeg 9.1 on each run, repeated under overridden ambient controls with identical output.
- VP9 decode: 10 lossless/lossy libvpx-generated fixtures, 161,276 exact component bytes against FFmpeg 9.1. VP9 encode: 5 gradient fixtures, 80,638 values, native vs independent reference decoded reconstruction exact; source reconstruction max peak 10/255 and max RMS 1.350155 (limits 20/3).
- MP3: 6 positive tone and gated chirped-tone/silence sequences and six explicit rejection groups. Correct packet lengths/PTS/DTS, frame counts, exactly trimmed audible length, independent native FFmpeg mp3float reconstruction min per-channel SNR 25.3126 dB (threshold 15 dB). No blanket music-quality claim.
- AAC: 5 tone/gated/noise groups, 65,536 source scalars, minimum SNR 25.7231 dB and peak below 0.04516 (limits 22 dB, 0.12); 73,728 coded scalars independently decoded by FFmpeg and own persistent AAC decoder, minimum cross-read SNR 128.5706 dB, peak <=4.1723252e-7 (limits 75 dB, 0.001), plus four explicit rejected inputs. Bitrate varies by signal; configured high bitrate target is not guaranteed output rate.
- MPEG audio: 4 actual decodable authored Layer I silence streams, 5 real nonzero Layer II reference-encoded samples, 113 packets and 93,312 coded sample ticks; six chunk sizes each, 18 nested rejection checks for wrong layer/truncation. Frame extents and timing match reference, unit tests also preserve exact payload bytes.

Exact candidate SHA256:
- Debug: 3d5e96174cb428c21ef0166d6db1386a5743d82e0c13dbc7d5879f4bbf93aa3c
- Release: c9691d9186cf011f18f5b6f073329fe95273a31f4f1726fcf68f1f293ad9ef89

Independent reviewer rebuilt candidate 64a4e293e3354d1c1c542302e9a310692738f34d066dac4a1efe7793a3c8604b, independently passed 232/232 Rust tests and all six new checkers (45 grouped + four AAC rejects), verified final hash manifest and dependency archive records; no open scoped P0/P1/P2. Raw independent logs and pinned reference comparisons in evidence/R03_LINUX_WAVE10. Base FFmpeg 9.1, separate PNG and AV1/dav1d reference profiles unchanged; system FFmpeg 7.1.6 used only for external fixture generation. No fresh GitHub CI, Windows/macOS/iOS/Android claims.

## Gate conclusion

PASS_BOUNDED_LINUX_SCOPE. Full R03 OPEN even independently of prerequisite gates. Remaining required catalog examples: AVC/HEVC/VP9 general interframe encode/decode and broader profiles, AV1 decode, VP8, MPEG-1/2/4 video, FFV1, HuffYUV, pro codecs, Opus stereo/SILK/encoding, AC3/EAC3, lossless audio and subtitles, broad AAC/MP3 modes, parsers/BSFs, timing/metadata/reordering/bitstream conformance. Whole frozen source/build/profile inventory, normative/FATE corpus, cross-platform acceptance absent. Full release checker BLOCKED, verified_gates=0, release_authorized=false. No release or tag.
