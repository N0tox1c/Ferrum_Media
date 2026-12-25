# MP4 clip Windows x64 MSVC qualification preparation

R04 FMT-01..06 and CLI-03/06 subset, PLAT-01 Windows x64 MSVC smoke only.
This file describes the qualification procedure; it is not acceptance
evidence by itself. Full release and R03 remain OPEN. Until actual GitHub
Windows runner evidence and pinned external cross-read are recorded,
Windows runtime is NOT_RUN.

The native R02 draft MP4 cutter already passed a bounded Linux
[qualification](MP4_CLIP_PREPARATION_01.md). This procedure tests the
same source on a standard Windows x64 runner without adding FFmpeg
runtime, linking, dependencies, or changing the native clip behavior.

## Frozen fixtures and execution

Five deterministic synthetic input files are reconstructed from
`drafts/r02/fixtures/windows-mp4-smoke/*.mp4.b64`. The manifest binds
decoded byte counts and SHA256, requested 3.2s → 23.2s visible window,
and independently measured Linux reference outcomes. Source material
is testsrc2 and deterministic seeded white noise, not recorded media.
Generator SHA256 `51ed6e2755d9e0a99607670e0783784be02bde417c933e7fc41ec5693b450983`.
Manifest SHA256 `44d314e8d4790b4efcde74f2e8a6b8b6b8092d59d3ef14d3aa785b35089757f3`.
Profiles: AVC/AAC no B, AVC/AAC B3, hvc1 HEVC/AAC closed IDR B2,
AVC signed CTTS v1 and delayed AAC (requested interval after gap).

The workflow pins the exact triggering checkout and Rust 1.85.1
x86_64-pc-windows-msvc; locked offline R02 debug/release tests and native
release `rffmpeg.exe` build. The smoke harness executes the actual
binary in local NTFS through Cyrillic and space-containing paths,
checks all five outputs, metadata acknowledgement, source preservation,
no-overwrite replays, same file and real hardlink identity, malformed
input, invalid time ranges, overlap with an initial empty edit, and no
staging leftovers. All failures remain failures; Windows status is
never inferred from the Linux harness.

Download the exact workflow artifact, inspect its run revision,
environment, test logs, binary/header and fixture/receipt/output hashes.
The existing pinned Linux FFmpeg9.1/ffprobe are external reference only.
The independent cross-read must confirm exact movie edit duration,
selected contiguous packet hashes, relative PTS/DTS/durations/flags,
500 displayed decoded video frames exactly matching each source trim,
and 960,000 decoded AAC sample frames per channel per 20s clip.
No AAC waveform parity claim. Retain the proven executable as an
unsigned bounded preview only; no public tag or release authorization.

The permitted scope remains unencrypted seekable nonfragmented MP4 with
one avc1/hvc1 actual closed-IDR track and optional AAC-LC. Explicit
`--allow-metadata-loss` required. No partial arbitrary-frame re-encode,
open GOP/fragmented MP4, broad metadata preservation, real-device
playback, pipeline-wide Windows support or release-ready claim.

## Linux preflight (not Windows execution)

Both pinned Linux debug/release R02 builds and 63/63 tests each
passed; WAV 43 checks and original MP4 five positive/eight negative
checks each passed. The new synthetic harness independently passed
five positives and fourteen negatives on Linux, output hashes matching
the frozen fixture manifest. The test executable, source and destination
paths include spaces and Cyrillic. Actual Windows MSVC execution and
cross-read remain pending. [Preflight evidence](evidence/MP4_CLIP_WINDOWS_PREPARATION_01/).
