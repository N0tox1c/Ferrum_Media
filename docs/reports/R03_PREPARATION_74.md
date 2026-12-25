# R03 Wave74: RADP/XMD ADPCM, Autodesk AASC, x264 normal B-pyramid D, EAC3 surround E, G729/FFV1 parsers

Bounded native Rust implementation, independently checked with FFmpeg 9.1.
No full R03, API/ABI, all-platform or release acceptance claim.

- Native Radical RADP `native.adpcm_ima_rad.decode`, mono/stereo
  22.05/24/32/44.1/48kHz, 20-byte/channel blocks, LE signed16
  index then sample per lane, 16 interleaved byte rows low-first,
  32 frames. 70 groups/2,930 genuine synthetic RSD4RADP packets/
  132,480 scalar PCM samples exact external oracle, three native
  partitionings and 15 rejects. No RSD demux or E.
- Native Konami XMD `native.adpcm_xmd.decode`, mono/stereo
  22.05/24/32/44.1/48kHz, 21-byte/channel blocks, two signed16
  anchors emitted first, LE16 scale, 15 low-first nibble bytes,
  independent signed recurrence with i16 wrapping, full scale
  range, 32 frames per block. 60 groups/2,240 blocks/99,680 PCM
  samples exact external oracle and 13 rejects. No native carrier/E.
- Autodesk AASC D, AASC FourCC only 24-bit BGR, raw bottom-up
  4-byte stride or complete intra byte-run/literal RLE,
  validated EOL/EOP and exact row extents. 35 groups/210 rejects
  incl odd rows, 255-byte literals/repeats, nonzero raw pad, last
  EOP with/without EOL; additional uncounted 1920×1080 exact
  external BGR24. No AAS4/palette/16bit/temporal delta/AVI demux/E.
- Distinct AVC Main/High actual independent x264 normal DPB4 B-pyramid
  D `rusty_h264.h264.b-pyramid-normal-dpb4.decode`: eight groups,
  158 exact external I420 frames/PTS, 42 actual reference B of86 B,
  26 reference-B paired MMCO sets=52 MMCO1, two terminal P single
  MMCO1, 36 actual P L0 reorder syntax. 88 rejects incl strict/
  no-pyramid/weighted/wider scope. Prior strict and native sliding3
  profiles retained; no arbitrary foreign B-pyramid generalization.
- Native E-AC-3 5.1(side), 32kHz 672kbit/s, named six-block AHT
  encode with prefiltered LFE. Preserve all seven legal LFE MDCT
  coefficients instead of the upstream two-bin heuristic, which
  materially reduced valid low-band overlap loss. Five groups
  and 35 rejects; source min active lane25.941dB (threshold25),
  LFE53Hz35.099–37.428dB vs prior21.022, native/external crossread
  min41.29dB (threshold40), 1kHz LFE stopband36.6512dB,
  near-silent LFE cross peak4.10268e-5. No asserted 120Hz brickwall.
  48kHz 5.1 E native crossread failed36.315/35.307dB, AC3
  surround E chirp13.958/17.948dB and DTS5.0 E noise39.746<40;
  all excluded, no quality thresholds weakened.
- G729 parser fixed 8/10-byte 10ms storage frames, explicitly
  6400/8000bps, mono8kHz exact80-sample clock/positions, 112
  groups/22 rejects. No RTP/SID/DTX/speech decode.
- FFV1 v3 picture framing parser, packet-aligned caller-negotiated
  1..64 slices and EC0/1, reverse 24-bit slice extents and actual
  EC1 CRC/error_status, initial range-coded key flag, preserves
  packet clocks/metadata. 60 groups/12 rejects across five slice
  counts, EC0/1, Rice/range, five-picture GOP actual external decode;
  no entropy decode, slice geometry or extradata parser.

Same-version oxideav-ac3 0.0.11 patch update: official archive
SHA256 `efb5f931133bf47e30ed9d809ae1cc6b2c95f5643a73b39fc75fffc0329184be`,
immutable Wave60 diff `711ea1b30b7637ff4f49d071878e3740d4c38cf599f3e2dbadacf2c51874cf79`,
immutable Wave64 diff `6c494da9f7d3bf1c98f9c38fafa640c67e51e4293357b5e85be85d370afc3452`,
current diff `1ab105a1c789274488a1fe0f5c4a6202059d632829b0e62a17d0a36325a8ce98`.
Only EAC3 encoder src/eac3/encoder.rs changed relative Wave64
(SHA `2e8857b1a9a30197dd880842fa8cf8d7a51efbab1779b4717658fc3f8679819a`).
AC3 source unchanged, old receipts preserved, machine exact pristine
patch chain and lock proof. No new dependency, core or MP4 clip
changes. FFmpeg only external oracle/fixture tooling, not runtime.
No full process memory budget, patent clearance or native carrier
support inferred.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: debug and release each 727/727 Rust tests,
422/422 checker invocations, 11,598 grouped scenarios +18,586 separately
counted expected rejections = 30,184/30,184 each.
Seven new checker invocations: 350 positive groups and 395 rejects.
Frozen manifest 8,149 paths SHA256
`029071b41f88fdbe10919c1800003b159d2e662fa290fa83d140cdf4e98a6cdd`.
Lock SHA256 `87e2be3ddcef371a6021423396cd5d9d651749b11c96a71fea7473086681cd92`.
Debug candidate `cd71919aa856b724bf935f624bc89c34a6ff8e6eec7cf22be26fa772512a1d26`;
release candidate `5f10ea223269e9f54dc2e80a336e6cf90d7103edf0c74b93030d67659802bfd9`.
Independent separate debug verifier
`ea89c91a6fb19838c89be6ef3c3764ca4ed4e6a42fa8e35f7ad3d95f270e2edf`:
727/727 Rust tests, 130 checker invocations (7 new+123 regression),
5,336 groups+8,331 rejects; exact manifest pre/post and three
byte-identical catalogs. Provenance 125 locked registry packages,
11 pristine upstream patch admissions and 236 declared non-product
exclusions; Wave60/Wave64/Wave74 Dolby exact zero-offset/fuzz
pristine replay (full source tree checked), lock unchanged.
No outstanding scoped findings.

451 registered codec profiles/321 unique native directions, of which
317 map to observed FFmpeg registrations (+3), 41 parser (+2), 40 BSF.
PSX, CSCD, VBLE and QOA native-only encoders. Full R03 OPEN;
full release checker BLOCKED, zero gates verified, no release authorization.
Diagnostic coverage is not a complete upstream feature denominator.
[Evidence](evidence/R03_LINUX_WAVE74/).
