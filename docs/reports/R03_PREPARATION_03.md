# R03 compressed image/audio wave 03

The previous wave02 checkpoint was restored byte-for-byte after cloud reset
(ZIP SHA-256 c44d1aa73522fcca7f597eb21c6a1159006e2209126c56b01c3608956c6e37dd).
ADR-013 isolated development remains unchanged. R00 PARTIAL, R01/R02/R03
OPEN. No production dependency, source copy from upstream, or runtime
FFmpeg invocation added.

## Native implementation

- **DEFLATE/zlib**: independently implemented RFC1950/1951 single-member
  stored, fixed and dynamic Huffman inflation; canonical code validation,
  bounded history/overlap, exact expected output size and Adler32.
  Encoder uses bounded greedy LZ77 with fixed Huffman or stored fallback
  if smaller. No external runtime zlib or unsafe code. Independent
  Python zlib: 252 byte-exact bidirectional streams, including multiblock
  streams and window/strategy variation.
- **PNG**: native Gray8/RGB24/RGBA8 8-bit noninterlaced encode/decode,
  exact signature, CRC32/chunk order/IDAT/extent, all five scanline filters,
  checked image limits. Only non-physical explicit square-pixel pHYs
  (unit zero, identical positive X/Y) admitted; unsupported metadata,
  palette, interlace, high depth and physical-density semantics reject.
  Pillow supplemental oracle 60 bidirectional comparisons, and separate
  maximum admitted 4096x4096 Gray8 pixel check.
- **FLAC**: NativeRust typed frame decode/encode mono/stereo PCM16.
  Decoder supports constant, verbatim, fixed order 0..4, LPC order 1..32,
  Rice 4/5/escape with partition handling, stereo decorrelation, wasted
  bits, exact CRC8/CRC16 and bounded sample recovery. Encoder chooses
  constant/verbatim/fixed prediction with exact bit costs, Rice-coded
  residuals and independent stereo. Both require explicit sample-clock
  timing; variable-block last sample must be inside 36-bit limit. This
  is frame coding, not complete FLAC container/STREAMINFO metadata handling.
- **IMA ADPCM WAV Encode**: native lossy mono/stereo 4-bit complete block
  encoder with explicit alignment, predictor/step selection, saturation
  and WAV channel-group order, guarded provider and budget. Decoder
  cross-read equality means two decoders agree, not a lossless original
  round-trip or equal compressed data from two different encoders.

Five additional executable codec directions (PNG D/E, FLAC D/E, IMA
WAV E), making **34 executable audio/video/image codec directions**.
DEFLATE is a shared algorithm, not another codec registration.
Prior codec families, parsers and BSF waves retained and regression-tested.

## Actual Linux qualification and reference profiles

Official Rust 1.85.1 reacquired with expected SHA. Official signed FFmpeg
9.1 source reacquired and verified; baseline rebuild byte-identical:
ffmpeg fa56dcc7542a9926271548d41c536f5579ddbd108549691042ae981e5ff02651,
ffprobe 4449b09ba82a531f50534f712261f196a4afa20f6ccd3d73e34b642d93268154.

PNG was disabled in that no-autodetect base profile (CONFIG_ZLIB=0).
For PNG only, a separate diagnostic reference from the same signed source
was natively built with system zlib 1.3.1, no asm, no autodetect, no network,
no ffplay, restricted codecs/protocols/filters. Exact configure added:
`--disable-everything --enable-zlib --enable-ffmpeg --enable-ffprobe
--enable-encoder=png,rawvideo --enable-decoder=png,rawvideo
--enable-muxer=image2pipe,rawvideo --enable-demuxer=image2pipe,png_pipe,rawvideo
--enable-parser=png --enable-protocol=file,pipe
--enable-filter=buffer,buffersink,format,null,scale`.
Reference binary PNG ffmpeg SHA-256
5669c5ca7d6a3143a68f44ea261c2f0e5c19a1d2cb6d9484f28df5c5901b491a.
This is explicitly not the base profile denominator; the native PNG
codec does not link system zlib.

Initial PNG oracle used unspecified aspect ratio. FFmpeg emitted pHYs
(0,1,unit0); the strict PNG profile refused it rather than silently
normalizing an unsupported ratio. Initial three failures preserved in
`differential-current.json`. Final fixture explicitly requested square
pixels with `-aspect width:height` producing valid pHYs 1,1,unit0;
native decoder and policy were not weakened. The positive profile
cross-read therefore applies to legitimate square pixels only.

Actual final debug and release each:
- **90/90 Rust tests**, zero failed/ignored/filtered.
- **75/75 reference differential cases**: prior 21+42, new 12 incl PNG
  cross-read Gray/RGB/RGBA on three sizes, FLAC constant/ramp/tone mono
  and stereo both directions, 4096-frame high-compression multiblock
  stereo FLAC with actual LPC first subframe types 43/43/41/43 and
  subsequent nonzero PTS, IMA encoder decoded by both decoders.
- Independent extra FLAC: reference→Ferrum 24 packets/eight files,
  50,028 PCM bytes exact including forced LPC/noise; Ferrum→both decoders
  96 frames/12 streams, 99,450 PCM16 samples exact, six sample rates.
  The root checker also exercises frame-number, duration and bounded
  exact output. IMA lossy RMS in two 249-frame fixture tones measured
  85.07 and 87.74 PCM16 counts, both reference-decoded output streams
  equal Ferrum decoded streams. Not a universal quality guarantee.
- Exact final binary SHA256:
  debug 84cee609cd14f0d0a6d66c7d150bb8faacb5b4d4df28e5d1a191f4971b17fb3e
  release e0ed65f690b83908b715e6eb9e2fec2d0f9dd63bf03df873d049dca7efc7dc48.

Logs, source manifest, both reference hashes, intermediate and final
differential outputs under evidence/R03_LINUX_WAVE03/. Current typed
core source unmodified. Window dictionary, PNG metadata/interlace,
FLAC other bit depths/channels/container and additional ADPCM variants
remain open. R03-WAVE03 diagnostic source map is not an accepted
denominator. R03 formal and full implementation are still OPEN, even
without prerequisite acceptance.

Independent final reviewer verified all 68 source/manifest/tool hashes
and repeated both actual 90-case test binaries, exact names and logs.
Both candidate SHA and all reference binary pins verified; all six
debug/release wave reports show 21+42+12 PASS. The 36-bit variable
sample span defect was corrected and its boundary test passed. Independent
PNG fixtures reproduced both profile rejection and exact known-square
pixel conversion. No new scoped P0–P2 findings; no full R03 claim.

To avoid recompiling the reference after an environment reset, a separate
private reference-only tools checkpoint and corresponding signed source
archive are retained. The checkpoint is deliberately not in the Ferrum
source archive or runtime. Oracle bundle SHA256
0d297eaced2f57b89ed7f9e3e01930ddc7ffb26e98f7d7790fc9ebe51560b795.
Before reuse verify archive and all executable SHA-256 against its
manifest and the prior accepted build receipts; use only for testing.
