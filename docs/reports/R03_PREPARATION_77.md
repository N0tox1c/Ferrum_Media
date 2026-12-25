# R03 Wave77: Xbox IMA, Matrox M101, weighted multireference HEVC B-pyramid, DTS surround, HDR/JPEG XL parsers

Bounded native Rust implementation, independently checked with FFmpeg 9.1.
No full R03, API/ABI, all-platform or release acceptance claim.

- Native Xbox IMA ADPCM D, mono/stereo22.05/24/32/44.1/48kHz,
  36-byte/channel block LE16 anchor emitted, u8 index/reserved,
  eight interleaved chunks of four bytes/lane, low-first nibble,
  single-product IMA recurrence, last upper nibble unused to emit
  exactly64 frames. 80 groups/129 reference packets/2265 blocks/
  208,320 PCM scalar samples exact, 15 rejects. Actual synthetic
  tagged0x0069 WAVE extensible channel mask with forced external
  decoder because demux historical tag maps to IMA-WAV, no native
  WAVE demux/E claim.
- Native Matrox M101 D progressive 8bit unpacked YUYV to
  YUV422P8 and 10bit split lane group16 to YUV422P10LE.
  Required canonical 24-byte LE descriptor and explicit checked
  stride, no field reorder/interlace. 84 groups/504 rejects,
  exact samples incl narrow/partial groups, padding,720×480;
  uncounted 10-bit1920×1080 with row padding exact. No native
  carrier/E.
- Two actual HEVC Main/Main10 weighted multireference B-pyramid
  D providers (`rusty_h265.hevc.main-b-pyramid-weighted.decode`
  and `rusty_h265.hevc.main10-b-pyramid-weighted.decode`), two B
  between anchors, coded reference B2 and nonref leaf, actual
  ref1/2/3 x265 foreign streams. Six groups/84 frames including52
  B,26 reference B; 42 weighted B slices with >1 active
  reference, up to three; 48 P and157 B nonzero luma terms, six
  P and20 B chroma terms. Exact independent I420/I42010LE+PTS;
  242,229 reconstructed 10-bit B samples have nonzero low two bits;
  60 rejects. No temporal Main10 E claim.
- Native DTS 3.0 AMODE5 E/D 24/32/48kHz 1536kbit/s,
  native-generated wire cross-read independent FFmpeg; actual
  external DCA encoder emits AMODE2 stereo on requested 3.0,
  explicitly rejected (not asserted foreign 3.0 encoder parity).
  Actual 5.1(side)32kHz E with LFE, 24kHz5.1 foreign D.
  E checker17 groups/35 rejects, D checker4/6, worst 3.0 source
  impulse41.2589dB/noise64.5308dB; 5.1 full-band worst
 41.5261dB impulse/noise57.97795dB; LFE53Hz26.05849dB (>25).
  Native crossread peaks<=1896 S32, relative<=4.89954e-5.
  24kHz 5.1 E failed LFE24.05956dB<25 and excluded, 48kHz5.0
  E untouched. Previous DTS E/D profiles preserved.
- Radiance HDR canonical #?RADIANCE RGBE parser, -Y/+X
  geometry, old flat rows width<8 and component-plane RLE scanlines
  width8..4096, checked incremental extent. 49 groups/33 rejects.
  Alternate #?RGBE magic excluded following reference aggregation
  discrepancy; no RGB conversion/repeat markers/arbitrary orientation.
- JPEG XL container framing, canonical signature/ftyp/finite
  one jxlc box only, raw codestream signature validation, no
  entropy decode, fragmented jxlp, metadata boxes or asserted
  image geometry (unknown). 126 groups/27 rejects, exact
  FFprobe9.1 packet framing, synthetic local libjxl generator
  external test-only, independent raw bytes. No native codec D.

No dependency, patch, core or MP4 clip changes; FFmpeg only
external oracle/fixture tooling, not runtime. No full process
memory budget, patent clearance or native carrier support inferred.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: debug and release each 746/746 Rust tests,
440/440 checker invocations, 12,484 grouped scenarios +21,767 separately
counted expected rejections = 34,251/34,251 each.
Six new checker invocations: 366 positive groups and 680 rejects.
Frozen manifest 8,178 paths SHA256
`822cf4102f5e8c642562e899d6d8ab9a28d206e41addf0d9afabd585c3145e91`.
Lock SHA256 `87e2be3ddcef371a6021423396cd5d9d651749b11c96a71fea7473086681cd92`.
Debug candidate `4286fa7b2b501a2b045e02f213785e18cbb8134aaa094b2cc7485e411e41089f`;
release candidate `b63b803079886dd58a778e6ab7b2993c06bde124ef4eba6ecbe66a294aca066a`.
Independent separate debug verifier
`bfad1b9c1260ee93f216a0cd11790ec97f99cd81b99fe8d1c7738880e96c9f6a`:
746/746 Rust tests, 148 checker invocations (6 new+142 regression),
6,222 groups+11,512 rejects; exact manifest pre/post and three
byte-identical catalogs. Provenance 125 locked registry packages,
11 pristine upstream patch admissions and 236 declared non-product
exclusions; lock/patch/vendor unchanged. No outstanding scoped findings.

463 registered codec profiles/329 unique native directions, of which
325 map to observed FFmpeg registrations (+2), 43 parser (+2), 42 BSF.
PSX, CSCD, VBLE and QOA native-only encoders. Full R03 OPEN;
full release checker BLOCKED, zero gates verified, no release authorization.
Diagnostic coverage is not a complete upstream feature denominator.
[Evidence](evidence/R03_LINUX_WAVE77/).
