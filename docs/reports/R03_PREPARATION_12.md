# R03 Wave12: AVC/VP9 I/P decode, VP9 I/P encode, MPEG-1/2 intra encode, AC-3/E-AC-3 and AVC framing

Base: GitHub main 9e5f5e729f78675a61c68c987ec2d2fadb5feeff4f258ecbc27e4abc354cf09d.
Requirements CODEC-01–08; isolated development workspace, not a released product.

## Actual implementation and boundaries

| Provider / operation | Implemented narrow scope |
|---|---|
| rusty_h264 persistent decode | Constrained Baseline low-delay I/P, one reference, one slice, macroblock-aligned 16–320 × 16–240 YUV420p8, fixed 25fps caller clock, 1–32 access units/epoch; no B/reorder, CABAC, crop, unsupported color or multiple references/slices. |
| rusty_vp9 persistent decode | Profile0 shown key/inter frames, 8-bit YUV420p BT.601 limited, even 16–320 × 16–240, 1–32 packets/epoch, fixed 25fps clock. One decoder/reference state per epoch, no hidden/superframe/reorder or geometry changes. |
| rusty_vp9 persistent encode | Profile0 shown I/P, closed GOP8, qindex1 speed0, fixed 25fps, even 16–320 × 16–240 YUV420p8 BT.601 limited, 1–32 inputs/epoch; no lookahead, reorder or arbitrary stream. |
| MPEG-1 and MPEG-2 video encoders | Newly authored native DCT/quantization and coefficient coding, independent single I-picture elementary sequence (MPEG-2 Main@High progressive), 8-bit YUV420p, MB-aligned 16–256 × 16–256, 25fps square-pixels, exact 1/25 stream clock/duration, limited range, one slice per macroblock row. No inter prediction, rate control or MPEG decode. |
| AC-3 decode | Exact-pinned Rust oxideav-ac3, bsid8, 48k mono/stereo no LFE, one complete CRC-checked syncframe, 1536 coded samples per channel. Interleaved F32LE converted from S16 backend precision, no general downmix or multichannel. |
| AC-3 encode | Fixed 384kbit/s **mono only** 48k S16LE, standard AC-3 1536-sample submissions; local bounded reused exponent-anchor correction. Stereo chirp one lane failed the unchanged quality threshold and is rejected. |
| E-AC-3 decode/encode | 48k mono/stereo six blocks, independent substream0, no LFE, CRC2 on decode, bsid16; fixed 384kbit/s AHT encode, 1536-sample submissions, decoder returns S16-derived F32LE. No Atmos/dependent streams or Dolby certification. |
| AVC parser | Bounded aligned Annex-B AU framing (3/4-byte start codes), constrained Baseline SPS/PPS IDs and identical in-epoch configuration, optional AUD/prefix SEI, one I(IDR)/P slice at first_mb=0. Preserve bytes, key state and epoch offsets, no PTS/DTS/duration synthesis, not full SPS/slice/POC/entropy validation. |

Both Dolby encoders use explicit 256-sample leading and 1280-sample trailing SkipSamplesV1 and coded clock, one drain block. Decoder transfers supported skip metadata without implicit trimming. This is raw packet-level timing, not gapless transport/container integration.

93 distinct mapped codec directions (87+6), 98 registered profiles (89+6 new directions+three extended sequence profiles), ten partial parser/BSF source rows. Source wrapper mappings are algorithm mappings only. Full mandatory denominator is not frozen. Independent MPEG and AVC framing code is authored Rust; exact third-party engines explicitly reused, not external FFmpeg/C codecs.

## Actual Linux qualification

Rust 1.85.1 x86_64 GNU locked/offline. 108 registry entries (+4, all 104 prior exact entries preserved), eight pristine upstream directory sources for local patches (+1), five new original package archives (235 regular members), six old non-product exclusions unchanged. AC3 path-patched original retained and exact patch replayed independently with zero fuzz. Lock SHA 33014fd2f1a6ebd397d49eeaa98470a037ac9d88338c581212202fc8920a8fca. Separate upstream-code and build-script provenance in dependency-provenance/WAVE12_CODECS.md. No broad patent/security clearance, and external dependency scratch allocations not all charged to payload budget.

