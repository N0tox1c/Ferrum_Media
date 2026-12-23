# R01 completion audit — development checkpoint

This is a source-side closure assessment, not an accepted gate or verified
release denominator. Status follows AGENTS.md, architecture §4/§16, the
release gate graph and ADR-011. R00 PARTIAL, R01 OPEN. R02 remains dependent.
The source plan is not execution evidence.

| Requirement | Implemented source (principal modules) | Remaining acceptance gap |
|---|---|---|
| CORE-01 — IDs/descriptors | ids, stream, params, topology, format_desc, stream_contract; bounded language, timed data/timecode role, host/device logical frame descriptor validation | Exact upstream identifier/descriptor inventory still not frozen; timecode parsing/transport and real provider mapping not qualified (later feature gates) |
| CORE-02 — Packet/frame | packet, frame, layout, subtitle, hardware; checked host planes, typed device-frame lease with optional presentation/HDR, packet/PCM bit-preserving transforms | Real provider/host-device integration and complete upstream storage layout inventory not qualified; compilation still required |
| CORE-03 — Ownership | buffer, pool, packet_queue, hardware, resource_telemetry; atomic whole-pool admission, refcounted payload, explicit fence retirement, provider-declared shared device budget and node event API | Real device budget/copy reports and driver completion honesty not verified; abnormal controller + supervisor loss deliberately leaks tokens to avoid premature release; scheduler/allocator integration remains later work |
| CORE-04 — Rational time | time, timeline, time_math, wrap, edit, trim, audio_continuity; explicit cadence-based missing PTS policy | Runtime/import clock mapping, VFR/DTS inference outside policy remain unsupported, differential and runtime evidence missing |
| CORE-05 — Lifecycle and errors | codec, session, cancellation, error, provider; typed media guard, immutable original on rejection, context layers and drain/reset | Actual provider behavior and cancellation/reset under real work unqualified; compiled examples and state tests NOT_RUN |
| CORE-06 — Registry | registry, caps, provider, provenance, options; deterministic selection, typed option schema, name-independent discovery and explicit configuration-dependent probe report | Frozen upstream catalog and actual feature/provider capability inventory/evidence pending; backend declarations are not verification |
| CORE-07 — Metadata | packet, frame, side_semantics, metadata_transform, video_meta, subtitle; explicit audited mutations on actual packet/frame, unknown raw preserved | Normative semantic conversion of the exact full upstream side-data/cache and metadata inventory requires R00 and later format/codec gates; not silently converted |

The full release checker reports R00 PARTIAL, R01 OPEN, zero VERIFIED gates.
These seven rows have substantive reviewed draft code; the table does not
mark them DONE or VERIFIED. No source count or synthetic test fixture is
equivalent to FFmpeg behavior parity.

## Non-waivable prerequisites and concrete handoff

1. Obtain verified official FFmpeg 9.1 signed source/build profile and freeze
   reviewed inventory/capability rows (R00); compatibility lock still has null
   source digest/revision. See reference-fetch/reconciliation tools.
2. Select a machine with trusted installed Rust 1.85.1. Run the existing
   qualification collector against the exact source checked in the Linux
   or Windows source plan. The harness must run all cases, without filtering.
3. Fix compiler, platform, runtime and boundary diagnostics on that candidate;
   regenerate source plans; repeat independent audit with actual evidence.
4. Address any remaining R01 mandatory source contract gaps identified
   against the locked inventory. Do not waive missing evidence or rename a
   test-only backend into a codec. Mark DONE only under the gate/ADR rules.
5. Then R02 is actual end-to-end WAV PCM conversion plus IO/planner/SDK.

## Stabilization checkpoint 13

Known metadata-only provider IDs now give an explicit absent schema/profile
instead of reporting an unknown ID. The abnormal hardware-owner retirement
contract now documents the independently retained executor requirement and
tests both handle-loss orders; it does not pretend the last executor can
recover itself. See R01_PREPARATION_13.md. Applicable test plans refreshed:
Linux 237, Windows 236, all Rust NOT_RUN. The prerequisite and operational
blockers above remain open.

## 2026-12-22 actual Linux qualification update

The prior environment blocker is resolved: official Rust 1.85.1 checksum
verified, installed, and all 237 applicable Rust core tests actually passed
in ten harnesses; independently audited raw evidence in
R01_LINUX_QUALIFICATION_01.md and evidence/R01_LINUX_01.
Windows remains NOT_RUN. The official FFmpeg 9.1 source signature is now
verified, but exact revision, frozen inventory and build-profile acceptance
are not complete. Hardware adapter/shutdown proof remains separate. R01
remains OPEN pending R00 and final requirement comparison; source-plan NOT_RUN
records are historical *plans*, superseded as Linux execution evidence by
this actual run.

| Gate criterion evaluated in the compiled Linux profile | Evidence result |
|---|---|
| CORE-01 descriptor/ID/topology/frame matching contracts | authored cases executed PASS |
| CORE-02 checked packet/frame storage and host/device descriptors | authored cases executed PASS; no actual GPU storage operations |
| CORE-03 host ownership/pool/quota/queue and retirement model | authored cases executed PASS; backend shutdown not physically tested |
| CORE-04 rational timeline, wrap, clock arithmetic | authored cases executed PASS |
| CORE-05 guarded codec state/drain/reset/backpressure/errors | authored cases executed PASS using model backends |
| CORE-06 registry selection, typed options/caps, probe behavior | authored cases executed PASS; real backend inventory pending |
| CORE-07 metadata retention and explicit loss audit | authored cases executed PASS; full upstream semantic mappings later |
| Linux debug and release build with locked dependencies | PASS (237/237 in each run) |
| Exact upstream 9.1 signed source + content-correlated revision | PASS for source provenance; full denominator and platform profiles pending |

No row above overstates its validation scope. Compilation success resolves
the earlier tooling blocker and makes further audited integration possible.
It does not prove exhaustiveness relative to the locked reference or
convert the prerequisite R00 into DONE.
