# R03 Wave31: ProRes, hierarchical AV1 decode and additional framing

Bounded native Rust implementation, FFmpeg 9.1 used only as oracle.
No claim of full R03, API/ABI, all-platform or release acceptance.

- ProRes first native bidirectional profile: progressive YUV422P10LE
  single raw packet, even width 16–1920, height 16–1080, named profile
  `progressive-422-10`, 25fps contiguous caller clock, 32 frames/epoch
  and 8MiB packet cap. Native encode fixed QI2; H.273 unspecified color
  codes and limited range, no normative HQ bitrate certification.
  Strict source/sample header/slice extent checks; external FFmpeg
  prores_ks Proxy/LT/Standard/HQ packets independently decoded in scope.
  Not ProRes RAW, alpha, interlace, known color/aspect metadata or MOV.
- AV1 hierarchical decoder: explicit `hierarchical-gop8` profile (8-bit
  I420, 16–160×16–128 even, 25fps, max32 TUs, 512KiB/TU). Real hidden
  references and show-existing reconstruction, slot/hint checks and
  explicit frame geometry preflight before backend mutation, one shown
  picture/TU, TU-level timing, closed-GOP restart, fail-sealed/reset.
  Tested using Wave30 native generated hierarchical streams independently
  decoded by the qualified FFmpeg/libdav1d oracle; no arbitrary AV1 claim.
- VVC extended-intra named encode/decode profile independent 64×128,
  128×64 and 128×128 YUV420p10LE QP12; exact geometry-specific parameter
  prefix, one IDR, 64KiB fixture bound, 10-bit reconstruction checks.
  Original 64×64 profile unchanged. FFmpeg cross-decodes native streams;
  no external independent VVC encoder available or normative Main10 claim.
- MPEG-4 packed B unpack BSF: rectangular 25Hz config, actual packed
  P+B plus immediate N-VOP dummy replacement; exact payload and caller
  timestamps/position, not original B-byte offset, no DivX marker rewrite
  or multiple B. Strict first I, pending state and bounded packet copy.
- Vorbis packet parser: real explicit Xiph config headers, bounded
  codebook/lookup preflight and pinned native setup parser, mode flags
  and previous/current block overlap calculate coded sample count.
  Packet-aligned, zero-copy metadata, first priming zero, no container
  trimming or audio decode claim.
- FLAC raw elementary parser: supplied rate, channels and depth
  (mono/stereo, 16/24/32 bits) with exact aligned input, 64KiB frame,
  up to 4096 samples, CRC8 and CRC16 endpoints (max32 candidate scans),
  allocation-free structural grammar for subframe/predictor/residual
  bit extent, first residual partition may be empty; exact fixed/variable
  numbering and defined sample-clock anchor, EOF/reset. Structural parse
  only; no reconstruction/semantic predictor evaluation, container
  metadata, resync or arbitrary negative LPC shift support.

One exact historical MIT/MSRV1.80 dependency (oxideav-prores0.1.1),
all 66 official text members independently verified, no omissions or
previous lock-graph changes. G722/Speex not admitted after actual
FFmpeg comparison failures; WMA not admitted due source provenance
concern. No global memory safety, allocator quota or patent clearance
claim. [Dependency evidence](../../drafts/r03/dependency-provenance/WAVE31_CODECS.md).

## Existing FLAC decoder limitation discovered (next required fix)

