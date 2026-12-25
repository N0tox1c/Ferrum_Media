# R03 Wave65: VC-2 HQ actual decode, Blu-ray LPCM surround, AAC surround, foreign HEVC RExt decode, CC436M BSFs

Bounded native Rust implementation, independently checked with FFmpeg 9.1.
No full R03, API/ABI, all-platform or release acceptance claim.

- VC-2 HQ Dirac native decoder (`native.dirac.decode`) with pinned
  pure-Rust oxideav-dirac 0.0.9. Progressive version2 HQ at 25fps,
  8/10-bit 4:2:0 and 4:2:2, 8-bit 4:4:4. Default matrices,
  symmetric wavelets 0/1/3/4, depths1..4. Strict bounded slice lengths,
  counts and coefficient magnitudes before backend. 40 foreign coded
  pictures, 241 rejects. No LD/inter/fragments/encoder or native carrier.
- Blu-ray LPCM surround D/E: named 3.0/4.0/5.0(side)/5.1(side)/7.0/7.1,
  16/24-bit at 48/96/192kHz, explicit lane maps and odd zero pad.
  33 qualified configuration combinations, 132 grouped exact external
  M2TS packet/PCM comparisons and 420 rejects. 7.1 24-bit explicitly
  excluded (oracle encoder shifts bits). Prior mono/stereo 48+150 pass.
- AAC-LC named 3.0/5.0(back)/5.1(back) at 48kHz no-PNS decoder with
  strict ordered SCE/CPE/LFE IDs and actual LFE. Nine foreign positive
  groups and 27 rejects; min lane SNR130.574dB, max peak2.2911e-7
  (75dB / 0.001 gates). PNS detected/rejected, malformed/timing or
  unsupported encode rejected; reset required after failed decode.
  Six 48k mono/stereo predecessor backend groups byte-identical.
- Three registered HEVC RExt foreign single-IDR decoder profiles
  12-bit 420/444 and 10-bit 422. 16..128 16-aligned, profile4,
  single independent layer/slice, bounded DPB, canonical signed packet
  timing, restricted VUI, no PCM/tiles/WPP/full range/foreign color;
  15 actual independent x265 stream groups and 18 rejects,
  422,656 decoded bytes exact against FFmpeg9.1, includes max geometry
  and UUID prefix SEI. 42210 E remains excluded, no temporal RExt claim.
- Two registered EIA608 <-> SMPTE436M BSFs (exact upstream symbols):
  single 8-bit luma VANC line, minimal CDP, valid field-one odd
  parity, 1..31 triples, eight rates, four wrapping variants, sequence
  wrap. 32 bidirectional groups, 160 packet transforms each direction,
  26 rejects. Exact byte checks against FFmpeg using framecrc/adler32
  and source packet SHA; no full CEA708 services/timecode/multiline/
  field2 or normative rate/count admission claim.

One registry package added, oxideav-dirac 0.0.9 MIT, MSRV1.80; official
non-yanked archive `d5501c3432c5c6af532287e3c7cab27415afcd428dd4866fac588b2a6c254fb9`.
All 61 published regular members verified, 60 exact UTF-8 members
vendored; one binary nonproduct fixture intentionally omitted with
size/hash receipt (no source-media provenance). Already locked
oxideav-core only normal edge. One new package/root edge, prior lock
preserved by exact reverse delta. No new native dependencies.
AAC same-version symphonia-codec-aac 0.5.5 local patch update, exact
pristine archive `4c263845aa86881416849c1729a54c7f55164f8b96111dba59de46849e73a790`,
prior strict diff `bf082a868e3b67e97bc596de467a7d15f9efcd04aaef3912fac0a88b8fe6857b`,
new strict diff `bc2fd647b04310fb6c4bdc51ec6759fcccbf3b14288d9547d6b0d070ac0d7d58`.
Three exact changed files from pristine, machine receipt chained to
Wave64 lock, no lock change attributable to AAC. FFmpeg only external
oracle/fixture tooling, not runtime. Core and prior MP4 clip unchanged.
No general whole-process memory quota, patent clearance or runtime
carrier/container support implied by external oracle transport.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE: debug and release each 666/666 Rust tests,
370/370 checker invocations, 8,062 grouped scenarios + 14,069
separately counted expected rejections = 22,131/22,131 each.
Five new checker invocations: 228 positives and 732 rejects.
Frozen manifest 8,057 paths SHA256
`98be592859f6618b411e3697e3164c19fd3e11bbab76dc4ed9badbb30a6043bc`.
Lock SHA256 `87e2be3ddcef371a6021423396cd5d9d651749b11c96a71fea7473086681cd92`.
Debug candidate `e165f6b4721ee194d1c48d6edf52aaff4a29c93b29311618c7a748ad119b01c0`;
release candidate `062edbc6edf8541d60717d6371a8ffbe347a4dbc1eb3c588907f83c0a0c31440`.
Independent separate debug verifier
`f621b35e0de0b1ec41ad8c4681ad83a1865eed535b2eda6e7d95cfd569f9d4f3`:
666/666 Rust tests, 78 checker invocations (5 new +73 regressions),
1,800 groups +3,814 rejects, manifest all exact pre/post, three
byte-identical catalogs. Provenance: 125 locked registry packages,
11 pristine upstream patch admissions and 236 declared non-product
exclusions. Independent exact Dirac archive membership and sparse
index receipt, reverse lock delta, AAC prior/current zero-fuzz patch
replay, prior Dolby chain, three prior decoded AAC PCM hashes and 63
prior group metrics/packet SHAs exact. Native linkage check only
system libc/libm/libgcc_s, no external media libs. No outstanding
scoped findings.

419 registered codec profiles /303 unique native directions, of which
300 map to observed FFmpeg registrations (+1), 31 parser, 36 BSF (+2).
PSX, CSCD and VBLE encoders native-only extensions. Full R03 OPEN;
full release checker BLOCKED, zero gates verified, no release authorization.
Diagnostic coverage not a complete upstream feature denominator.
[Evidence](evidence/R03_LINUX_WAVE65/).
