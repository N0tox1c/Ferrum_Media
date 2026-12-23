# R03 first native audio codec wave — checkpoint 01

User requested R03 implementation. ADR-013 keeps it in a separate
`drafts/r03` development workspace. Previous R02 checkpoint was restored
byte-for-byte after cloud environment reset (Library ZIP SHA-256
02c78378056bc67b124e144857841d3de1166ac3c1f083215b16c0e41de37769).
R01 and R02 underlying source is unmodified. Rust 1.85.1 and signed FFmpeg
9.1 were reacquired using already established official distribution paths:
archive SHA values rechecked, release signature checked again, native
reference rebuilt with the same build configuration. The rebuilt reference
binary hashes are byte-identical to the previous verified profile:
ffmpeg fa56dcc7542a9926271548d41c536f5579ddbd108549691042ae981e5ff02651;
ffprobe 4449b09ba82a531f50534f712261f196a4afa20f6ccd3d73e34b642d93268154.

## Implemented code and boundaries

| Requirement | First wave actual implementation | Remaining work |
|---|---|---|
| CODEC-01 | Native factories for 7 packed PCM formats, G.711 μ/A-law and IMA ADPCM WAV mono/stereo decode (10 directions); real guarded core sessions | All other decoders and required profiles; optimized kernels |
| CODEC-02 | Native factories for 7 packed PCM formats and G.711 μ/A-law encode (9 directions) | IMA encoder, other encoders/profiles |
| CODEC-03 | Fixed-size packed PCM streaming framing SDK; bounded ADTS AAC-LC parser and explicit EOF/config policy | Other elementary stream parsers; AAC variants |
| CODEC-04 | Executable narrow native aac_adtstoasc BSF registry; exact payload slicing, stateful configuration/epoch selection | Other BSFs and ADTS CRC/PCE/multiple raw blocks/variants |
| CODEC-05 | Not implemented in this audio wave | Video codec profiles |
| CODEC-06 | PCM/U8/S16LE/S16BE/S24LE/S32LE/F32LE/F64LE raw lanes, G.711, IMA WAV D; checked lengths, times, ownership | Remaining PCM and compressed audio formats, gapless/profile evidence |
| CODEC-07 | Not implemented in this wave | Image/subtitle/data |
| CODEC-08 | Exact source correlation of this wave's names to diagnostic source registrations | Whole frozen reference denominator and legacy/specialized implementations |

No runtime FFmpeg dependency. Each PCM provider preserves binary sample
representation and explicit sample clock PTS and duration. G.711's direct
segment conversion scalar public API is preserved; canonical reference
provider uses independently derived nearest reconstruction level with signed
four-count grid and ties away from zero. It was derived from black-box
observed quantization thresholds and decoded level math, not by copying
upstream encoder tables. IMA uses independently tested WAV nibble-group
decoder and separate integer-truncated bit weights aligned to the pinned
9.1 behavior. AAC-LC ADTS parsing and header stripping are not AAC audio
coding. All unsupported scope remains explicit.

## Actual Linux qualification

Rust 1.85.1: **32/32 debug and 32/32 release** actual tests, zero failures,
no ignored or filtered cases; verified source manifest before/after builds.
Executable fixture stdout terminal failure returns nonzero. Separate
native reference-only `check_wave01.py`: **21/21 cases PASS in each
debug and release binary**. Seven PCM codecs tested raw mono/stereo in
both directions with exact bounded byte representation. G.711 actual
native registry encoder: all 131,072 PCM16→code results (65,536 per law)
matched 9.1 byte-for-byte; decoder all 512 code values (256 per law).
An initial IMA differential failed with max errors 17/12 LSB, corrected
and re-run: two mono blocks (1,010 scalars) and two stereo blocks (996
scalars) matched exactly. Additional independent 1,424 IMA blocks covered
all 89 indices and 16 first nibbles, with 12,816 PCM scalar values equal.
Three AAC LC ADTS packets from reference encoder compared to FFmpeg BSF:
ASC 1190 and 597 raw payload bytes matched. This is BSF parity for this
fixture, not AAC encoding/decoding parity.

Raw evidence in `evidence/R03_LINUX_WAVE01/`; initial failures preserved.
Source map `R03_WAVE01_DIAGNOSTIC_COVERAGE.json` maps 19 implemented
audio directions to real source registration identities and two narrow
parser/BSF observations. Source observation counts are 609 decoder, 273
encoder, 69 parser and 57 BSF registrations, not an accepted FULL
denominator (no percentages inferred). Unmapped entries remain OPEN.

Exact binary SHA-256:
- debug 81b071f52fdac3d63be413497d05c7b3c17f75c1c5f50af013525f32f7c83709
- release 415a36e1ac6e70595b19079f5ac0dd25140fad1fca9bc73f50dcb9639b8500d2

Windows, macOS, Android, iOS NOT_RUN. R03 gate OPEN: full mandatory codec
direction/profile, elementary parser and BSF inventory remains large, and
R00/R01/R02 are not formally accepted. No claim of full R03 DONE.

Independent final reviewer verified all 54 source/manifest/tool hashes and
all 32 exact test identifiers in each mode; independently re-ran all 21
reference checks against both hash-verified candidates with byte-identical
JSON. Previously observed driver flush and differential extent-validation
defects were corrected and re-tested. No new scoped P0–P2 findings; no
statement of full R03 acceptance.
