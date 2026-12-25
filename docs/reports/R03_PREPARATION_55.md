# R03 Wave55: SMPTE 302M, CLJR encode, lower-rate DTS Core, AVC High, setts BSF

Bounded native Rust implementation, independent FFmpeg 9.1 oracle.
No full R03, API/ABI, all-platform or release acceptance claim.

- Native SMPTE 302M D/E: stereo PCM-only S16LE 48kHz, 1..4096
  frames/packet, bit-reversed AES3 pairs, continuous 192-frame marker
  phase on encode, strict framing/flags and non-PCM sync preamble
  rejection. 36 groups, 56 externally demuxed packets, 282,000 scalar
  samples and coded bytes exact; 72 additional alternate packetizations,
  23 rejects. MPEGTS carrier qualification-only, no native TS mux/demux.
- Native CLJR E: canonical YUV411P8 deterministic nearest-reconstruction
  quantizer, lower-code ties, no FFmpeg dithering-bitstream claim.
  29 groups, 60 rejects; candidate packets exactly match independent
  known answers and FFmpeg decoded raster exactly matches candidate.
  Across 28 synthetic groups/503,160 source samples, native squared
  error 1,830,630 versus FFmpeg-dither 4,124,129 on this corpus;
  maximum luma error 4/chroma 3. Prior CLJR D checks retained; previous
  unsupported-encoder negative replaced with unaligned geometry reject.
- Existing DTS Core raw big-endian D/E expands to 24 and 32kHz alongside
  48kHz, mono/stereo 768 kbit/s bounded 512-sample frames. 20 groups
  (16 native E into native and reference D, 4 separate external E into
  native D), 28 rejects. Minimum source SNR 41.673 dB, cross-read S32
  peak absolute delta 1934 and max relative RMS 4.397e-5. 44.1kHz still
  excluded (fractional wire framing), no DTS-HD or multichannel claim.
- Native AVC High CABAC closed GOP8 I/P E, QP18 8-bit I420, 8x8
  transform enabled in PPS, signed caller PTS/DTS; no B/rate-control.
  Four sequences, 64 frames (54 P,10 IDR); native decoder output equals
  FFmpeg9.1 reconstruction byte-for-byte, 3,871,488 bytes. Worst
  source reconstruction peak10/RMS1.282; six expected rejects.
  Same native H.264 encode direction, no provider or option parity.
- Native setts video BSF: zero-copy integral retiming PTS*K+B, DTS*K+B,
  duration*K on same explicit rational clock, scale 1..16 and signed
  32-bit offset, known signed timestamps and nonnegative duration within
  2^47. 15 video groups (180 packets), exact reference timing/payload/
  key flags, 51 rejects. No generic expression evaluator, clock
  conversion or unknown side data support.

No dependency lock or patch changes. FFmpeg only an external test
oracle; test transport and synthetic fixtures do not assert runtime
container support, patent clearance or whole-process memory quota.
Core and previously qualified MP4-clip slice unchanged.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: debug and release each 611/611 Rust tests,
320/320 checker invocations, 6,505 grouped scenarios + 10,532 separately
counted expected rejections = 17,037/17,037 each. Five new checkers,
104 positive groups and 168 rejects. Frozen manifest 7,828 paths SHA256
`83a24f135f5d1bae187f02443ee237399cdf01fe22f37335359c0812a964363a`.
Lock unchanged `a4d5b960eab28777341c4e92ecd889c6bc66b527c1fefac0ed01d5e46f1fecf4`.
Debug candidate `128cfe9171a4ba58f1d90b936ad7d659b3c814c555aadd24fed56d78d8e6b378`;
release candidate `630927e625448c2176cae58de62833793ebebe57a2a4bdf6b0f55319b40a89ff`.
Independent separate debug verifier
`3af48c0dda757dc6dcc2c77caf6a8e49bc106c9c32d6e282d6753f1c057a2001`:
611/611 tests, 61 checker invocations (5 new +56 regressions),
1,952 positive groups +4,740 expected rejects; exact manifest pre/post,
three byte-identical catalogs. Provenance: 125 pinned registry packages,
10 pristine upstreams/local patches, 235 declared non-product exclusions.
No outstanding scoped findings.

384 registered codec profiles /287 unique native directions, of which
286 map to observed FFmpeg registrations (+3), 25 parser, 31 BSF (+1).
PSX E remains native-only extension. Full R03 OPEN, full release checker
BLOCKED, zero gates verified, no release authorization.
[Evidence](evidence/R03_LINUX_WAVE55/).
