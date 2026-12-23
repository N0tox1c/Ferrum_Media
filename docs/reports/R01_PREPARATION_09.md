# R01 development-only preparation, slice 09 — 2026-12-22

R00 PARTIAL / R01 OPEN / R02 OPEN. ADR-011 remains in effect. Two Astra 6.2
development agents and independent Astra 6.2 reviewer.

| Requirement | Implemented draft |
|---|---|
| CORE-02/07 | Explicit opt-in Ferrum-owned FMSD skip-samples v1 annotation: two unsigned 64-bit little-endian per-channel counts and two raw reason bytes |
| CORE-01/06 | Bounded immutable borrowed format/profile metadata with separate read/write declarations and independent transport-seek/timeline-seek concepts |
| CORE-02/06/07 | Integration tests preserve raw packet bytes, timing and original budget ownership and verify format declarations do not make a planned muxer available |

The skip-samples lookup is restricted to the exact namespace/type/version,
does not sniff foreign metadata, returns Absent, TooManyItems, Duplicate,
InvalidLength or Present, and preserves unknown reason codes and raw data.
It does not interpret the existing unnamespaced SkipSamples annotation,
apply sample trimming or establish stream-total bounds. Encoding is the
project's internal draft wire schema, not FFmpeg ABI or format compatibility.

Format hints are bounded strictly sorted lowercase ASCII tokens, plain
suffixes and restricted media types, not a general MIME parser. The format
descriptor is borrowed, not an observed format of a specific file, probe,
runtime registration or proof of media capabilities. Direction declarations
distinguish unknown, unsupported and explicitly declared. No providers
registered by this slice, no IO, codecs, demux/mux implementation or new deps.

## Actual evidence

174 fm-core + 9 foundation = 183 Rust tests authored, 10 new (4 + 4 + 2).
Source-only plans Linux 183 / Windows 182 (one Linux-only test), 9 harnesses.
Rust compiler and Cargo unavailable, all Rust checks NOT_RUN. Python tooling
79 total, 78 PASS, 1 pre-existing GnuPG signing fixture error.
Full release validator: exit 1, BLOCKED, verified_gates=0,
release_authorized=false. No gate changed.

Changed Rust source SHA-256:
ab624ced70d27750e88b54733166eb57cbaab071277bc713ab7359d6c0e377ce  crates/fm-core/src/side_semantics.rs
9df40ee215677669d196e1ec06f802ecf1850e3cefae86f92a608a18d02f008d  crates/fm-core/src/format_desc.rs
cce20adf42178265e31cd0181095520866f7a582a813c2c052580cdcf8ae9cdc  crates/fm-core/src/lib.rs
30d085a09df225fccf6d8225d5baa06cd6749d04fd7c0eece505ac0ec491be63  crates/fm-core/tests/core_contract.rs

Independent static reviewer verified both new modules, exports and both
integration tests on the recorded source hashes. No concrete P0/P1/P2
findings identified within scoped changes. Independently regenerated
source plans matched the saved JSON. Rust NOT_RUN.

## Next

Actual compilation and runtime qualification of the whole workspace take
priority over extending uncompiled interfaces. The signed FFmpeg 9.1
reference inventory also remains unqualified. No dependent gate opened.
