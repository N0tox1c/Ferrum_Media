# R01 development-only preparation, slice 04 — 2026-12-22

Historical slice 04; current scope is R01_PREPARATION_05.md.

ADR-011 still governs: R00 PARTIAL, R01 OPEN, R02 OPEN. This draft is not a
production media engine or reference-compatible release. No new dependencies,
unsafe code, real codecs, demuxers, renderers, driver providers or R02 changes.

Five GPT-6.2-Astra developers produced separate modules; independent sixth
reviewed the integrated actual source. The root integrated Frame subtitle and
presentation contracts, budgeted subtitle text, option snapshot registration,
TrackId and cross-module tests.

## Contract progress

| Requirement | This slice | Still required |
|---|---|---|
| CORE-01 | explicit optional TrackId (no inference from StreamId) | full track relationships and format-specific semantics |
| CORE-02 | subtitle UTF-8/straight RGBA8/explicit clear, shared payload, bounded bitmap geometry; video presentation metadata | multiple subtitle regions/palette codecs, renderer, full formats and hardware frame integration |
| CORE-03 | bounded post-use hardware retirement ledger, trusted provider observation, no retire until fence and last lease | actual devices and GPU submissions, provider-specific synchronization, abandoned-owner resource accounting and recovery |
| CORE-04 | exact unit-rate monotone edit mapping, discrete half-open spans, output and source epochs, gaps/unknown distinct | non-unit speeds, repeated/reordered source segments, timestamp wrap, duration mapping of frames and reference acceptance |
| CORE-05 | unchanged guarded codec lifecycle with existing cancellation | actual codec implementations and scheduler |
| CORE-06 | validated typed int/bool/enum/rational options, defaults vs explicit, immutable schema snapshot copied at registration, rejects mismatches before probe/open | actual provider schemas for all reference rows and runtime caps |
| CORE-07 | typed aspect/scan/orientation, chroma and alpha, mastering primaries/luminance, content light, text markup labels; known values never substituted for unknown | complete semantic transformation rules, wire mapping, dynamic HDR and reference evidence |

## Limits and safety boundary

Subtitle payload max 256 KiB UTF-8 text or 8 MiB bitmap; text is validated and
stored in SharedBytes under explicit MemoryBudget. Cloning carries a shared
allocation, not a string copy. A bitmap provides only visible rows, no alignment
padding. Markup is data, never executed. No subtitle decoder, URI lookup or
rendering. Frame::Subtitle adds a variant to an unreleased enum.

Video presentation metadata is not conversion, tone mapping, display processing,
or on-wire HDR compatibility. Internal luminance uses 1/10000 cd/m² both limits,
xy units 1/50000; backend adapters must explicitly convert units/sentinels.
Reference limits aren't established by these internal types.

Option schemas are compiled-in static descriptions, up to 64 keys and 32
choices; only snapshots matching the registered provider schema are passed into
probe. Default values resolved explicitly, no type coercions or fallback to an
unrelated provider. No actual provider installed.

The hardware module is a *post-use ownership ledger* for a single externally
owned nonresetting timeline. No GPU device is opened or mapped; no raw pointers,
no actual surface allocation and no hardware Frame variant. A trusted provider
must register actual ownership before submission and supply a final fence covering
all uses of that resource. Leases are opaque and cannot authorize later GPU jobs.
Loss/timeout/nonmonotonic observations never prove quiescence. Last consumer
and completion are both required before retirement; only explicit poll retires
pending resources. Abandoning a queue with pending tokens retains/leaks tokens and
owner deliberately rather than releasing potentially in-use driver objects.
This is a fail-closed draft policy and production blocker: no global bounded
quarantine/recovery, actual provider protocol or safe shutdown proof yet.
No claim of lock-free, asynchronous, device-loss recovery or GPU functionality. One owner token must have a strictly increasing fence; an adapter groups resources under a single owning batch token if they share one fence.

## Evidence

- Prior Python tools rerun: 69 total, 68 PASS, 1 ERROR in GnuPG signer fixture
  generation (gpg --quick-generate-key exit 2). No tests disabled.
- Root independent Python oracle: 44,334 forward/reverse edit lookups over
  deterministic random lists and discrete enumerated points, all matched.
  Algorithm check only, not Rust execution.
- Cargo TOML structurally parsed; module paths present, unique. No build.
- Full checker: exit 1, BLOCKED, verified_gates=0, release_authorized=false.
- Current Rust definitions: 101 fm-core and 9 foundation = 110 tests,
  25 new this slice. All NOT_RUN; cargo/rustc unavailable.
- Independent static reviewer found no P0/P1. P2: admission permitted reuse of the same fence number before polling. Changed to strictly increasing per token, authored regression for repeated fence rejection. Independent re-review confirmed correction statically.

## File delta
New: subtitle.rs, video_meta.rs, edit.rs, options.rs, hardware.rs.
Changed: frame.rs, provider.rs, stream.rs, ids.rs, lib.rs,
tests/core_contract.rs and documentation. No previous source removed.

Next: actual Rust build and tests on connected computer, fix real compile and
runtime errors, obtain/reference-lock signed FFmpeg 9.1, then qualify R00 / R01.
