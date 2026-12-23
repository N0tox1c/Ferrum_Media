# R02 native typed vertical route — checkpoint 02

This checkpoint implements and qualifies the **isolated Linux PCM16/WAV
development profile** under ADR-012. The production workspace is untouched.
R00 PARTIAL, R01 OPEN, R02 OPEN. Do not equate this evidence with full
reference parity, or mark formal DONE before prerequisites are accepted.

## Source work

| Requirement | Implemented and exercised in this slice |
|---|---|
| IO-01 | Aligned sequential native PCM read/write blocks up to 4096 bytes; exact RIFF bounds; cooperative errors poison partial I/O; no-clobber staged files and pipe outputs. |
| GRAPH-01 | Resolved typed source/demux/decoder/DSP/encoder/mux/sink plan; distinct input/output StreamDesc, explicit PCM16 format and sample clocks. CLI --explain-plan returns header-only plan and does not open output. |
| RT-01 | Bounded ingress/egress PacketQueue, one slot each; NativeRust Catalog-selected GuardedDecoder and GuardedEncoder; actual Packet → AudioFrame → DSP → AudioFrame → Packet, no direct sample bypass. Drain both guards, exact counters, finite sample scratch and 16 KiB shared charged payload ceiling. |
| DSP-01 | Preserved exact rational linear scalar path; optional Blackman-windowed sinc Bandlimited path with 94% of smaller Nyquist, normalized DC, endpoint extension, exact rational phase/count, lookahead at most 384 input frames, supported downsampling through 16:1. Equal-rate path bit exact; unsupported ratios reject explicitly. |
| CLI-01 | Native commands rffmpeg and rffprobe share SDK entry points: file/pipe, leading-dash/OS paths, validated --resampler, --explain-plan, deadline, metadata opt-in and precommit checks. |
| SDK-01 | Actual probe/validated plan/transcode, typed stream and native provider selection; explicit errors, actual input/output packet counts and shared media-payload budget high-water. |

The provider decodes aligned known-length sample-clock PCM16LE using shared
immutable payload; encoding makes one explicitly budgeted copy. No opaque
annotations are silently converted. Queue admission and provider submission
are bounded. A peak-payload metric is not a process-wide or GPU memory metric.
The graph is the fixed vertical route, not a general filtergraph compiler;
no RF64, unknown-length WAV, multi-stream graphs, other media formats,
channel remixing, dither, device IO or FFmpeg option parity is claimed.
Bandlimited uses scalar f64 with bounded per-frame work; platform floating
implementation may differ within the stated one-LSB kernel tolerance.
No brick-wall filter, universal zero alias, SIMD or libswresample parity claim.
Cancellation checks before and during bounded work; a blocked OS syscall is
not interrupted, no native Ctrl+C handler. Windows/macOS/mobile NOT_RUN.

## Real execution evidence

Rust 1.85.1 Linux x86_64 GNU. Exact source/tool manifest pre/post matches.
* Debug: 52/52 Rust tests, zero failed/ignored/filtered.
* Release: 52/52 Rust tests, zero failed/ignored/filtered.
* Actual rffmpeg/rffprobe binaries in each build: 43/43 CLI checks PASS,
  including multi-block file/pipe, strict metadata loss, malformed/truncated
  input, no-overwrite, deadline, plan no output and resampler selection.
* Actual bandlimited 48→16 kHz quality example with 12000-amplitude tones:
  1 kHz interior output RMS 8485.329369 versus ideal 8485.281374;
  10 kHz alias interior RMS 0 PCM LSB for the selected 1400-frame region.
  Zero is quantized measured silence, not infinite guaranteed attenuation.
  Other independent agent tests used 44.1/48/256 kHz → 16 kHz and additional
  waveform/ring-boundary model cases.
* Actual release candidate and built official reference FFmpeg 9.1:
  2049 mono frames at 44.1 kHz and 3101 stereo at 48 kHz; 8251 scalar
  sample values matched bit-for-bit **in each direction**, across multiple
  typed packet boundaries. Reference LIST/INFO loss required explicit opt-in.
  Identity PCM cross-read proves these formats only, not resampling parity.

Evidence: `evidence/R02_LINUX_02/`, which includes raw tests, build logs,
binary SHA in checker JSON, pre/post source hashes, crossread inputs and
command output. Refer to `drafts/r02/README.md` for current usage.
Exact final release binary SHA256:
* rffmpeg 5a03364e87c3ba839fedb6a22fe0116ea914c2e18146cf720cf142c1818fcf0f
* rffprobe e9641b83887ba35fa727b927f32cfc0c5912f4fe5aa7c1de1a40dcd03d852fe7

Earlier R02_PREPARATION_01.md is historical: its missing typed route and
bandlimited baseline gaps are addressed by this checkpoint. None of the
52 previously qualified R01 source files changed.

## Remaining formal gate work

The actual narrow vertical route meets the exercised Linux contracts; the
upstream inventory/reconciliation still is not frozen, R00 not accepted and
R01 not formally accepted. Therefore the isolated R02 remains outside
production workspace and cannot receive DONE/VERIFIED or open downstream
gates. Once prerequisites are accepted, promote the tested crate with
explicit workspace/lockfile/qualification integration, run target-specific
acceptance, and review exact candidate against the agreed reference profile.

Independent final audit reproduced all 52 test identifiers in both raw logs,
verified all 55 candidate source/manifest/tool hashes before and after the
runs, and independently reran both 43-case CLI checkers with byte-identical
JSON evidence. The 8251 sample values were re-read separately in each
cross-read direction. No new scoped P0–P2 findings. Additional independent
random-access oracle checking 2953 scalar outputs against actual binary
filter results gave zero LSB discrepancy for its cases.
