# R01 development-only preparation, slice 05 — 2026-12-22

Historical slice 05; current scope is R01_PREPARATION_06.md.

R00 PARTIAL / R01 OPEN / R02 OPEN. ADR-011 applies. Five independent Astra 6.2
development directions and separate reviewer. No new dependencies, actual
codecs, GPU adapters or formal qualification.

| Requirement | This slice |
|---|---|
| CORE-02/07 | Exact visible display ratio including SAR/orientation; no pixel transforms |
| CORE-03 | Supervised hardware retirement handoff; bounded one-queue mailbox, preserves readers/fences, lost queue becomes closing; no real GPU |
| CORE-04 | Configurable 1–63-bit timestamp unwrapping, signed anchors, ambiguous half-cycle error, explicit epoch reset |
| CORE-06 | Bounded typed codec intake profiles; alternatives remain independent; only known contradiction excludes, actual probe mandatory |
| CORE-07 | Annotation projection preserves unknown/opaque entries by default, explicit targeted removal with original bytes and reason |

Production hardware limitation: when both controller and independent recovery
handle are lost, fail-closed retention remains; process-wide quarantine and
actual adapter quiescence still require implementation and qualification.
No implicit timestamp jump repair; the caller must establish that adjacent
observations are separated by less than half a cycle. Projection audit is data,
not permission to report a semantic transform as implemented. Display ratio
can remain unknown. Profiles are declarations, not evidence of availability.

## Tests and independent review

129 authored Rust tests: 120 fm-core + 9 foundation (19 new this slice).
All NOT_RUN: cargo/rustc unavailable. Three new Python unit tests for the
offline core evidence collector passed. Final Python suite: 72 tests, 71 pass, one GnuPG signer-fixture environment error (exit 2). Full checker BLOCKED, exit 1,
verified_gates=0, release_authorized=false.

Agent independent algorithm checks: wrap 41,310 comparisons with explicit
nearest coordinates; display geometry 10,560 comparisons with rational
oracle; arithmetic only, not Rust execution. Root verified file/module and
Cargo TOML structure. Reviewer found no concrete Rust P0/P1 by source reading.
Collector P1 (inherited Cargo runner/config could produce false command PASS)
fixed with isolated cargo home, clean working directory, explicit manifest
and host target, environment allowlist, version-pinned explicit cargo/rustc/
rustdoc, and aggregate harness count vs expected authored tests. P2 timeout
log digest potentially unstable: now explicitly marked unsealed, no digest or
harness parsing for timeout. Independent re-review confirmed both fixes
statically in scope. Aggregate count is not per-case identities or evidence
of compiler authenticity. Collector only reports a test command result, not
qualification. Real run on a trusted connected computer remains necessary.

## Handoff

Use latest full source archive, verify bytes, do not overwrite existing user
checkout. Confirm installed Rust 1.85.1 path, run tools/qualify_core.py with a
new output directory (see README), then fix real diagnostics; independently
validate reference archive, GPG signature, exact upstream source and build
inventory. The existing pinned OpenPGP fingerprint includes the final D8:
FCF986EA15E6E293A5644F10B4322F04D67658D8. It was checked in source, not a
claim that archive bytes have been verified. No prerequisite weakened.
