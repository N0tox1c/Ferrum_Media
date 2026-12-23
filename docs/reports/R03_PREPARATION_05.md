# R03 lossless audio, MPEG audio parser, SGI/PCX and MPEG-2 BSF — wave 05

ADR-013 isolated development remains unchanged. R00 PARTIAL; R01/R02/R03
OPEN. No production workspace changes, external runtime FFmpeg dependency,
or gate waiver. Requirements progressed CODEC-01/02/03/04/06/07/08;
no full requirement accepted. CODEC-05 main video coding remains open.

## Executable native additions

- TTA1: lossless 16-bit mono/stereo single-packet D/E; stereo decorrelation,
  fixed predictor, adaptive Rice entropy and hybrid filter in safe Rust,
  CRC32 and strict bitstream extent. At most 65,536 samples/channel,
  512 KiB compressed packet, explicit exact sample-clock PTS/duration.
  A recognized 22-byte TTA1 stream header must match stream parameters
  and CRC; whole-stream nominal frame/terminal length is validated.
  Reject preflight for impossible frame size when whole-stream config
  requires it. No encrypted modes, other bit depths/channel layouts,
  container muxer/demuxer or seek table implementation.
- SGI: one image in Gray8 or RGB24, raw or row-table RLE, exact planar
  bottom-up addressing, canonical packed top-down pixels; encode uses RLE
  only when smaller. Bounded geometry, tables, row decoding; rejects named
  images/nondefault metadata, alpha, high bit depth, colormap.
- PCX: version 5, 8-bit one-plane indexed with required explicit VGA
  palette, or three-plane RGB. Indexed RGB expands actual palette colors;
  Gray8 only allows neutral palette and preserves mapped intensity.
  Bounded RLE and padded planar rows; rejects unsupported geometry,
  other palette modes, unrepresentable origin/DPI/screen hints/trailing data.
- MPEG audio Layer III incremental parser: MPEG-1, 2 and 2.5;
  ordinary non-free-format header validation, arbitrary input splits,
  CBR/VBR, exact coded sample duration and epoch-local sample/byte clock.
  Backpressure, bounded one-frame staging, truncation and discontinuity
  behavior. It never assumes key/random-access frames. Does NOT decode
  MP3, validate CRC or bit reservoir, skip ID3, resynchronize, or implement
  gapless priming/padding. Other MPEG audio layers remain unsupported.
- MPEG-2 dump_extra: actual registry and packet execution for fixed
  Main@Main 4:2:0 sequence header+extension, keyframe or all packets,
  deduplicates exact config prefix, retains typed timing/position/flags.
  Bounded start-code scan requires single picture with coding extension
  and nonempty slice; internal sequence changes and multiple pictures
  rejected. Does not decode MPEG-2 or provide general dump_extra parity.
  Source scanner name dump_extradata maps to published runtime dump_extra.

**48 executable codec directions** (6 new), 4 narrow executable BSFs,
two MPEG/AAC parser subsets plus fixed PCM SDK framing.
Not a frozen denominator or full set of verified upstream rows.

## Actual Linux qualification

Rust 1.85.1 x86_64 GNU, offline --locked. Native fixture catalog 48 rows.
Debug and release each 144/144 tests passed, zero failed/ignored/filtered.
Each profile re-ran all 98 differential cases against pinned FFmpeg 9.1
(21 + 42 + 12 + 10 + 13). Root manifest includes 80 source/manifest/tool hashes.
Final candidate binaries SHA256:
debug fb6d300dcfdc41656ac51e2d207ac8fc946e62132be46053771e4f2e07afcbc9
release 31b287bde946d029af03e341af04872d05bda177ab7807cbc89889049a5fc178

Wave05 root: four SGI/PCX profiles, each across three sizes, both directions;
TTA four exact PCM cases covering 293,290 PCM bytes per direction;
MP3 CBR versions plus VBR compare 76 complete frame boundaries and sample
clock to pinned ffprobe, with fixture generator system FFmpeg 7.1.6 only.
MPEG2 BSF twenty packet-size/SHA comparisons against FFmpeg 9.1 (five
packets, already-prefixed and stripped variants, both frequency modes).
Root comparator tests RGB triplets for native Gray8 PCX against reference
palette RGB expansion; forcing a separate lossy RGB-to-gray transform
through reference swscale gave 124→123 and is not a codec failure.
Reference-to-native exact mapped gray comparison remains enabled.
Reference TTA mux test helper removes unrelated APE metadata via explicit
bitexact metadata-free fixture generation; coded frame size/CRC validated.

Additional independently authored agent tests:
- SGI 60 exact cross-reads (raw and RLE variants, gray/RGB).
- PCX 36 images read by 9.1 and Pillow, 36 reverse, 18 additional
  palette expansion cases; 11 unsupported cases rejected.
- TTA 8 streams / 13 packets / 564,118 PCM bytes per direction,
  including multiple whole frames, terminal short frame, 96kHz bound,
  extremes and noise. The oracle-only helper writes TTA header and seek
  table; this is not product functionality.
- MPEG audio 206 frames, 47,201 payload bytes, 194,112 coded
  samples/channel total, 4 actual streams including VBR. Arbitrary 7-byte
  API and 17-byte fixture feeds, packet sizes, offsets and clocks exact.
- MPEG2 BSF 20 packet sizes/hashes plus 4 full-stream byte comparisons.

Independent findings resolved: TTA whole-stream header probe could advertise
unsupported large frame; MPEG2 BSF only checked a leading changed sequence.
Both fixed, regression tests added. Historical pre-fix logs not mistaken
for current final evidence. No product dependency on reference binaries.

Evidence: evidence/R03_LINUX_WAVE05/ including raw logs and per-agent
receipts; exact candidate source hashes and diagnostic coverage linked
by R03_WAVE05_DIAGNOSTIC_COVERAGE.json. Independent final receipt follows.
Other targets (Windows/macOS/iOS/Android) NOT_RUN.

## Gate conclusion

Wave05 scoped code is complete with Linux evidence. Full R03 is OPEN even
without counting prerequisites: full codec direction/profile, parser,
BSF coverage (including major AVC/HEVC, AV1, AAC, MP3 and subtitle
functionality) does not exist. Source registration counts are diagnostic,
not frozen R00 denominator. Formal check_release remains BLOCKED;
no release authorization, no VERIFIED status. Next waves focus on
mainstream compressed codecs before legacy coverage completion.

Independent final review: all 80 hashes, 14 exit receipts, exact 144 test
IDs in both builds and all 98 differential cases per profile confirmed.
Reviewer separately reran both test binaries and confirmed both repaired P2
findings, including final TTA multi-packet mono/stereo cross-read and MPEG2
positive plus four negative cases. No new scoped P0–P2. See
evidence/R03_LINUX_WAVE05/independent-review.json.
