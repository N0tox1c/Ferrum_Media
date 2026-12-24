# Ferrum Media — isolated R02 preparation

This development-only package is intentionally a separate Cargo workspace.
It references the current unqualified fm-core source and is excluded from
the R01 workspace and its qualification collector. Gates are unchanged.

## Native draft profile

* Classic little-endian RIFF/WAVE PCM16LE, mono/stereo, 1..384000 Hz, known
  declared lengths. No RF64, extended formats, unknown data length or seek.
* Sequential reader validates chunk bounds, format and alignment; exactly one
  declared RIFF member. Bounded skip of JUNK, PAD and LIST/INFO before data.
  Strict loss policy by default; `--allow-metadata-loss` explicitly allows
  these chunks to be discarded. Other unsupported chunks are rejected.
* Scalar exact rational phase linear interpolation (nearest ties away from
  zero, final sample held, ceil output count). This is not a band-limited
  antialiasing resampler or an FFmpeg swresample parity claim.
* Shared JobSpec, checked plan, pipeline API and CLI. Constant working set of
  sample frames, sequential sink backpressure, no queue or thread spawning.
  Cooperative cancellation through the SDK and CLI deadline `--timeout-ms N` (0..86400000); blocked OS calls are not interrupted.
* Canonical 44-byte WAV output with known data length, no seek-back header.
  File targets staged in a private same-parent directory then hard-linked
  only after successful processing/flush/sync, no overwrite. A filesystem
  supporting hard links and a caller-controlled parent are required.
  Pipe output cannot be rolled back. Receipt counts Write-accepted bytes
  (not durable bytes). No crash durability or automatic SIGINT cleanup claim.
* Probe JSON is header-only. It does not assert PCM payload presence.
  CLI accepts a narrow documented grammar, not FFmpeg command compatibility.

## Real qualification (NOT_RUN on the development host)

From this directory, with a trusted installed Rust 1.85.1/toolchain:

```sh
cargo test --locked --offline
cargo build --locked --offline --bins
python3 tools/check_vertical.py --rffmpeg target/debug/rffmpeg --rffprobe target/debug/rffprobe
```

On Windows use the corresponding `.exe` paths. Examples, **not yet executed**:

```sh
rffprobe input.wav
rffmpeg -i input.wav -ar 44100 -c:a pcm_s16le output.wav
rffmpeg -i input.wav -ar 48000 - > output.wav
```

A model-only check, runnable without Rust:

```sh
python3 tools/check_vertical.py
```

This independently constructs WAV fixtures and computes expected rational
scalar sample values. It cannot certify the Rust implementation. Supplying
both candidate CLI paths executes limited file/pipe/metadata and error cases;
it does not approve any release gate.

## Remaining gate work

R00 reference inventory and R01 core qualification remain required. This is
a real narrow native algorithm and IO path in source, not a fully generalized
media engine. It does not yet route through R01 packet/frame/provider
registry and guarded codec sessions, negotiate a general typed graph, or
provide a production-quality band-limited resampler, full probe model or
platform cancellation. A future integration must qualify that actual shared
runtime, then run reference cross-read and agreed numeric/audio quality tests.
No later gate is opened.

## Checkpoint 02: integrated native typed route (supersedes earlier gaps)

The SDK and CLI now use Catalog-selected native PCM16LE codec sessions and
real core Packet/AudioFrame contracts through bounded queues. The direct
sample read/write bypass is removed. Optional `--resampler bandlimited`
enables a normalized windowed-sinc baseline; Linear remains default for
existing scripts. Downsampling greater than 16:1 is rejected by this mode.
`--explain-plan` returns the header-only validated typed route and never
creates the requested output.

Examples (actually qualified on Linux):
```sh
rffmpeg -i input.wav -ar 16000 --resampler bandlimited output.wav
rffmpeg -i input.wav -ar 44100 --resampler bandlimited --explain-plan planned.wav
```

Actual Linux debug/release each passed 52 tests plus 43 real CLI checks;
reference FFmpeg 9.1 also cross-read multi-block PCM16 in both directions.
See ../../docs/reports/R02_PREPARATION_02.md (relative to this folder).
The formal R02 gate is still OPEN; promotion into the production workspace
awaits R00/R01 acceptance. No generalized graph or resampler parity claim.

## Native MP4 clip profile (Linux qualification 01)

Build `cargo build --release --locked --offline --bin rffmpeg` from this
folder. Use `rffmpeg clip -i input.mp4 --start-ms 3200 --duration-ms 20000
--allow-metadata-loss clip.mp4` with a new output file. On Windows the binary
would be `target\release\rffmpeg.exe` after local build (Windows NOT_RUN).

Regular unencrypted non-fragmented MP4, one `avc1` or `hvc1` video and
optional AAC-LC, closed IDR access points, exact sample-table indexing and
simple unit-rate edits; scene/track metadata beyond preserved sample
entries is not guaranteed. Stream-copy compressed samples, rebuild timing
and offsets, retain decoded preroll and postroll with edit-window visibility.
Reject clips overlapping leading empty edits, unsupported GOP/codec/grouping,
multiple video/audio tracks, pipe output and pre-existing destinations.
The output is seekable-file oriented, not network-optimized interleaving.
No runtime FFmpeg. Use the existing staging/no-clobber semantics.

See the repository `docs/reports/MP4_CLIP_PREPARATION_01.md` for exact
qualification, limits and commands. This is not a full R04 or R09 gate.
