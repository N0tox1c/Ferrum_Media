# R03 Wave08: AV1 still-picture encoder, lossless professional video and MPEG-2 framing

Base: GitHub main 64968e15f6dd482b5a054e5d747c49ceee7561406c19aa7751e566311f46e106.
Development-only isolated workspace. No full R03, release or ABI claim.

## Actual implementation

| Native provider | Scope | Operation |
|---|---|---|
| rav1e.av1.encode | Exact-pinned rav1e 0.8.1 independent Rust software implementation, AV1 Main reduced still-picture header and single key picture per independent packet, 8-bit limited-range YUV420p, even dimensions 16–640 × 16–480, one thread/context and bounded geometry | Encode |
| native.qtrle | QuickTime Animation full intra RGB24 and straight RGBA8/ARGB32 wire, repeated/literal runs, strict full coverage; no delta, paletted, 16-bit or partial updates | Encode + decode |
| native.v210 | 10-bit YUV422p LE planar to/from canonical packed 32-bit words, even width, height ≥4, legal interior sample range 4–1019; exact row stride aligned to 48 pixels | Encode + decode |
| native.yuv4 | Libquicktime 8-bit 4:2:0 packed signed chroma 2×2 blocks, even width and height | Encode + decode |
| MPEG-2 parser | Aligned progressive Main@Main header subset, exact I/P/B access-unit bytes and sample period, offsets, key classification; no timestamp invention, entropy decode, MPEG-1, field/repeat or full level conformance | Parse |

The AV1 provider is not full-motion AV1 inter-frame encoding or decoding. No AV1 decoder was admitted: released rav1d does not expose a qualifying safe permissively licensed Rust API within the selected Rust 1.85.1 profile. No FFmpeg, system codec or OS fallback in candidate. All candidate authored modules forbid unsafe; dependencies contain unsafe and build/proc-macro code. The AV1 encoder explicitly bounds frame geometry and packet/iteration count; rav1e scratch allocation is not accounted by core MemoryBudget. The project does not claim global memory or real-time assurance.

72 mapped codec directions (65 + 7) and eight partial parser/BSF rows. These are bounded source registration mappings only, not a percent-complete denominator; see R03_WAVE08_DIAGNOSTIC_COVERAGE.json. The AV1 registry maps to the observed librav1e declaration by codec algorithm; no claim of wrapper CLI options parity.

## Dependency and oracle profile

Rav1e default features are disabled; no assembly/C codec API active. 84 total locked registry packages, 72 new crate archives byte-verified against registry checksums; 3,526 regular members accounted for, six non-product exclusions documented by exact hashes. Original 12 registry lock records unchanged. See drafts/r03/dependency-provenance/WAVE08_AV1.md. Exact source/provenance checks pass, and root AOM Patent License accompanies upstream BSD-2-Clause. Existing MPL-2.0 covered files remain MPL, including local AAC patch. Package declarations and retained notices are not patent or complete legal clearance.

AV1 is qualified separately against pinned 9.1 signed-source FFmpeg with dav1d 1.5.1 (official Debian package digests checked), not against the prior base hardware-only AV1 decoder. Exact profile in evidence/R03_LINUX_WAVE08/av1-oracle-profile.txt. Other tests preserve earlier 9.1 CPU profile and specific PNG profile. System FFmpeg 7.1.6 only fixture generation and a separately labeled diagnostic decode; no runtime linkage.

## Actual Linux qualification

Rust 1.85.1 x86_64 GNU, locked and offline. Source manifest binds 4,112 files; sha256sum verification succeeded. Root workspace debug: 237/237; isolated R02 debug: 52/52. Isolated R03 final debug AND release each **202/202 Rust tests, zero ignored and failed; 164/164 scenario groups** (129 historical re-run + 35 new).
- qtrle: 8/8 bidirectional crossreads, 9,345 sample bytes each direction exact, preserving alpha.
- v210/yuv4: 15/15 bidirectional crossreads including 1920×1080; 11,540,168 decoded sample bytes per direction and 8,735,288 coded bytes identical in fixture corpus. v210 short-height 1–3 excluded due reference issue.
- MPEG-2: 4/4 generated progressive I/P/B sequences; 39 pictures, six feed schedules, 234 byte-exact packet checks. No decode claim.
- AV1: 4 actual external decode scenarios (16×16, 34×18, 160×96, 640×480) and four fail-closed CLI regressions. 485,142 sample values, maximum observed peak absolute error 10/255 and max RMS 1.853207, acceptance 40/8. All four outputs have Main reduced still-picture header and one key picture. Debug/release produced identical fixture packets. Quality measurements are not universal compliance bounds.

Final candidate executable SHA256:
debug 8844d4e8aa6a044ec2f58fe4af824383a404219dfa05a54c9c644452704338a3
release cb88495eb63e5737ff697edc20ec344b32ee7dd2b2472a09e34444877c4798eb

Independent reviewer reran a clean offline locked debug build (202/202), confirmed source hashes/licensing/provenance, repeated distinct valid packed/qtrle/MPEG-2 cases and three AV1 crossreads. No open scoped P0/P1/P2 findings. Root exact final debug/release check is separately recorded in raw JSON/log/exit receipts. No fresh GitHub CI run claimed. Windows/macOS/iOS/Android NOT_RUN.

Run from drafts/r03 so local .cargo/config.toml resolves the vendored registry. All previous check_wave01.py–check_wave07.py scripts re-executed with explicit candidate & reference SHA pins. New tools: check_packed08.py, check_wave08_qtrle.py, check_mpeg_video08.py, check_av1_encode08.py (last requires dedicated 9.1 dav1d profile). See each script --help and pinned receipts.

## Gate conclusion

Full R03 OPEN independently of prior gates. Still missing major inter-frame encoders/decoders (including AVC, HEVC, AV1 decoder, VP8/VP9, MPEG-2 video decoder), AC3/EAC3/Opus and many other codecs and profiles plus broad acceptance/corpus and target qualifications. Not a complete FFmpeg replacement yet. Full release checker BLOCKED, verified_gates 0, release_authorized false.