Wave31 parser qualification revealed a separate previously existing
FLAC decoding limitation, not a parser failure. A FFmpeg 9.1-generated, reference-decodable
24-bit mono frame (44,100 Hz, block1024, LPC order8, precision15,
shift12, Rice5 method1 partition order7: 128×8, first residual count0)
is rejected by `flac_decode.rs: per<=order`. **Wave32 correction:**
RFC 9639 §9.2.7 actually requires partition size strictly greater than
predictor order. This FFmpeg-generated and FFmpeg-decodable sample is
therefore a reference interoperability case, not strict RFC conformance.
The proposed compatibility extension `per < order || per == 0` accepts
only equality beyond the strict rule. First frame 1314 bytes,
SHA256 `e5977ebfa9d566006c6abfe51aa768136e31636c9498e49134baeab7f980e6ff`.
Synthetic reproducible source: s32le 44.1k mono, 10000 samples,
`(((i*73+((i%17)*31))%(1<<24))-(1<<23))*256`, FFmpeg9.1 FLAC,
`-bits_per_raw_sample 24 -frame_size 1024 -strict -2`. The new structural
parser accepts and independent reference decodes exact; existing native
FLAC decoder must be corrected and requalified next wave. Do not equate
scoped successful parser regression with full FLAC decode coverage.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE; R03 remains OPEN. Both final offline builds
(Rust 1.85.1 x86_64 Linux): 466/466 Rust tests, 181/181 checker
invocations, 2,214 grouped scenarios + 953 separate rejection checks =
3,167 per profile. No failures in the tested scope. New 34 groups + 47
rejects (FLAC 7 groups include 21 chunking comparisons).
- ProRes: 6 bidirectional fixtures / 12 D/E paths, 16×16 through
  1920×1080 incl 34×19 nonaligned, 8,666,648 raw bytes/direction,
  source peak2/RMS0.602; native packet FFmpeg vs native decode delta≤1,
  independent FFmpeg packet native vs FFmpeg delta≤3, 11 rejects.
- AV1 hierarchical D: 5 clips / 71 shown TUs, 25 hidden + 25 show-existing,
  7 GOP restarts, 617,472 decoded bytes bit-exact (peak/RMS zero), 8 rejects.
- VVC extended-intra: 6 groups, 196,608 decoded bytes bit-exact native vs
  FFmpeg, max source peak16/RMS3.487; 8 rejects.
- MPEG4 unpack B: 6 genuine test AVI clips, 48 recovered packets incl
  18 real B-VOP, 50,249 bytes exact, 6 rejects.
- Vorbis parser: 4 libvorbis test streams 44.1/48k mono/stereo, 44 packets,
  36 interior coded durations exact vs FFprobe, 4 rejects. First priming
  and final trim explicitly not equivalent to container durations.
- FLAC parser: 7 streams (6 generated by FFmpeg + RFC-authored variable
  block), 21 chunkings, 63 distinct frames / 189 packet comparisons:
  packet bytes, offsets, sizes, sample rates, PTS and duration exact,
  10 rejects. Reference PCM exact; no parser output PCM claim.

Refrozen 7,395 source paths SHA-256
`fbeba688b7f8f3d531596089163e3517cc22638bde582e207d025c4741d42d53`.
Lock `b75e4c9c151c02042190aa75c2a5e9567586d6bb473aefc8541445deab69709f`.
Debug `5f1276d5998a63a02b8b282f7a3a9ed4d311f7ce20fc57e5a69334a59c1e7420`;
release `80dd3afd4bfd3e47fe1f11fe8c1173319bdf47357d3c7f18cdd5555551851fe5`.
Independent separate debug verifier
`2c4b481274a96053905be61efc02a06d7197d06b666e56f2aa98d5554d182e8d`:
466/466 tests, 25 oracle invocations (230 grouped + 197 rejects),
exact 7,395 source hashes before/after, ProRes official admission,
lock/provenance and three exact catalogs. Refreeze after expanded FLAC
checker (production sources unchanged); independent pre-freeze attempt
not counted. No remaining scoped review findings. Existing broader
FLAC decoder gap documented separately above.
[Evidence](evidence/R03_LINUX_WAVE31/).

223 registered codec profiles / 201 distinct mapped directions (+2);
17 parsers (+2) and 20 BSFs (+1). New AV1 and VVC profiles extend existing
codec directions. Diagnostic mapping is not full upstream parity.
Full release checker BLOCKED, zero verified gates, release not authorized.
