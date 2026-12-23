# ADR-012: isolated preparatory R02 implementation

Status: PROPOSED / development-only. On 23 December 2026 the owner requested
R02 implementation after being informed that R01 is not accepted. Prepare a
standalone draft under drafts/r02, not part of the production workspace or
R01 acceptance test manifest. Use the existing R01 public contracts without
modifying them; independently qualify and migrate the draft only after
R00/R01 are closed. No gate status, dependency, qualification or release
criterion is waived. No later gate is opened.

Initial scope: native RIFF WAV PCM16LE mono/stereo, bounded sequential source
and sink, exact known sample counts, deterministic scalar linear resampling,
shared validated plan and SDK/CLI, explicit partial-output and cancellation
semantics. No external runtime FFmpeg, no claim of general WAV/RF64 or
reference resampler parity. Limitations and test results recorded separately.
