# R03 Wave72: IMA MTF, statistical AAC PNS, AVC High B-pyramid, QuickTime 8BPS, DPX/XWD parsers

Bounded native Rust implementation, independently checked with FFmpeg 9.1.
No full R03, API/ABI, all-platform or release acceptance claim.

- Native Capcom MT Framework IMA ADPCM D, `native.adpcm_ima_mtf.decode`.
  Mono/stereo at22.05/32/44.1/48kHz, persistent per-lane predictor
  and step index, interleaved coded bytes/high-nibble-first, bounded
  4096 bytes/lane, exact clock identity and reset. 48 groups with
  three native packet partitionings per group, 80 reference packets
  and 372,672 PCM scalar samples byte-identical to FFmpeg9.1,
  eight expected rejects. No E or native container.
- Explicit named AAC-LC surround PNS D extended from three clocks
  to eleven indexed clocks 11.025/12/16/22.05/24/32/44.1/48/64/88.2/96
  kHz for all five named layouts. New 96 groups: 80 actual foreign
  PNS groups (8 new clocks × five layouts × two patterns) and
  16 controlled MS PNS normative/divergence vectors; 290 rejects,
  including ten explicit low-clock selection rejections. RMS delta
  <=0.0125796855dB, high-pass<=0.0273353203dB, lag<=0.0053246983,
  coherence<=0.0241585603, LFE exact 75dB/.001 gate. Prior bounds
  unchanged. 7.35/8kHz PNS explicitly excluded: foreign FFmpeg
  encoder could not generate actual PNS on tested fixtures; no-PNS D
  all 13 clocks preserved (150 groups/502 rejects); old PNS 32/105
  regression. Like Wave68, controlled correlated MS normative vector
  is not asserted FFmpeg statistical/waveform parity. No patch update.
- Separate native AVC High CABAC reference B-pyramid encoder
  `rusty_h264.h264.high-cabac-bpyramid-gop7.encode`: progressive
  I420 MB-aligned 16..128 each dimension, 25fps, two/three closed
  GOP7, adaptive 8x8 transform enabled, regular sliding three-ref
  DPB rather than strict x264 MMCO. Six groups/98 frames, 28
  actual reference B, 14 P slices with three active references,
  standalone IDR GOP cross-read exact independent reconstruction,
  34 rejects, peak14/RMS1.906 under unchanged thresholds; actual
  High-vs-Main reconstruction differs by 36,076 sample bytes on
  shared textured raw input. Previous Main profile retained.
- Native QuickTime 8BPS D, 24/32-bit planar PackBits to tight
  RGB24/RGBA8, row table big-endian length and exact width/packet
  extent checks, independent frame, no palette/no-op/padded rows.
  42 groups and 252 rejects; exact FFmpeg9.1 decode including odd
  sizes and 127/128/129/259 row split. No E or native MOV demux.
- DPX V1.0 single-element framing, canonical 1664-byte header,
  both endian, 8/10/12/16bit supported gray/RGB/alpha descriptors,
  no compression/user data. 297 positives and 42 rejects.
  Reference DPX pipe uses explicit frame_size or each file
  independently because default concatenated pipe aggregates; native
  parser derives each frame size from bounded header.
- XWD v7 ZPixmap framing, big-endian metadata, canonical mono/
  gray/palette/truecolor, 1/8/16/24/32 bpp, exact row pitch and
  title/palette extents. 444 positives and 45 rejects; exact
  FFprobe packets. Both parser profiles limited to width and height
  <=4096, total <=32 MiB; no pixel decode claimed through parser.

No new dependency, patch, core or MP4 clip changes; FFmpeg only
external oracle/fixture tooling, not runtime. No full process
memory budget, patent clearance or native carrier support inferred.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: debug and release each 714/714 Rust tests,
408/408 checker invocations, 10,999 grouped scenarios +17,660 separately
counted expected rejections = 28,659/28,659 each.
Five new checker invocations: 933 positive groups and 671 rejects.
Frozen manifest 8,124 paths SHA256
`62720bbebd64f3b83931cf145ab6b50dc37c730b58d730804a500b651cf7b040`.
Lock SHA256 `87e2be3ddcef371a6021423396cd5d9d651749b11c96a71fea7473086681cd92`.
Debug candidate `7138759655c530d5e342b694b0bf0c10445f9b805bd9872aeb7cea7777d2889e`;
release candidate `bce05662a5191e9c717eff01831b5a1cb83ba57cc06aeb78e7ad03d192a0fcf7`.
Independent separate debug verifier
`1812e2c54dbf1b47ed7e99ff1f9b201a0f862ec952c03523c66ce54219d28543`:
714/714 Rust tests, 116 checker invocations (5 new+111 regression),
4,737 groups+7,405 rejects; exact manifest pre/post and three
byte-identical catalogs. Provenance 125 locked registry packages,
11 pristine upstream patch admissions and 236 declared non-product
exclusions; lock/patch/vendor unchanged. No outstanding scoped findings.

443 registered codec profiles/315 unique native directions, of which
311 map to observed FFmpeg registrations (+2), 39 parser (+2), 38 BSF.
PSX, CSCD, VBLE and QOA native-only encoders. Full R03 OPEN;
full release checker BLOCKED, zero gates verified, no release authorization.
Diagnostic coverage is not a complete upstream feature denominator.
[Evidence](evidence/R03_LINUX_WAVE72/).
