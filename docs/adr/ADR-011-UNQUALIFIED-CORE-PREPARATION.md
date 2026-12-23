# ADR-011: limited parallel core preparation while R00 external qualification is blocked

Status: PROPOSED / development-only. User requested continuation before connecting a computer (22 December 2026). R00 remains PARTIAL. Gate dependency graph and acceptance rules unchanged.

Scope: dependency-free pure Rust draft core types and local unit tests (time, memory, packet/frame metadata, codec protocol, registry), based on previously designed contracts and independent of exact upstream catalogue. These source changes can be reviewed and iterated before R00, but do not constitute an accepted R01 gate, reference compatibility, production codec, runtime, or R02. Do not mark R01 DONE/VERIFIED or open dependent code slices until R00 has been closed and core qualified. The exact upstream catalogue may require revisions of draft interfaces. No bypass or false PASS.

No new third-party dependencies, unsafe code, setup downloads or platform-specific runtime. Real qualification remains required after connected computer.
