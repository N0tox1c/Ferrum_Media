# R01 development-only preparation — 22.12.2026

Historical slice 01; for current source scope and test declarations see R01_PREPARATION_02.md.

Scope: ADR-011, requested continuation without connected computer. R00 remains PARTIAL. Formal gate R01 remains OPEN, independent source draft may be revised after exact reference lock. R02 not started. No graph weakening, qualification claims, dependency download, actual codec provider, device or platform acceptance. No repository/public release or changes to other projects.

Five GPT-6.2-Astra developers: time, shared memory, packet/stream metadata, host frames, codec protocol. Root integrated the modules, IDs/error/registry and cross-module test. Independent GPT-6.2-Astra reviewer authored no module, reviewed static actual files.

## Source coverage (partial CORE requirements; not gate completion)

| Contract | Implemented draft | Remaining for complete R01 |
|---|---|---|
| CORE-01 | StreamId, NodeId, Epoch, StreamDesc; optional codec tag/extradata/timebase/disposition | Full stream group/program/chapter/attachment graph; typed codec parameter profiles |
| CORE-02 | Packet, Frame (host audio/video subset), annotations | Full pixel/sample and subtitle/data types, duration and frame metadata, hardware-domain leases |
| CORE-03 | Atomic shared backing-payload budget, immutable view, zero-copy slice and lifetime charge | Pool, COW writes, GPU fence/lease, allocator/RSS budgets and global OOM policy |
| CORE-04 | Rational positive reduced base; four explicit rounding modes; checked rescale; exact comparison; unknown!=0 | timeline/edit list/discontinuity, drift across chained jobs, reference qualification |
| CORE-05 | Decoder/Encoder SPI and lifecycle guard; NeedOutput/PushError return original owned item, drain and reset | Real providers and all error context, cancellation integration, multi-output and end-to-end scheduler behavior |
| CORE-06 | deterministic immutable metadata registry, exact alias/operation/provider selection | full registry factories, profiles and evidence/actual device capabilities |
| CORE-07 | bounded ordered packet/stream metadata, opaque namespace/type blocks | frame metadata/side-data transforms and complete reference inventory |

Host payload budget is requested bytes, not RSS/Arc metadata; upper-level allocation limits and global OOM are still needed. Current frames represent RGB24, RGBA8 and YUV420p8, PCM16LE mono/stereo, packed or contiguous planar. They are type/geometry contracts, not implementations of a decoder/encoder. Registry starts empty; test descriptor declarations must never be treated as available runtime features.

## Static independent review

P1 originally guard took T and lost ownership on terminal errors despite spec. Corrected: PushError<T>{error,input}, PushResult<T>, both Decoder/Encoder own submissions; only Accepted consumes original. Guard borrows provider closure, returns exact T on NeedOutput or rejection. Independent reviewer re-read current branches and confirmed fix *statically*. Regression authored for stale input/backend error identity, not run.
P2 integration test originally produced output before first accepted submission. Corrected test: accepted input A, B stalls, pull A, retry B, drain, reset and reject old epoch. This is intentionally a state/ownership simulation, not codec implementation or media decoding proof.
Unknown frame PTS retained as Option<Timestamp>. Private validated video geometry, checked unsigned stride and fixed plane storage. No known P0/P1 in the reviewed draft after repair. Full compile/test not established.

## Actual evidence

- Cargo manifests parsed by Python tomllib and module file structure checked. Bootstrap lockfile entries checked structurally. This is **not** Cargo validation.
- Independent Python rational arithmetic against fractions.Fraction: 25,088 cases, no mismatch in formulas. Does not execute Rust implementation.
- Authored Rust tests: 29 in fm-core including cross-module ownership case, 9 pre-existing foundation tests. **All 38 NOT_RUN**: actual rustc/cargo unavailable. Counts refer to test declarations.
- R00 Python qualification state unchanged: 68/69 pass (one GnuPG-agent environment ERROR), FFmpeg 9.1 not available. No gate claimed DONE or VERIFIED.

Next: connect computer, perform locked build/test/fmt/lint and R00 signed reference qualification; revise failing or incompatible code, independent review and evidence on exact candidate. Only then open/complete R01 gate, then R02 vertical WAV PCM conversion.
