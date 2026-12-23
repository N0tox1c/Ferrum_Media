# R01 development-only preparation, slice 11 — 2026-12-22

R00 PARTIAL / R01 OPEN / R02 OPEN. ADR-011 remains in effect.
Five Astra 6.2 development agents in parallel and one independent Astra 6.2
reviewer. This slice joins earlier independent modules through an explicit
test-only contract route instead of inventing codec parity.

| Requirement | Implemented draft |
|---|---|
| CORE-01/02 | Validate decoded frames against stream id/epoch/kind and known typed audio/video parameters; unknown facts impose no defaults |
| CORE-02/03 | Bounded packet FIFO with count and visible byte budgets, original input returned on pressure/error, explicit seal/drain/reset without eviction |
| CORE-04/07 | Exact all-or-nothing conversion of header PTS/DTS/duration to explicit timebase, no rounding or unknown synthesis; raw metadata stays unchanged |
| CORE-02/03/04/07 | Join compatible contiguous audio blocks with explicit pool, per-plane exact lane bytes, preserved origin/timing, rejection of ambiguous annotations |
| CORE-05/06 | Integration via existing guarded decoder/encoder SPI, not automatic availability; no new runtime provider registered |
| CORE-01..07 | Dedicated positive and negative integration tests with an explicit synthetic byte transform backend and required qualification harness |

The packet held-byte budget includes repeated visible payload/annotation
occurrences, not retained backing bytes or RSS. The original memory budget
continues to track payload allocations. Queue occupancy and epoch are local;
no worker, scheduler or I/O is implemented. Header retiming does not
reinterpret arbitrary time values encoded in side data. The caller must
resolve such side-data semantics explicitly before declaring compatibility.

Audio join requires matching format/packing/ordered channel layout/origin,
known contiguous PTS, duration known for both or absent for both and no
annotations requiring merge policy. Inputs remain intact on errors.
Repacking is explicit before output descriptor validation.

## End-to-end contract fixture

Input: two synthetic records [1,10], [2,20], timebase 1/24000 and negative
start. The test-only source backend expands each pair twice; packet
timestamps move exactly to 1/48000. The route checks queue pressure,
decoder pressure, ownership return, decoder drain, stream facts, joins
PCM and repacks to planar bytes [1,1,2,2,10,10,20,20]. The test-only sink
serializes those bytes and header timebase returns to 1/24000. Output PTS
-1, duration 2, DTS unknown. Then reset to newer epoch and reject stale
input; assert memory released. Separate negative test verifies fractional
retime failure, permanent queue quota failure and backend reject do not
consume the packet or partially change header. No real codec/demux/mux
or full pipeline is claimed.

## Actual evidence

200 fm-core + 9 foundation = 209 authored Rust tests, 16 new (3 packet
retime, 4 queue, 3 stream validation, 4 audio join, 2 vertical integration).
Linux 209 / Windows 208, ten source-plan harnesses.
Rust compiler and Cargo unavailable: all Rust build/tests NOT_RUN.
Python tools: 80 total, 79 PASS, one existing GnuPG signing fixture error.
New Python test ensures the integration harness cannot be omitted from
the structural collector outcome. This test is synthetic, not Rust evidence.
Independent mathematical models: 50,000 packet timing Fraction comparisons,
7,168 audio join layout cases. Full release validator exit 1 / BLOCKED /
verified_gates=0 / release_authorized=false. No release gate changed.

Changed code SHA-256:
02ea9bc640c01338a7ad2e20428b6056dbd2e68018676f4ba4294822e1e0d3a8  crates/fm-core/src/packet.rs
d685ce75fa1e903c836b7618dc410a06f2d2a273e1956751b18db83ad8fd01c0  crates/fm-core/src/packet_queue.rs
11dfe4fa7bcf7c9f40e96f864a532c557ddc9ddbcd5e37a1ee7f3b3a1d14d13a  crates/fm-core/src/stream_contract.rs
29dd8fa1b39deeaf97571d7b0745914ea39a6f37ac169c1d9804fc532a9e6771  crates/fm-core/src/audio_join.rs
02ff8995a723012e53bdf38b6e816b9e03d4b36724976a5f739edf8fc4a2f8fa  crates/fm-core/src/lib.rs
30439254656ce782c439fda2df562b16525243ab41c506d194c282237a051533  crates/fm-core/tests/r01_vertical.rs
079093b3ad7de6226a7f3b1f88dad8daf901d0b6a06bed6d38cbf82b55a20edb  tools/qualify_core.py
689ea18780a9a5cf4e80cfd431ce66f04fac48601d835dca16b576875f7a5241  tests/test_qualify_harness.py

Independent reviewer checked the integrated four modules and actual vertical
fixture on recorded hashes, including exact expected byte/timestamp output,
ownership, pool and epoch lifecycle. Independently regenerated source plans
matched both saved JSON plans. No concrete P0/P1/P2 findings in scoped static
review; neither Rust execution nor parity is verified.

## Still open in R01

- Compile/test all exact source and integration harnesses on pinned Rust.
- Validate API/contracts across actual providers; actual hardware surface
  adaptation and process-wide accounting, full upstream metadata semantics
  and additional production format layouts are not yet qualified.
- Complete R00 signed source/build inventory and independent acceptance.
- R02 and later gates remain dependent. No parity denominator is frozen.
