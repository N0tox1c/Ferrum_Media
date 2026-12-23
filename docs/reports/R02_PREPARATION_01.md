# R02 isolated native vertical slice — checkpoint 01

User requested R02 implementation after the R01 stability review. ADR-012
records isolated source preparation: R00 PARTIAL, R01 OPEN, R02 OPEN. The
production workspace and R01 test manifest are unchanged. No downstream gate
is opened.

| R02 requirement | Concrete draft implementation | Remaining evidence/contract |
|---|---|---|
| IO-01 | Generic Read/Write, bounded RIFF PCM16LE parser/writer, file and stdin/stdout, staged no-overwrite publication | Compiled file/pipe interop, failure/short-write and platform behavior |
| GRAPH-01 | Typed JobSpec, checked immutable single-stream plan, exact sample count/rate/RIFF extent/quotas and explicit metadata loss | General typed graph, provider discovery/caps and explicit packet/frame contracts in integrated path |
| RT-01 | Sequential bounded pull/write, synchronous backpressure, SDK cancellation, CLI cooperative deadline, partial-output receipt | Real execution, interruptible OS IO and integration with typed runtime |
| DSP-01 | Native mono/stereo scalar linear interpolation, exact rational phase through finite source, signed ties-away rounding and end hold | Compiled sample tests, band-limited antialiasing and reference quality/parity evidence |
| CLI-01 | rffmpeg and rffprobe narrow grammar, real shared pipeline calls, header JSON, no silent ignored options | Compiled binaries and CLI/reference cross-read; broader CLI semantics later |
| SDK-01 | Shared probe, validated plan and transcode API with cancellation token and counts | Actual execution and provider/core integration, no full SDK parity |

Scope deliberately limited to classic RIFF PCM16LE known-length mono/stereo.
No external runtime codec or FFmpeg wrapper. Neither probe nor source-plan
outputs imply complete payload or release evidence. Narrow WAV parser itself
implements native PCM16 decoding/encoding; no fake provider. It does not yet
route through R01 Packet/Frame/CodecGuard, which is an integration gap.

Model-only oracle: five canonical independent Python-generated input/output
pairs checked against the wave parser and exact Fraction interpolation.
Two golden fixtures cross-read with installed ffprobe 7.1.6; this was not
a draft binary or the pinned 9.1 reference. Separate model comparison of
18,616 resampled sample lanes found no discrepancy. None of these checks
execute Rust.

Rust toolchain unavailable (cargo exit 127), all Rust checks NOT_RUN.
Check source counts and final hashes below. Actual CLI acceptance helper
requires explicit compiled candidate binaries and validates samples, file vs
pipe output, JSON contents, no overwrite, malformed/truncated source,
metadata opt-in and deadline behavior. It never approves release.

## Handoff

See drafts/r02/README.md. Run separate offline build and tests on trusted
Rust 1.85.1; resolve compile/runtime failures, integrate proven core
contracts, qualify actual reference profile, then acceptance. Do not copy
this draft into production or relax prerequisites merely to set DONE.

Final static independent review: the initially inconsistent WAV rate cap,
weak JSON oracle assertions, and missing CLI deadline were corrected and
re-reviewed; no new scoped P0–P2 findings. This is not a compiler or
runtime review. There are 30 new authored Rust tests; one is Unix-only. Production R01 source plans for both targets
still compare byte-for-byte identical.

Authored test count (not executed): 30

- src/bin/rffmpeg.rs: 0
- src/bin/rffprobe.rs: 0
- src/cli.rs: 8
- src/dsp.rs: 4
- src/lib.rs: 0
- src/pipeline.rs: 5
- src/plan.rs: 5
- src/wav.rs: 8

Source SHA-256:

43e64c6c76477d24257fc388a6b4fe01c67093f9c1a0c8893c5b52da498fc6af  drafts/r02/src/bin/rffmpeg.rs
c7946316cbbdcb172c01fb49987986bebefb18d6a11c76ed47201d7b6b55145b  drafts/r02/src/bin/rffprobe.rs
d24df925699ca7182d41a39994ca3e5c1b16d1f0977b477ee291f53f604b65fa  drafts/r02/src/cli.rs
b875a16cbdcd13d771cbbe4f8efaa5878f6758c9f70e4e8078b6e2d57a10dfa4  drafts/r02/src/dsp.rs
14699d6a1e466edfeed83755bfd39255af596f85d5060af91f0f132f7638973b  drafts/r02/src/lib.rs
1213da281b395b8d481e51efff92762002ae29598ecbca071ba438e387806fb0  drafts/r02/src/pipeline.rs
53805929cc5aa58e1bef690ccc9ff5164d224ce34f9c12adde31fba4d1433c39  drafts/r02/src/plan.rs
b90597fa251963bbdc3cb7898ea5f91adbcda986b1917e6eadafff130f398ba1  drafts/r02/src/wav.rs
8895c37092d0cb06f06d867ee69bcd828d16a6e14c584ec78aff6933a1dc3477  drafts/r02/Cargo.toml
c3afbfce842cac2b7ed59e26fa403a9ca641e6746edf313cfd2711521355b04f  drafts/r02/Cargo.lock
34635410c4e461f2c57a525ca5b9b769a43ddb88b5d194a3d28416af659e8ad4  drafts/r02/tools/check_vertical.py

## Subsequent actual Linux execution

Using the verified installed Rust 1.85.1, 30/30 tests passed, both draft
binaries built, and the independent CLI checker ran against them and passed
34/34 checks (see evidence/R02_LINUX_01/vertical.json and raw logs). No source
fixes were needed. This is native narrow profile execution evidence only;
not a 9.1 parity comparison nor R02 acceptance. Windows NOT_RUN. The prior
NOT_RUN description above is historical. R02 remains OPEN.

## FFmpeg 9.1 independent native PCM cross-read

The actual reference FFmpeg 9.1 command-line binaries built from the pinned
signed source were used only as test oracles. Two same-rate PCM16 cases
(44.1 kHz mono 73 frames; 48 kHz stereo 211 frames) cross-read in both
directions; 495 scalar sample values in each direction were bit-identical.
FFmpeg's LIST/INFO ancillary chunk was rejected by the draft under the
default strict policy, then converted only on explicit metadata-loss opt-in.
Probe values matched. This is actual native WAV interoperability for the
narrow identity profile, not resampling or broader FFmpeg parity.
Raw fixture/check records are under evidence/R02_FFMPEG91_CROSSREAD_01;
report SHA-256 9481b304e1fc5314b2c7e774b3e0566f0e61be0d9d2ec240c3acc9759390ae02.
