# R03 mainstream audio decoder wave 07

ADR-013 isolated development remains unchanged. R00 PARTIAL; R01/R02/R03
OPEN. No production workspace changes or gate waiver. Progressed
CODEC-01/03/06/08; no full requirement accepted.

## Source and dependency admission

The documented architecture explicitly permits independently implemented
Rust libraries after source, license and feature review. Wave07 integrates
**Symphonia 0.5.5** for native Rust audio decoding through actual R01
Catalog/Decoder sessions, not FFmpeg linkage or spawned process.
No claim of writing the upstream decoder algorithm ourselves.
Four direct crates exact-pinned, default features off, only selected
MPEG layers, no enabled SIMD FFT backend. 12 locked registry crates,
pristine registry AAC source also included, plus the small MPL-covered
local AAC strict parser patch (diff and hashes supplied). MSRV cap
encoding_rs 0.8.35 retained for Rust 1.85.1. Full vendored source,
checksums, licenses, metadata, explicit cargo config and resolved
feature list in drafts/r03; no network needed for the qualified build.
See dependency-provenance/README.md and verify.py. No C/C++/assembly
codec source, native link/build-script/proc-macro dependency observed;
some selected dependency packages contain unsafe Rust markers. This is
a scoped provenance/feature review, not exhaustive security, patent or
public-distribution clearance. Preserve MPL-2.0 notices and source.

## Executable additions

- **MPEG Audio Layer I/II/III** native Rust decode (canonical mp1/mp2/mp3)
  of complete frames, F32LE interleaved mono/stereo typed output, bounded
  rates and bitrates, explicit sample count/clock, persistent synthesis and
  Layer III reservoir; header and reservoir checks before decode, reject
  unsupported de-emphasis, malformed extents/metadata, free format,
  gapless trimming and discontinuity without epoch reset. No encoding
  or full MP1/MP2/MP3 variant parity; static source rows map to the float
  decoder registrations, not the fixed-point aliases.
- **AAC-LC** real Rust decode, mono/stereo MPEG4 raw complete AUs, explicit
  two-byte ASC, 1024 samples per channel, persistent overlap. Local fork
  validates END, exact configuration and trailing bits; rejects unsupported
  extension syntax including implicit SBR rather than silently accepting
  an HE-AAC profile. Exact sample clock, checked continuity across unknown
  timestamps, reset clears old state. No AAC encode, HE-AAC, transport
  mux, arbitrary ASC or gapless trim.
- **Vorbis I** real Rust decode from three validated Xiph-laced headers,
  bounded expanded codebook size, mono/stereo and F32LE, explicitly zero
  output on first overlap priming block, sample durations verified and
  caller timestamps retained. Known primer anchor constrains first output;
  discontinuity requires reset. No Ogg demux, terminal granule/priming
  trim, gapless, resync, or encoder.
- **AC-3** bounded aligned big-endian A/52 bsid8 elementary parser, sample
  clock with 1536 coded samples per frame, exact packet extent and
  channel metadata, arbitrary ingress splits and backpressure, explicit
  epoch reset, truncation reject. 44.1k reference demux time base rounds
  each duration to 90kHz clock, so compare duration within one demux
  tick and keep native exact sample count. No AC3 decoding, CRC
  verification or E-AC-3 claim.

65 executable codec directions (5 additional decoder directions), four
narrow BSFs and three parser subsets. PCM SDK framing not asserted as
upstream parser registration. These are bounded profiles, not full source
registration coverage.

## Root and additional oracle evidence

Actual Wave07 15 scenarios: MPEG/AAC/Vorbis streams at multiple
rates and channel layouts, MPEG1 silent and hand-authored **nonzero**
standard Layer I frames, raw AAC from pinned 9.1 encoder, raw Vorbis
headers/packets from local libvorbis fixture generator with terminal
trimmed packet omitted, and three AC3 parser scenarios. All 12 decoded
audio scenarios compare 251,776 interleaved F32 scalar values; peak
absolute difference 7.414e-7 on tested corpus, allowed tolerance
1e-4 peak/2e-5 RMS. This is not a universal bound. System FFmpeg 7.1.6
only generates MP3/Vorbis fixtures; pinned 9.1 float decoders and ffprobe
are actual oracles. No product dependency on reference binaries.

Additional agent check: nonzero Layer I 10 frames and 7,680 values,
MPEG-2/2.5 MP3 52/21 packets with 51/19 nonzero backward pointers,
peak less than 1.5e-7; AAC-LC stereo 5,120 samples/channel peak 2.98e-7;
Vorbis 19,008 frames per channel peak 8.94e-8; AC3 27 reference packets
with 5 chunking schedules (135 exact byte/boundary checks). Independent
review also tested a different nonzero Layer I synthesis signal.

Independent review found two P2 timing issues: AAC accepted PTS
discontinuity while retaining old overlap; Vorbis did not retain known
primer anchor. Both corrected with regression tests. No unsupported
claim of gapless, complete decoder conformance or universal safety.

## Gate conclusion

Full R03 OPEN independent of prior gates: remaining AC3/EAC3, Opus,
AV1/AVC/HEVC, major video families, numerous encoders and profiles,
additional parsers/BSFs, broad acceptance/test corpus and target matrix
do not yet exist. Full checker BLOCKED, no release authorization.
Other targets Windows/macOS/iOS/Android NOT_RUN.

## Final Linux execution

Rust 1.85.1 x86_64 GNU, offline --locked. 65 actual catalog entries.
Debug and release each 186/186 Rust tests, zero ignored/failed.
Each re-ran all 129 scenario groups (21+42+12+10+13+16+15).
All 505 source/vendor/config/manifest hashes match, all 18 exit receipts
zero. Candidate SHA256:
debug 4889bfc352c0042665b271bcf943b7ae26bb651c9d0a4a431afb4ff58ddfcd1b
release 3fb2b236aceb52d65367180b9cddecf70c17bee37e0d86c5976d9c8415c4ceac
Pinned reference SHA values unchanged.
Independent reviewer repeated both final test binaries and final 15/15
debug oracle comparisons, confirmed both timing fixes, verified all final
logs and manifest/vendor checksums. No remaining scoped blockers from both
P2 findings. Evidence: evidence/R03_LINUX_WAVE07/ and
R03_WAVE07_DIAGNOSTIC_COVERAGE.json.
