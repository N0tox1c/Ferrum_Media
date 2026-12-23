# R01 development-only preparation, slice 12 — 2026-12-22

Goal: implement missing core contracts preventing DONE. Five Astra 6.2
development agents, separate independent Astra 6.2 reviewer, root integrated
per-node event reporting. R00 PARTIAL / R01 OPEN / R02 OPEN. ADR-011 unchanged.

| Requirement | Source-side additions and fixes |
|---|---|
| CORE-01 | Explicit stream language token, data/timecode role and packet binding without inference; descriptor byte accounting; hardware logical format validation |
| CORE-02/07 | Device video frame with separate opaque lease and no host plane access, validated optional presentation; metadata drop plan applied atomically to actual packet/frame, preserves original records/reasons |
| CORE-03 | Atomic reservation of full CPU pool before payload allocation; independent slot charges; supervised provider-declared device-byte budget; explicit per-node resource reporting categories |
| CORE-04 | Missing PTS policy with explicit rational cadence/anchor/epoch, preserves observed and unknown states, never infers DTS or VFR |
| CORE-05 | Catalog sessions check decoded media kind, mismatch error preserves original input, invalid output poisons epoch; error propagation retains four innermost sites and omitted count |
| CORE-06 | Registry token coherence, name-independent discovery, explicit dynamic probe report separate from static declarations and actual open, stops on hard error without silently falling back |

Device lease budget measures only bytes declared by a trusted provider,
not actual VRAM, and legacy unbudgeted queues remain count-only.
Charge follows token through device loss and recovered controller; abandoned
unsupervised token/charge is deliberately leaked rather than use-after-free.
Production adapter completion, truthful charge, operator/shutdown handling and
actual transfer measurements remain open. Node telemetry is reported by the
operation owner; not automatic interception or global allocation accounting.
Unknown metadata/timecodes retain raw records; no upstream syntax or ABI
parity is implied.

## Evidence and gate status

Source plans: Linux 236 / Windows 235 (one Linux-only test), 10 harnesses.
227 fm-core + 9 foundation = 236 authored Rust tests; 27 new.
Compiler and Cargo absent: all Rust build/runtime checks NOT_RUN.
Python tools 80 total: 79 PASS, one existing GnuPG signing fixture error.
Full release checker exit 1 / BLOCKED / verified_gates=0 /
release_authorized=false. The upstream inventory remains unfrozen.
The closure matrix lists precise remaining requirements and next actions.

Changed Rust sources (SHA-256):

2ab155fdbc175dff1ae2b6cfd5579fde06c1b1dbdfc4e55ce45a95df53feab2a  crates/fm-core/src/buffer.rs
09c7176423fe949fbac31fe14eb0bea96d931033f775c2fb0bf6f616b6926705  crates/fm-core/src/codec.rs
9ab99c678c6ca1b84e2cde225212a88f793a04ad8815ac531e35c596fceab046  crates/fm-core/src/error.rs
fc5696e4d306a89e0e38ab4b1e5fe6e9780d7df51904080c7eb4778fbb3229f7  crates/fm-core/src/frame.rs
8e5f6c174c084bc602fbb38ef4ef31cadf0c2f7ad80646c563d60dc1af99a4cc  crates/fm-core/src/hardware.rs
625598f64afbce8a3c11454beb535ffc81d69d735f6e7b7d075e4a98d932696b  crates/fm-core/src/lib.rs
7ad66e3b4044cf0f0c09a1f8007d6c70dc7704b32607a4f5b264dccca3c35713  crates/fm-core/src/metadata_transform.rs
77f005c3945a25754ad98e8abb6bea03c7e79422fac297ba09b9c73d998c808f  crates/fm-core/src/packet.rs
b3c4abea5d26b89c1313eb203a16f254c424b9a9b8600c600d3f596fc95563fd  crates/fm-core/src/pool.rs
0076f06d14f04fa673e5143194f0bf0c303c59fbec350ee73d2d420bf8faf92d  crates/fm-core/src/provider.rs
39a4b18f122bd776d3bfbfb94a7251cae6ac1aaabafba81393a9003c905ae925  crates/fm-core/src/registry.rs
74d700f41e258add7dcbc300d72bc8b417234e42ee0020c095cce4bdd4e08aca  crates/fm-core/src/resource_telemetry.rs
40721c7e676e69deb431e34253251a7fae913b939e7bfe0d594f46591ea3c1e7  crates/fm-core/src/session.rs
2e245bf06d8295328065152f8924553d19af0ce38a558426ad86283a9db24593  crates/fm-core/src/stream.rs
bb36460a0d3b6ed94591cbf38225b56d5160f5636c8ebd8278d0ff1958593052  crates/fm-core/src/stream_contract.rs
ee61e2a43ab648b100340384003e4e962ff15d6bbde2794e7e24da7b9e27c5da  crates/fm-core/src/subtitle.rs
7595bef1945fb28d9ec2a4a2e6912d4131a83d349580e573759d25f218c925b0  crates/fm-core/src/timeline.rs
1e8a166b860059eb20171299fbefaa26858716687589809acdd381679eecd808  crates/fm-core/src/topology.rs

Independent review: final source plans regenerated identically for both targets;
no new concrete P0/P1/P2 findings in scoped static changes. R01 DONE explicitly
rejected because R00 is not closed and core qualification is not executed.
Known operational limitation remains in final hardware owner+supervisor loss:
resources and charge are retained until process exits. No real GPU measurements.
