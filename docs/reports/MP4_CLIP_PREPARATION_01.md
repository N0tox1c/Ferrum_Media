# MP4 clip preparation 01: native stream copy with edit-window presentation

R04 FMT-01..06 and CLI-03/06 subset, not formal acceptance, no release authorization.
The Rust1.85.1 isolated R02 draft CLI is a real usable narrow Linux profile;
FFmpeg9.1/ffprobe are external reference only and are not linked or run by it.

- Native seekable non-fragmented ISO BMFF index: bounded boxes and moov,
  track headers, stsd, simple unit-rate elst, stts/stsc/stsz/stco/co64/ctts/stss,
  checked sample extents in mdat, no overlap, data references/encryption
  rejected. One avc1/hvc1 track, optional AAC-LC; verify actual length-prefixed
  IDR access points, reject in-band parameter sets and unsupported open GOP.
  AAC roll -1 mapping only, sdtp consistency, identity matrix. No arbitrary
  sample groups, fragmented or external media inputs.
- Checked rational presentation planner: requested start and duration,
  preceding actual IDR and complete GOP postroll copied with edit visibility,
  one preceding AAC packet where available; reject gaps/overlaps, unsupported
  clock mapping, insufficient source and leading empty edit overlap. After
  an initial empty edit, ordinary requested interval can be supported.
- Native output ftyp/moov/mdat, co64, exact stsd, rebuilt time/size/chunk/
  composition/sync tables, v1 movie/track/edit headers, 64KiB copy buffer;
  one contiguous chunk per retained track. Output is seekable-file oriented.
- CLI explicit metadata-loss consent and reporting, private same-parent stage,
  no-clobber hard link publish after successful write/sync. No pipes or
  --timeout-ms in this profile. No clip re-encoding or partial arbitrary frame
  accuracy promise; exact synthetic visible window demonstrated below.

```sh
cd drafts/r02
cargo build --release --locked --offline --bin rffmpeg
./target/release/rffmpeg clip -i input.mp4 --start-ms 3200 --duration-ms 20000 --allow-metadata-loss clip.mp4
```

## Evidence

PASS_BOUNDED_LINUX_MP4_CLIP. Both debug/release 63/63 Rust tests, five
20.000s positive profiles and eight expected rejects. Positive cases AVC
no B, AVC B3, HEVC B2 hvc1 closed GOP, AVC signed CTTS v1, delayed AAC
source with request after initial empty edit. Each starts at requested movie
3200ms with preceding copied 2000ms sync, 550 video+939 AAC copied samples
exact contiguous hashes and relative raw DTS/CTS/durations/flags. Exactly 500
visible decoded video frames match source trim, 960,000 decoded audio
sample frames at 48kHz per clip. No general bitexact decoded AAC waveform
claim; codec state and PNS may affect waveform near a cut. Leading-empty
edit overlap rejected: FFmpeg reference otherwise reported 20.004667s with
an initial audio gap despite exact movie edit duration. Four ordinary and
one after-gap clips passed strict 20.000s verification.

WAV regression 43/43 each debug/release. Independent review 63/63 tests,
eight synthetic positive clips including independent 20s non-key trim,
715 visible video frame hashes, 2193 copied packets, 1,260,960 decoded AAC
sample frames, 14 rejects and eight no-clobber
replays. No scoped blocker. Product source pre/post hashes match independent
review and full 61-path manifest:
`95dd861391c6851d11c1b60904826b2829644585043da2e93679b9b4051383b5`.
Debug and independent binary SHA `29f68c1676559fb20fa32f591470b7373341425040135339e9952d15fb565cb4`;
release `8b1121c393524786d338bb5aaeb49afbfe1e1b53d43c3ce547b06b3bab3dcf37`.
No new dependencies. Full release checker BLOCKED, R00 PARTIAL and
R01–R12 OPEN, Windows/macOS/mobile NOT_RUN.
 [Raw evidence](evidence/MP4_CLIP_LINUX_01/).
