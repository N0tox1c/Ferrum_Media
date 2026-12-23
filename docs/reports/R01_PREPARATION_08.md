# R01 development-only preparation, slice 08 — 2026-12-22

R00 PARTIAL / R01 OPEN / R02 OPEN. ADR-011 remains in effect. Two Astra 6.2
development agents and separate independent Astra 6.2 reviewer. No new
dependencies or external media runtime.

| Requirement | Implemented draft |
|---|---|
| CORE-02/03 | Borrowed finite bit cursor, MSB/LSB order, checked lengths, peek/read/skip, child bit windows and aligned raw byte subviews |
| CORE-01/02/03 | Explicit audio channel permutation by exact speaker identity, no duplicate/drop/mix/synthesis, borrowed sample lanes for all supported sample formats |
| CORE-02/03 | Two integration examples: packet visible subview boundary and original pool lease/PCM order preserved through channel view |

A bit window reserves exactly its extent from its parent, with absolute
positions; truncated/out-of-range reads and failed reservations do not
advance state. Aligned byte views borrow the original allocation. This is
not a codec parser, streaming reader, or optimized SIMD implementation.
Channel mapping requires the identical declared speaker set and exact
source layout; it does not materialize reordered PCM or convert values.

## Actual evidence

164 fm-core + 9 foundation = 173 authored Rust tests, 9 new (4 bit cursor,
3 channel map, 2 integration). Source plan totals Linux 173 / Windows 172
(one Linux-only test), 9 harnesses. Cargo and rustc still unavailable:
all Rust compilation and runtime tests NOT_RUN. Python tooling: 79 tests,
78 PASS, 1 pre-existing GnuPG signing fixture error. Full release validator:
exit 1, BLOCKED, verified_gates=0, release_authorized=false.
Independent Python integer checks of bit extraction: 231,216 comparisons
(root), 41,498 (developer); arithmetic model only, not Rust execution.

Changed Rust sources:
31bf34f84f1bdfa46445fc21d0b2c12108729a82f15fb4e91be14df54de8dfb8  crates/fm-core/src/bit_cursor.rs
4aa9a42fc5b49168f525038197a0475731b86eca49df35b00abadb5fd839f7a1  crates/fm-core/src/channel_map.rs
aea528b956864ad4a5a92f63d650ae9ce65df49c0951fce0e69756edeaada1af  crates/fm-core/src/lib.rs
5115875b9dc5372eb906d81d38ea971f55e57f39a453381353636e95ce1a55c4  crates/fm-core/tests/core_contract.rs

Independent reviewer checked the integrated files and both final integration
examples; no concrete P0/P1/P2 findings within reviewed scope. Both regenerated
source plans matched the saved JSON exactly. Static review only.

## Next

Compile and qualify the exact workspace on a machine with the pinned Rust
toolchain; do not extend dependent R02 until R00/R01 are qualified. Signed
FFmpeg 9.1 source inventory remains unverified. No gate change or release.
