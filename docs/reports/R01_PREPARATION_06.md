# R01 development-only preparation, slice 06 — 2026-12-22

Historical slice 06; current scope is R01_PREPARATION_07.md.

R00 PARTIAL / R01 OPEN / R02 OPEN. ADR-011 remains in effect. Five Astra 6.2
directions plus independent reviewer. No new dependencies, actual codecs,
renderers, conversion pipeline, hardware provider or release qualification.

## Implementation and limits

- CORE-02: 36 CPU video storage layouts (22 added), explicit high-bit-depth
  endian layouts and full-resolution alpha planes. Frame validation supports
  four plane spans, including reverse rows and overlap rejection. Existing
  layout tests cover all table entries. These types do not convert pixels.
  Multi-region subtitle cues preserve rectangle order and overlap without
  copying pixels, explicit canvas and aggregate byte limits.
- CORE-04: finite decoded audio trim planning (priming/padding); source and
  audible sample positions separate; unknown trim is not silently zero.
  This does not resample or physically alter AudioFrame.
- CORE-05/06: Catalog now always constructs GuardedDecoder or GuardedEncoder
  from borrowed CodecBackend submissions. Original ownership survives refusal
  or error; accepted input is the only consumed input; finish, EOF, reset and
  epoch rejection remain distinct. Backend must comply with transactional
  borrowed submission and discard contracts. Fixture backends are test-only.
  No real provider registered. This changes the unreleased factory SPI.
- Core qualification collector: schema 2 source-only plan and verification of
  declared harness identity, case names, counts, host cfg and source hashes.
  No fake PASS from a summary alone. Trusted local executables and actual
  compilation are necessary.

## Remaining acceptance blockers

| Contract | Remaining mandatory work |
|---|---|
| CORE-01 | Complete reference-specific track relationships, descriptor and typed stream metadata |
| CORE-02 | Exhaustive reference formats, palettes/mixed subtitle semantics, hardware frame integration |
| CORE-03 | Actual GPU provider and bounded device-wide shutdown/quarantine, memory/RSS and copy telemetry |
| CORE-04 | Reference comparison, full non-unit timeline semantics, timestamp synthesis policies |
| CORE-05 | Real codecs, scheduler and cancellation in provider work, contextual causal trace |
| CORE-06 | Frozen denominator, real provider schemas, dynamic device capabilities and licensed feature evidence |
| CORE-07 | Full typed side-data transformations and wire compatibility |

All must be qualified on an exact candidate; no dependency gate relaxed.
Actual Rust build, tests, formatting/lint and exact signed reference collection
are now a higher priority than adding more uncompiled interfaces.

## Actual evidence and review

134 declared fm-core Rust tests + 9 foundation = 143 (14 new). Target source
plans: Linux 143 and Windows 142 (one explicitly Linux-only foundation case);
nine harnesses including empty binary/doc suites. Both plans are NOT_RUN and
are stored next to this report. All Rust compilation, formatting, Clippy,
and runtime tests NOT_RUN because cargo/rustc unavailable.

Final Python suite: 79 tests, 78 PASS, one existing GnuPG signer-fixture
generation ERROR. 10 scoped qualifier tests passed. Full checker exit 1,
BLOCKED, verified_gates=0, release_authorized=false. No disabled test.
Trim formula independently checked by exhaustive JS enumeration: 159,334
comparisons; not Rust execution. 22 new pixel descriptors checked for
names/component counts/depth in local FFprobe 7.1.6 static catalogue only,
not FFmpeg 9.1 qualification. Cargo manifests/module paths structurally checked.

Independent reviewer found no new concrete Rust P0/P1 by reading source.
Collector P1: matching only test name leaf would accept an incorrect module
prefix. Fixed to compare fully qualified test names inside the target harness
including distinct buffer test modules and integration root; regression
covers wrong prefix with identical leaf and count. Independent re-review
confirmed the fix statically. Scanner covers this checkout's simple module
structure, not arbitrary future Rust ASTs. No runtime test pass claimed.
