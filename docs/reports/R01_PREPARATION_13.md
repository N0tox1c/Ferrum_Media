# R01 stabilization — checkpoint 13

Five development agents reviewed the seven CORE contracts, followed by a
separate independent reviewer. No new feature scope or dependency was opened.

* CORE-06: known metadata-only declarations now return `Ok(None)` from the
  option-schema and capability-profile queries. Unknown IDs still return
  `Unsupported`. Regression assertions include all declaration states.
* CORE-03: documented the required independently retained, backend-appropriate
  retirement executor and shutdown sequence. Added a regression case for both
  orders of final controller/supervisor loss after device loss: owner, pending
  token and declared byte charge must remain retained. This deliberately
  fail-closed behavior is not a solution to process-lifetime resource loss.
  A live trusted adapter, executor and terminal completion evidence remain
  required to retire resources; dropping a handle cannot establish completion.
* Other CORE scopes: no concrete additional defect was demonstrated in the
  scoped static recheck. Arithmetic and layout model comparisons do not run
  compiled Rust.

## Qualification

The Linux and Windows source plans identify 237 and 236 applicable authored
tests respectively in 10 harnesses. Cargo/rustc/rustdoc absent; Rust NOT_RUN.
Python qualification/reference tooling: 79 PASS, one GnuPG signing-fixture
setup error (80 cases). Full release checker reports BLOCKED, exit 1, zero
VERIFIED gates, release_authorized=false.

R00 remains PARTIAL; exact FFmpeg 9.1 signed source, build and frozen inventory
are not verified. R01 remains OPEN; R02 remains OPEN. ADR-011 unchanged.
Next action: connect a computer with trusted Rust 1.85.1; execute the
qualification collector described in README, fix actual compiler/test failures,
qualify the signed reference and inventory, and repeat gate acceptance.

Changed source SHA-256:
9b10c284711049313cb85c56629521c1eae72ee2ad98531e5ed6f9ca7edcc180  crates/fm-core/src/provider.rs
47af111f7e1492cb190ebbc34d0de32e15e5242b97a0979d1b03d6eb3398fe66  crates/fm-core/src/hardware.rs

Independent review: both final hashes inspected, no new concrete P0–P2
findings in these scoped edits; Linux and Windows plans reproduced exactly.
The child test isolates intentional retention from the parent test process.
DONE was not accepted: R00, compilation/runtime and real hardware shutdown
proof remain missing. Hardware support must not be declared operational.
