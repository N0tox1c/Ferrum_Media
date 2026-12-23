# R01 development-only preparation, slice 10 — 2026-12-22

R00 PARTIAL / R01 OPEN / R02 OPEN. ADR-011 remains in effect.
Two Astra 6.2 development agents, separate independent Astra 6.2 reviewer.

| Requirement | Implemented draft |
|---|---|
| CORE-02/03/07 | Exact AudioFrame storage repacking between interleaved and planar: bit-preserving lanes, no sample conversion, explicit pool on physical transpose, no mutation on error |
| CORE-01/02/04 | Pairwise audio boundary continuity: verify identity, epoch, sample rate, ordered channels, format, packing, declared duration; sample-based or declared duration policy |
| CORE-02/03/04 | Integration example repacks two sequential pooled audio blocks then verifies exact negative-origin/timestamp boundary and lease lifetime |

Identity is a no-op; mono or single-sample packing relabel preserves storage.
Opaque side data blocks layout changes, even when physical bytes would be
unchanged. Existing frame metadata and timing retained in place. Failed
pool checkout leaves original frame unchanged. No hidden buffer allocation,
sample quantization, mixing or resampling. The pool freeze can allocate Arc
owner metadata; this is not a general allocation-free/real-time claim.

Continuity classification uses Euclidean integer/fraction decomposition, no
rounded intermediate endpoint. It distinguishes missing PTS/duration from
zero and never creates timestamps, silence or concatenates audio. Rejects
format/epoch changes and any conflicting declared duration on either frame.
The comparison is exact ordering, not gap sample count.

## Actual evidence

184 fm-core + 9 foundation = 193 authored Rust tests, 10 new (4 + 5 + 1).
Linux 193 / Windows 192 (one Linux-only test), 9 source-plan harnesses.
Rust compiler and Cargo unavailable: Rust build and execution NOT_RUN.
Python tools: 79 tests, 78 PASS, one existing GnuPG signing fixture error.
Full release validator exit 1 / BLOCKED / verified_gates=0 /
release_authorized=false. No release gate changed.

Independent arithmetic models (not Rust execution): root 760 storage
transpose combinations, 50,000 Fraction continuity comparisons; agents
2,072 transpose cycles (177,156 samples) and 25,000 Fraction comparisons.

Changed Rust source SHA-256:
ece1f16f601fc3fe300603c6cb39e8ccdeb1e1508c253bb193d9c2953e58539a  crates/fm-core/src/frame.rs
9164b0778dd1f2dd35020b9ee415ea2e334cc08fe95da07869b3264f3d936ec5  crates/fm-core/src/audio_continuity.rs
b5fc1a4d3bcc83ecb2b005a48110e03394ae1c07689fe8c01ddff7355e55a282  crates/fm-core/src/lib.rs
ca8dc4f280277fe34add38e93a3bdc3242fda4c9ae6c4813a18bc6450614e195  crates/fm-core/tests/core_contract.rs

Independent reviewer checked the integrated files on the recorded hashes,
including the cross-module test, and independently regenerated both matching
source plans. No concrete P0/P1/P2 findings within reviewed scope. This is
static review only.

## Next

Real compilation and tests on pinned Rust toolchain are now the priority.
No upstream denominator yet; signed 9.1 reference inventory and R00/R01
qualification remain outstanding. No dependent gate opened.
