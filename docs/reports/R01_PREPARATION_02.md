# R01 development-only preparation, slice 02 — 2026-12-22

Historical slice 02; see R01_PREPARATION_03.md for current progress.

Scope: ADR-011. This is a continuation of R01_PREPARATION.md (historical snapshot).
R00 PARTIAL, R01 OPEN and R02 OPEN are unchanged. No production codec, demuxer,
muxer, DSP, GPU implementation, reference parity or accepted release is claimed.

Five GPT-6.2-Astra developers worked independently; a sixth GPT-6.2-Astra
reviewed the integrated files, tests and interfaces without authoring modules.
Root integrated source and added frame metadata and cross-module tests.

## Contract delta

| Requirement | Implemented in this slice | Still required |
|---|---|---|
| CORE-01 | bounded epoch-specific container topology, programs/groups/chapters, exact chapter ordering and duplicate/dangling-reference rejection | attachments, track IDs, typed profile-specific params, format-specific semantics |
| CORE-02 | 14 CPU pixel storage descriptors integrated into VideoFrame, 7 sample layout descriptors, frame duration and bounded metadata | generic AudioFrame beyond PCM16LE mono/stereo, subtitles, full color/chroma/alpha descriptors and hardware leases |
| CORE-03 | fixed, prewarmed bounded CPU pool; unique writer, freeze without payload copy, lifetime including final subview, zero visible bytes on reuse | general COW, flexible sizes, global allocation/RSS policy, memory telemetry/GPU fences |
| CORE-04 | nonnegative duration type, epoch-aware observations, exact sample clock by absolute count, rollback on overflow, explicit reset | reference-qualified timeline edit/wrap/priming and chained-job timing |
| CORE-05 | factory opens typed decoder/encoder instances, errors do not silently fall back; replace only after successful opening | actual codec implementations; explicit drain/cancel integration, typed profiles and contextual errors |
| CORE-06 | deterministic capability+factory registration, priority then stable ID, mandatory backend policy, read-only probe, private selection ticket | exact reference registry; real dynamic provider/device caps and parameter profiles |
| CORE-07 | FrameAnnotations preserves optional duration and raw, bounded metadata independent of packets | full typed side-data transformations and compatibility evidence |

Pool limits count configured payload bytes, including idle blocks and outstanding leases, not RSS.
Freeze creates an Arc control block; not allocator-free, lock-free, secure erasure or real-time.
Seven sample descriptors describe storage only. VideoFrame validates 14 pixel layouts;
this does not implement decoding, encoding, or color conversion. Provider catalog
starts empty; dummy factories exist only under cfg(test). Probe/open rollback is
local replacement semantics, not undo of arbitrary external hardware effects.

## Integrated source files

New: layout.rs, pool.rs, provider.rs, timeline.rs, topology.rs.
Changed: buffer.rs, frame.rs, lib.rs, tests/core_contract.rs, README.md.
No old source files removed; prior R00 tools and release gates are unchanged.

## Independent review and actual checks

The reviewer examined current pool/backing RAII, sample clock rounding across
negative and positive time, topology references, provider registration and
two-phase replacement, 14-format/3-size frame construction test, and shared
packet/frame pool ownership test. No concrete P0/P1 or obvious compile error was
identified by static reading. This is not compiler evidence.

- Cargo manifests parsed by Python tomllib and all declared modules found.
- 10,080 independent root comparisons of the sample-clock arithmetic with
  Python Fraction (including negative origin, u64 max sample count and large
  rational bases) passed. This is a formula oracle, not Rust execution.
- Python suite actually rerun: 69 tests, 68 PASS, 1 ERROR in GnuPG fixture
  generation (gpg --quick-generate-key exits 2). No tests disabled.
- 53 authored fm-core Rust tests (including two integration tests), 9 foundation,
  62 total, 24 newly authored in this slice. All 62 NOT_RUN; cargo/rustc unavailable.
- Full checker actually rerun: exit 1, BLOCKED, verified_gates=0,
  evidence_consistent=false and release_authorized=false.
- No exact FFmpeg 9.1 source inventory or Rust qualification produced.

Next when Codex computer is connected: transfer the newest source archive,
select existing project safely, validate Rust 1.85.1 and GnuPG, compile/test all
contracts, resolve diagnostics and complete signed FFmpeg 9.1 reference inventory.
Only after qualifying R00 and R01 may R02 begin.
