# R00 continuation — 2026-12-22

Prior source checkpoint remains intact. Four GPT-6.2-Astra developers contributed disjoint modules; one independent GPT-6.2-Astra reviewer reviewed the new source, tests and integration. Root integrated patches and exercised the developer tools. No repository/public release or changes to other projects. R00 remains PARTIAL; R01 OPEN. No retry through an alternate network route; reference archive and Rust are still not available in this environment.

## Implemented

- `fm-foundation::fixture::pcm_wav` and `fm-make-fixture`: deterministic pure-Rust canonical PCM16LE WAV fixture (1 or 2 channels, bounded rates and frame count, integer sample pattern, exact RIFF length). Engineering fixture only, not production muxer. Five newly authored Rust unit/CLI tests; all Rust tests NOT_RUN because no toolchain.
- `tools/reconcile_catalog.py`: DRAFT/DIAGNOSTIC_ONLY by design. Compares immutable source observations with one runtime profile; exact family/operation/directive, aliases and overrides clearly flagged; unmatched source and runtime rows and gaps reported; byte pins in CLI; no inferred denominator or required flag. 5 tests PASS.
- `tools/evidence_store.py`: bounded offline content-addressed POSIX staging, exact byte hashes, rejects divergent or writable pre-existing objects, content immutability and idempotence; zero-length logs supported, no private paths in manifest, manifest-as-commit, uncommitted orphan objects possible. 13 tests PASS.
- `tools/reference_bench.py`: generated fixture-only reference process PCM16→PCM8; bound binary digest, strict exact version for target observation, separate non-target smoke, independent 96,000 sample comparator, 1 first + 10 measured runs, raw output hashes, scope-labelled wall time. 5 tests PASS.
- `tools/r00_collect.py`: signed source verification before execution; actual static extraction, scoped CLI capture, diagnostic draft, evidence store and batch manifests. Separate STAGED/BLOCKED result from permanent R00 PARTIAL; cannot freeze or release. 4 tests PASS (including positive synthetic orchestration with mocked signature/snapshot, NOT real upstream trust).

## Actual developer evidence

- Previous suite had 42 cases. Now 69 Python cases, 68 PASS and one ERROR on GPG integration fixture. It fails before signing during local ephemeral key generation because GPG cannot start gpg-agent; no signing test or gate falsely marked green.
- Rust: previous 4 + 5 = 9 authored, NOT_RUN. Python canonical fixture golden hashes independently verified. Not SHA of executed Rust binary.
- Stub/reference smoke: **installed FFmpeg 7.1.6 only**. All 11 conversions on the locally generated 48000 Hz stereo 1-second fixture matched all 96,000 output PCM samples exactly. First 89.35 ms, median 91.78 ms, p95 nearest-rank 93.83 ms (single host, process and file I/O, uncontrolled OS cache; not pure DSP and not an FFmpeg 9.1 baseline). Report class UNRELATED_SMOKE_FIXTURE, return 3, verified_target_measurement=false. Exact fixture input SHA256 62118c276b6cad3f8d192b47ea3dbf837031708e288d5a17885acc29f6625bbd; output decoded PCM8 SHA256 d315bf2173f376744ff01ddfe2a58f544df15f167767061c5e538f2aa98d89b3.
- Release checker against actual root: BLOCKED, no verified gate; R00 PARTIAL, R01 OPEN, no approved locked denominator.

## Independent review

No P0/P1 for the engineering-only continuation. Rereview found findings:
1. Existing object could be owner-writable: reject any write bit; added regression.
2. Late publish conflict can leave uncommitted objects without manifest: explicitly documented and tested, no committed false manifest.
3. Reconcile snapshot classification and strict schema integer type: aligned with checker, negative tests PASS.
4. Collection outcome could be confused with R00 status: separated collection_outcome STAGED/BLOCKED, rc 3/2; regression PASS.
5. The reviewer independently checked Rust fixture math and multiple selected Python tests, reviewed three collector tests plus code. Actual signed reference and Rust not qualified. The positive collection fixture mocks signature/snapshot; does not establish verification.

## Next actionable prerequisite

R00 tooling handles trustworthy local signed inputs now. The remaining substantive requirement is a trusted actual 9.1 release, an exact source-build provenance, full real static/runtime profiles, GnuPG and Rust test environment, independent reviewed denominator. On connected suitable Linux/Windows development host, run the signed source collection and Rust tests using the README; keep 9.1 denominator separate from installed 7.1.6 and avoid substituting smoke values. Only after R00's mandatory requirement is closed can production R01 begin.

This checkpoint contains Rust fixture and engineering tools, not runtime media support.
