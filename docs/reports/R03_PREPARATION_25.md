# R03 Wave25 — mainstream elementary-stream parsers and bitstream filters

Full R03 remains **OPEN**. Linux bounded isolated draft qualification only.

## Implementation scope

This slice deliberately concentrates on mainstream parsing and packet
transforms rather than additional obscure image codecs. The executable
typed ParserCatalog now enumerates 13 narrow parser registrations and
returns concrete parser types; the separate BsfCatalog enumerates nine
narrow BSF registrations. The codec registry remains unchanged at 194
profiles and 183 distinct codec directions.

- AV1 streaming sized low-overhead OBU base-layer temporal delimiter
  access units, one visible I/P or reduced still Frame OBU, immutable
  sequence config. Ten real libaom/native rav1e cases across Main8,
  Main10, High8, Professional12 and reduced still, eight chunk sizes,
  68 pictures/123,417 payload bytes exact reference positions, key
  flags and hashes. Eleven rejects; no full entropy/header conformance.
- MPEG4 Part2 elementary byte-aligned rectangular progressive VOL
  object types 1/17 and coded-order I/P/B VOP (bounded exact VOL
  stability); H263 baseline standard dimensions byte-aligned PSC I/P
  only. Six real clips and 47 packets, five chunk widths each, exact
  offsets, sizes, payload and decoded reference frame types/geometry,
  ten negatives. No inferred PTS/DTS/duration, recovery or decoder.
- DTS Core incremental aligned BE16 framing, nine sample rates,
  mono/stereo/quad(side)/5.0(side)/5.1(side), 512 coded samples per
  frame, four chunk sizes. 45 reference groups, exact bytes and
  positions, sample-count clock from explicit anchor, eight rejects.
  No DTS decode, CRC/HD or XLL extension, 14-bit/LE not admitted.
- VP8/VP9 caller-delimited packet prefix parsers: six real IVF groups,
  54 packets, 29,186 bytes exact along with position and derived key
  classification, six rejects. Caller packet/flags/timing preserved;
  no raw elementary extent derivation, splitting or reordering.
- Opus caller-delimited parser of packet framing codes 0..3,
  nonempty bounded frames, CBR divisibility, VBR lengths, padding,
  120ms duration cap, derived coded samples separate from caller
  PTS/duration. 26 real/repacketized groups, 62 genuine SILK/hybrid/CELT
  packets, nine negatives. Packet shared and metadata/timing retained;
  no DTX/multistream/decode.
- AVC/HEVC extract_extradata keep/remove modes for single-slice base-layer
  Annex-B AU, ordered complete SPS/PPS or VPS/SPS/PPS, leading AUD/SEI,
  emits codec configuration side data. Eight groups (AUD present/absent,
  keep/remove, AVC/HEVC), 56 packet payload hashes/67,904 bytes and
  24 side-data hashes/1,476 bytes exact; 16 malformed rejects.
- Generic chomp trailing zero-byte stripping (including empty result),
  exact-prefix MPEG2 remove_extra key/all, 15 reference groups (seven
  chomp, eight remove_extra × seven packets), 63 packet comparisons,
  13,520 output bytes exact. Side data strict; metadata/timing retained.
  Diagnostic source symbol remove_extradata maps to remove_extra runtime
  name; no general extradata semantics claim.
- AV1 metadata temporal delimiter only, canonical low-overhead
  self-contained one-frame TU, sequence+frame OBU, optional initial TD.
  24 reference groups (four independent libaom stills, TD present/
  absent × pass/insert/remove), 10,722 output bytes exact framehash
  compared. No other AV1 metadata, Annex B or scalability claim.

No dependency/license change (108 registry-locked packages and 10
local patches retained and verified); no core changes. FFmpeg only oracle.

## Final Linux qualification

PASS_BOUNDED_LINUX_SCOPE; R03 remains OPEN. Both final offline builds
(Rust 1.85.1, x86_64 Linux) passed 411/411 Rust tests and all 147
differential checker invocations: 1,665 grouped scenarios and 663
separately counted rejection checks, 2,328 total per profile. No
failures. Source freeze: 6,365 paths, manifest SHA-256
`69fdaf4f148fca34926264885f2be5dd0dbd8d783c43028ad51bfafd77766619`.
Candidate binary SHA-256 (debug):
`8f03efba8ffb7eadde8cce72f3021af6eb210c44da5a153480be08572d0e20df`;
release:
`1bef56943177d4b832974fa96b2c4a9407e7b5d441acc9739e1a5a6aa90d896f`.

Independent reviewer: separate debug build
`6e25b85fd80c78c6ae2a3ec86b13c0706fe9527dd0e8fd478eb35790b8bf2524`,
411/411 tests and 21 checker invocations (285 grouped + 84 separately
counted); source manifest before/after, dependency provenance, and all
three runtime catalogs matched. No open review findings. Evidence:
[Linux qualification logs](evidence/R03_LINUX_WAVE25/).

194 codec registrations / 183 distinct codec directions unchanged;
13 parser registrations (+7) and 9 BSF registrations (+4). Registration
is bounded implementation evidence, not full upstream parity. The
full release checker reports BLOCKED, zero verified gates, release not
authorized. No new runtime FFmpeg dependency. Other targets not run.
