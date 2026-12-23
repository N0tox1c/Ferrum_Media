# R01 development-only preparation, slice 03 — 2026-12-22

Historical slice 03; current scope is R01_PREPARATION_04.md.

ADR-011 applies: R00 PARTIAL, R01 OPEN, R02 OPEN. This is native core draft
implementation, not a codec, format decoder, conversion pipeline or released API.
No new dependencies, unsafe code, or upstream parity claim.

Five GPT-6.2-Astra developers produced independent contract changes; sixth
GPT-6.2-Astra reviewed integrated code as a separate reviewer. Root integrated
the new modules, error context, StreamDesc validation and guard integration.

## Implementation and remaining scope

| Requirement | This slice | Still not qualified/implemented |
|---|---|---|
| CORE-01 | Optional typed CodecParams on StreamDesc, validated media kind, coded geometry, rational FPS, audio rate/count/sample layout, profile/level/bitrate; opaque attachments separate from streams | provider-specific parameters, full media metadata, container semantics |
| CORE-02 | AudioFrame raw access and typed interpretation: U8, S16LE/BE, S24LE, S32LE, F32LE, F64LE; planar/interleaved; ordered up to 8 channels | all reference formats, arbitrary ordered layouts, subtitles, full color/ HDR, hardware leases |
| CORE-03 | explicit make_mut_in / make_mut_in_pool COW, zero-copy unique backing, detached visible view on sharing, quota error leaves source and alias intact | dynamic resource management, GPU fences, actual RSS/accounting measurements |
| CORE-04 | unchanged rational time and sample clock | timeline edits, reference qualification |
| CORE-05 | cooperative cancellation scopes, shared immutable terminal reason, inherited monotonic deadline distinct from manual cancellation; checked guard push/pull before provider; error context for protocol/finish/reset | integrated scheduler, provider cancellation during work, deadline-aware blocking IO, full contextual chain |
| CORE-06 | factories receive validated stream parameters via existing config | real provider and reference feature discovery |
| CORE-07 | bounded attachments and opaque metadata; byte totals count variable content including named profile | semantic side-data transforms and complete reference evidence |

Caps are draft intake limits, not standard limits or support claims. A stream may
describe up to 256 channels even though AudioFrame supports at most 8; such facts
must not be treated as an available decoding capability. No sample conversion,
resampling, mixing, or normalization. Speaker positions are explicitly ordered;
no fake remap. New ChannelLayout variant may require updating exhaustive external
matches; StreamOptions gained a field, so unreleased external struct literals
without defaults would need revision. Existing project callers are updated.
COW needs &mut access and the original budget is retained on unique views; target
budget/pool is used only when detaching. Memory limits count payload rather than
allocator overhead; freeze can allocate Arc metadata. Cancellation is polled,
not asynchronous interruption; it returns unconsumed submissions and does not
implicitly drain, reset or turn cancellation into EOF. Context fields preserve
the innermost known location; not a full nested causal trace.
Attachment names and MIME are opaque, not used as paths or trusted content types.
64 attachments, up to 8 MiB each, additionally constrained by 32 MiB logical
container metadata/payload cap. Shared backing still charged by MemoryBudget.

## Actual verification

- Rust toolchain still unavailable: 76 fm-core test declarations + 9 foundation,
  85 total (23 new in this slice), all NOT_RUN. No Rust compile, fmt or Clippy claim.
- Root independently compared 201,960 audio lane offsets against explicit lane
  enumeration, for sample widths 1/2/3/4/8, channels 1..8, frames 1..33,
  both layouts. All matched. This is arithmetic oracle only, not Rust execution.
- Cargo TOML parsed structurally; module paths present and unique.
- Python qualification tooling rerun: 69 tests, 68 PASS, 1 ERROR in GnuPG signer
  fixture generation (exit 2); unchanged blocker. No test disabled.
- Full checker rerun: BLOCKED, verified_gates=0, release_authorized=false.
- Independent static review covered audio addressing/endian/float bits, COW and
  quotas, cancellation and ownership, attachments and stream validation. P2 found
  that not all guard errors carried stage/stream/epoch context; corrected across
  protocol errors, finish and reset, adding one regression test. Reviewed again independently: fix confirmed statically, no new blocker found.

## Files
New: cancellation.rs, params.rs.
Changed: buffer.rs, codec.rs, error.rs, frame.rs, lib.rs, pool.rs, stream.rs,
topology.rs and documentation. No prior implementation files deleted.

Next: actual build and tests on connected computer; obtain verified exact
FFmpeg 9.1 source and inventory before R01 acceptance and R02 implementation.
