# R03 Wave73: legacy PCM float, SGIRLE, Dolby/DTS surround, AVC sliding pyramid D, noise and side_data BSFs

Bounded native Rust implementation, independently checked with FFmpeg 9.1.
No full R03, API/ABI, all-platform or release acceptance claim.

- Two native Cool Edit PCM decoder directions: `pcm_f16le` (16.8
  stored float normalized by 2^-15), `pcm_f24le` (24.0 stored float
  normalized by 2^-23). Both finite IEEE Float32 little-endian lanes,
  mono/stereo 22.05/44.1/48/96kHz; 80 groups/23,200 samples exact
  mathematical gold and actual FFmpeg9.1 native WAV format detection,
  22 rejects including nonfinite inputs. WAVE fmt tag1, four-byte
  lanes, coded bits32 +extension=1 (16.8) or bits24 (24.0). External
  fixture format is not a native WAV demux claim. Format descriptions
  from Adobe Audition User Guide, legacy unnormalized 32-bit float
  WAV (https://helpx.adobe.com/tr/audition/desktop/saving-and-exporting/saving-exporting-files1.html).
- Native SGIRLE D, QuickTime rle1 packed RBG323 (3 red,2 blue,3 green)
  flat RLE raster to canonical RGB24, independently converted FFmpeg
  BGR8 oracle output exact. 24 groups and 144 rejects, exhaustive
  256 wire values, cross-row spans and max op lengths, 1×1–640×360;
  additional uncounted 1920×1080 exact. No native MOV demux/E.
- Named AC3/EAC3 3.0 and quad(side) D at32/44.1/48kHz, 48
  groups/240 rejects, min per-lane SNR67.396dB vs threshold40.
  DTS Core 48kHz 5.0(side) D, 1536kbit/s; four groups/six rejects,
  max1581 S32 difference and relative3.1141276e-5, thresholds8192/
  1e-4. Earlier 32kHz 5.0 and surrounding profiles preserved.
  Experimental EAC3 5.1 E failed LFE SNR21.022/20.57dB (<25),
  DTS48k5.0 E noise SNR39.6857 (<40); both encoders excluded,
  reverted source/checkers, no quality thresholds weakened.
- Distinct AVC Main/High normal sliding-reference B-pyramid D
  `rusty_h264.h264.b-pyramid-sliding-gop7.decode`, actual Wave71/72
  native E streams, closed GOP7, 16..128 MB-aligned progressive
  I420 25fps. P unweighted, implicit B, three-reference sliding
  DPB, P retained-count override, no MMCO/list mods. Eight groups/
  140 frames exact independent FFmpeg9.1 pixels and PTS, 40 reference
  B,20 P with actual three active L0 refs, 20 standalone GOPs
  independently cross-read, 104 rejects. Distinct from x264 normal
  DPB4/MMCO, not qualified; prior profiles retained.
- Native deterministic media test `noise` BSF constant byte amount
  and modulo packet-index drop pattern, 32-bit wrapping cumulative
  state incl dropped packets, exact reference 73 groups/10 rejects;
  no general expression VM/time-dependent random modes.
- Native `side_data` filter only remove=skip_samples: preserves
  payload/PTS/DTS/duration/position/flags/unrelated side data and
  order, 12 groups/5 rejects exact AAC/MP4 edit-list reference
  observation. No implicit gapless adjustment/payload rewrite.

No new dependency, patch, core or MP4 clip changes; FFmpeg only
external oracle/fixture tooling, not runtime. No full process
memory budget, patent clearance or native carrier support inferred.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: debug and release each 719/719 Rust tests,
415/415 checker invocations, 11,248 grouped scenarios +18,191 separately
counted expected rejections = 29,439/29,439 each.
Seven new checker invocations: 249 positive groups and 531 rejects.
Frozen manifest 8,134 paths SHA256
`4343dc2e64bf8f9dd8eead9d8e211c7301576b582178e6807590758832bdb96b`.
Lock SHA256 `87e2be3ddcef371a6021423396cd5d9d651749b11c96a71fea7473086681cd92`.
Debug candidate `0e05926462e8d2a805536f2baf8894427e6d2ce09bf5362edb91c70fb972e797`;
release candidate `b4c2cd68535c7a86d8e4959b34e3a508243921126bcf7f3c0ec05867d50356e1`.
Independent separate debug verifier
`dcedea6ff71345da3a271ac691e3c42d9e56d6e4468946197493fd3b1e49b751`:
719/719 Rust tests, 123 checker invocations (7 new+116 regression),
4,986 groups+7,936 rejects; exact manifest pre/post and three
byte-identical catalogs. Provenance 125 locked registry packages,
11 pristine upstream patch admissions and 236 declared non-product
exclusions; lock/patch/vendor unchanged. No outstanding scoped findings.

447 registered codec profiles/318 unique native directions, of which
314 map to observed FFmpeg registrations (+3), 39 parser, 40 BSF (+2).
PSX, CSCD, VBLE and QOA native-only encoders. Full R03 OPEN;
full release checker BLOCKED, zero gates verified, no release authorization.
Diagnostic coverage is not a complete upstream feature denominator.
[Evidence](evidence/R03_LINUX_WAVE73/).
