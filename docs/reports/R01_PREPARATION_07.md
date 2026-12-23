# R01 development-only preparation, slice 07 — 2026-12-22

R00 PARTIAL / R01 OPEN / R02 OPEN. ADR-011 remains in effect. Five Astra 6.2
development directions, separate independent review. No new dependencies,
actual decoders/encoders/muxers, GPU runtime or release acceptance.

| Requirement | Implemented draft |
|---|---|
| CORE-01 | Explicit associations of logical TrackId to primary stream, alternates, commentary, subtitle, attached image/attachment; validate epoch, references and role |
| CORE-02/07 | AudioFrame subrange for all 7 sample layouts, zero-copy contiguous views, explicit pool copy for noncontiguous planar subrange; no silent metadata or duration discard |
| CORE-03 | Local MemoryBudget charged/peak bytes and sticky saturating failure counts; pool checkout/reuse/oversize/exhaustion counters and coherent in-use high water |
| CORE-04 | Time math: exact sign-aware add/subtract in requested rational target scale, one final rounding, checked overflow; unknown propagation; integration test of trim plan and audio slicing |
| CORE-06 | Optional immutable provider declaration (version/build identity, license text, feature names, IO/seek), bounded and owned; not attestations or actual capabilities |

Audio partial slicing requires exact shift in original clock, accepts no
frame-specific side data, and requires explicit tag policy. Known duration
must agree with sample span; unknown stays unknown. Full slice is identity.
No implicit resampling, channel mix or unsafe alignment. Metadata retained
rather than guessed; impossible operations return errors. Provider licensing
text is lexically checked only, no SPDX parser, no verification or grant.
Track cover attachment is an association assertion, not sniffed image/MIME.
Metrics exclude process RSS, Arc overhead, external allocator and GPU usage;
concurrent budget snapshot fields sampled separately and never used for quota.

## Actual evidence

155 fm-core + 9 foundation = 164 authored Rust tests; 21 new. Source plans
Linux 164 / Windows 163 (Linux-only foundation test excluded), nine harnesses.
Rust compiler unavailable: all Rust build/runtime checks NOT_RUN. Python suite
79, 78 PASS, one existing GnuPG signer-fixture generation error. Release
checker exit 1 / BLOCKED / verified_gates=0 / release_authorized=false.
Independent reviewer checked actual changed files and integration test; no
new concrete P0/P1/P2 identified statically.

Independent arithmetic checks by developers (not Rust execution): timestamp
addition/subtraction 43,200 BigInt rational comparisons, audio slicing 17,600
sample ranges and 7,500 PTS divisibility combinations. Cargo manifest and
module paths structurally checked. No feature or reference parity claimed.

## Next

Actual compilation and test evidence now highest priority; the desktop is
not available, cloud has no cargo/rustc. After connection, run the exact
source plan with the collector, fix compilation/runtime/lint diagnostics,
and independently complete the signed FFmpeg 9.1 reference inventory.
No prerequisite waived and no automatic project publication.