**Debug and release each: 263/263 Rust tests, zero ignored/fails. 393/393 scenario checks** (345 groups + 48 separately enumerated rejections, 313 prior + 46 new positive groups + 34 new rejections). All 72 build/test/checker exit receipts zero. 98 actual catalog rows, 93 distinct name/direction pairs. Final source manifest 6,062 paths SHA256 bfef7db34103996e3f23e493b28240893670ee97bda53d52242110208f3c00fd; all verified.

- H264 decode: six genuine two-producer Ferrum and x264 sequences, 124 decoded pictures, 7,741,440 component values exactly equal FFmpeg9.1; 24 explicit rejects including real multi-reference, multi-slice, CABAC, B-picture, crop and explicit color profiles, plus state/metadata/reset unit checks.
- VP9 decode: five libvpx sequences, 65 pictures incl. 54 inter, 4,041,618 exact components. VP9 encode: four sequences, 38 pictures incl. 30 inter, 430,842 reconstructed component bytes exactly equal independent reference decode; source comparison maximum peak 2/255 and max RMS 0.130105 (limits 20/3). Four explicit rejected configurations/payload cases.
- MPEG1/2: five positive independent crossreads per codec, actual stream/profile/one-I-picture extent checked through ffprobe and strict FFmpeg9.1 decode. Flat/block tests exact; MPEG1 max peak 11 and min non-exact plane PSNR 44.3132 dB; MPEG2 peak 5 and min PSNR 46.3931 dB (limits 12/38). Six extra independent random geometry checks, not double counted in 393; PSNR 44.27–46.45 dB.
- Dolby: 16 groups /112 coded packet records, fixed SNR floors 40dB decode and 25dB encode, using declared 256 sample delay without optimized lag/gain/throwing away onset. AC3 decode min 61.252 dB, EAC3 decode min 58.141 dB; AC3 mono encode min 48.535 dB, EAC3 encode min 41.303 dB. Unsupported AC3 stereo encode and incomplete frame rejected; no lowering thresholds. S16 precision conversion and scope details in tools/DOLBY12.md.
- H264 parser: five groups, 70 pictures (15 key), 15,208 payload bytes, eight chunk sizes each; boundaries, key flags, offsets and SHA compared to ffprobe9.1, real whole sequence decoded by FFmpeg. Four malformed alignment/config/extent/type cases rejected, quota/retry and cancellation tested. No timing guessed.

Exact candidate SHA256:
- Debug: 8a86308255e22dc621e3504f2bda3127ed0cd4ad8be5204afe0e512c7bc7454d
- Release: 5c9365978ac0d57ba6ddfa36743dc0380de81acd96452eee65a7a5913c8e5f8b

Independent reviewer rebuilt candidate e8d271646bfd1c261c91a414f7518e4470eceab8ddb5ac1cb3ac80ad8874a845; 263/263 tests, six new checker invocations passing 46 positive groups +34 explicit rejects, six additional MPEG random cases repeated on exact independent candidate. Final 6,062 hash paths and five archived sources replayed. Earlier trim/timing findings resolved; no open scoped P0/P1/P2. Raw independent receipts in evidence/R03_LINUX_WAVE12. All reference comparisons use pinned FFmpeg/ffprobe9.1 (separate PNG/AV1 profiles unchanged); system FFmpeg7.1.6 only fixture generation. No fresh GitHub CI, Windows/macOS/iOS/Android claims.

## Gate conclusion

PASS_BOUNDED_LINUX_SCOPE. Full R03 OPEN independently of R00–R02. Still missing broader AVC/VP9 profiles and reorder, HEVC/AV1/VP8 interframe, MPEG1/2 video decode and inter encode, MPEG4, HuffYUV, wider FFV1, pro codecs, wider AC3/EAC3 and Opus stereo/SILK/hybrid decoder modes, numerous audio/subtitle directions and parser/BSF entries. Frozen source/build/profile inventory, normative/FATE corpus, full metadata/timing behavior and cross-platform acceptance absent. Full release checker BLOCKED, verified_gates=0, release_authorized=false. No release or tag.
