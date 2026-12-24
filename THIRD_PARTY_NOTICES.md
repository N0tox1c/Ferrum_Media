# License scope and third-party notices

The repository's root Apache-2.0 LICENSE governs Ferrum Media's original code
to the extent that the project has the rights to license it on those terms.
It does not relicense third-party materials.

- The Symphonia crates (0.5.5) and the modified AAC crate retain MPL-2.0.
  See `drafts/r03/dependency-provenance/MPL-2.0.txt`, the vendored sources,
  `drafts/r03/patches/symphonia-codec-aac/FERRUM.md`, and the adjacent patch.
  When distributing executable forms, comply with the applicable MPL
  source-availability and notice requirements.
- Other vendored Rust crates retain their own licenses and copyright notices.
  Their exact versions, checksums, license declarations and notices are
  recorded in `drafts/r03/dependency-provenance/registry.json` and the
  corresponding vendor directories.
- FFmpeg is an independent qualification reference, not a component of the
  Ferrum runtime. Captured reference outputs and other upstream materials
  retain any applicable original rights and terms. See
  https://ffmpeg.org/legal.html and the reference evidence documentation.

This snapshot is engineering work in progress, not an authorized product
release. This notice does not establish a completed provenance, distribution,
codec-patent or legal audit.

## AV1 encoder (Wave08)
- rav1e 0.8.1 is distributed under BSD-2-Clause and retains its upstream LICENSE and PATENTS files. The AOM Patent License 1.0 is reproduced verbatim in `PATENTS-AV1.txt`. Preserve the applicable license and patent notices in source and binary distributions.
- The AV1 encoder is a bounded Rust software profile using the pinned rav1e crate, not an original implementation of the entire AV1 specification, not an FFmpeg wrapper, and not a patent-clearance determination.
- External dav1d used by a separately configured FFmpeg reference binary is only a qualification oracle, not a Ferrum runtime dependency. See the exact profile and provenance in the Wave08 report.

## AVC, Opus and WebP (Wave09)
- rusty_h264, rusty_h264-common, rusty_h264-encoder and rusty_h264-decoder 0.17.4 declare BSD-2-Clause; the standalone upstream license retrieved at the publisher's source revision is preserved at `drafts/r03/dependency-provenance/RUSTY_H264_LICENSE.txt`. Source/provenance qualification is not AVC patent clearance.
- opus-rs 0.1.42 is a Rust port carrying BSD-3-Clause and upstream libopus copyright in `drafts/r03/vendor/opus-rs-0.1.42/COPYING`; the MSRV-patched source and `COPYING` are retained in `drafts/r03/patches/opus-rs`.
- image-webp 0.2.4 retains both MIT and Apache-2.0 licenses in its pristine and patched directories under `drafts/r03`. The local Huffman group cap is a development profile restriction.
- Exact dependency records and patch diffs: `drafts/r03/dependency-provenance/WAVE09_CODECS.md`. These notices do not grant rights beyond the upstream licenses and do not replace codec-patent or distribution review.

## HEVC, VP9, MP3 and AAC-LC (Wave10)
- rusty_h265 and rusty_h265-accel 0.7.3 retain their Apache-2.0 workspace license. The upstream implementation credits HM transcription; the official HM-16.20 BSD notice, including its patent-grant disclaimer, is preserved in `drafts/r03/dependency-provenance/HM_BSD_NOTICE.txt`. The precise HM revision behind all upstream files is not independently established.
- rusty_vp9 0.4.0 retains its Apache-2.0 license and credits libvpx-derived code; `LIBVPX_LICENSE.txt` and `LIBVPX_PATENTS.txt` in the same directory preserve the official libvpx notices. Supplementary attribution is not proof of exact source revision or complete patent clearance.
- rusty_mp3 1.7.0 retains its Apache-2.0 and `LICENSE-libm.txt` notices. Optional environment tuning is disabled.
- rust-motion-aacenc and rust-motion-media-core 1.3.0 retain original source notices; the MIT alternative was selected for the non-MPL code, with `RUST_MOTION_LICENSE-MIT.txt` from the exact published source revision. The Symphonia-derived tables remain MPL-2.0 with source and license text retained; the AAC encoder has a separately recorded Rust 1.85 MSRV patch.
- See `drafts/r03/dependency-provenance/WAVE10_CODECS.md`, exact archive receipts, and strict decoder patches. No claim of independent authorship of reused algorithms, exhaustive provenance audit, or legal/patent clearance.

## AV1 decoder, FFV1, VP8 and Opus (Wave11)
- fabric_av1 0.1.1 is admitted as exact original MIT/Apache-2.0 Rust
  source with AOM-derived LICENSE-AV1 and PATENTS-AV1 retained.
  MSRV and strict entropy-exit changes remain separate documented patches,
  with pristine upstream retained. Attribution does not establish patent clearance.
- codec_ffv1 0.1.0 retains MIT source and license. The bounded FFV1
  profile validation and arithmetic changes are recorded as local patches,
  not a substitute for complete version/bit-depth/multi-slice conformance.
- Direct VP8 decoding reuses the already pinned and attributed
  image-webp 0.2.4 VP8 module; Opus CELT encode and H264 sequence encode
  reuse the Wave09 Rust engines and their original licenses.
- See drafts/r03/dependency-provenance/WAVE11_CODECS.md and original
  archive receipts. No new external native codec runtime, wrapper/ABI
  claim, unrestricted patent grant or full legal/security clearance.

## AC-3 / E-AC-3 and sequence codecs (Wave12)
- oxideav-ac3 0.0.11 and oxideav-core 0.1.41 retain original MIT
  source and license notices, with exact Rust 1.85-compatible dependency
  pins. The local exponent-anchor correction has an exact patch and
  provenance receipt; pristine archive and all original source remain.
  Mono AC-3 encode alone meets the admitted source quality threshold;
  this is not Dolby certification or patent clearance.
- The other new published registry packages retain their original
  MIT/Apache license choices. Five archives are accounted for; upstream
  test-only fixtures and external-oracle source are not product backends.
  See drafts/r03/dependency-provenance/WAVE12_CODECS.md.
- H264 and VP9 sequence profiles reuse the pinned Wave09/Wave10 Rust
  engines; MPEG-1/2 intra-picture coding and AVC framing are newly authored
  Rust scope, not external FFmpeg wrappers. No comprehensive conformance,
  licensing, patent, or security qualification is asserted.

## VP8 sequence decode (Wave13)
- fabric_vp8 0.1.3 is MIT OR Apache-2.0, with its RFC 6386 decoder
  credited to Google under the additional BSD notice in LICENSE-VP8.
  The original PATENTS-VP8, LICENSE-VP8, LICENSE-MIT and LICENSE-APACHE
  ship in drafts/r03/vendor/fabric_vp8-0.1.3. See
  drafts/r03/dependency-provenance/WAVE13_CODECS.md for archive replay.
- jpeg-decoder 0.3.2, The image-rs Developers, MIT OR Apache-2.0:
  original license files in drafts/r03/vendor/jpeg-decoder-0.3.2;
  optional Rayon disabled. Review and qualification scoped to the
  admitted grayscale profile, not all JPEG decoding modes.

## Additional video and PCM profiles (Wave13)
- fabric_vp8 0.1.3 and jpeg-decoder 0.3.2 retained exactly, with original
  MIT/Apache/BSD and VP8 attribution/patent notices as applicable.
  JPEG optional Rayon disabled. The narrow grayscale profile also bounds
  image extent to avoid dependency thread creation on larger rasters.
- HEVC, AV1, AVC CABAC and simple lossy WebP reuse already-pinned engines;
  MPEG1/2 intra decode, PCM wire transforms, PAM and E-AC-3 framing are
  separately authored Rust code. External FFmpeg used only for reference.
  See drafts/r03/dependency-provenance/WAVE13_CODECS.md. No comprehensive
  patent/security or full codec conformance qualification is asserted.

## Mainstream color/high-bit and audio profiles (Wave14)
- jpeg-decoder 0.3.2 now uses a local source patch for opt-in native
  cropped progressive YCbCr planes. The original MIT/Apache license files
  and admitted pristine source are retained unchanged; exact patch and
  provenance in drafts/r03/dependency-provenance/WAVE14_CODECS.md.
- H264 Main/High persistent CABAC and 10-bit AV1 still/sequence profiles
  reuse previously attributed pinned Rust backends. PCM S8/S64, Yamaha
  ADPCM, IMA DK4 and HEVC framing are project-owned Rust implementations.
  No external codec runtime or broad patent/security clearance is claimed.

## Mainstream profile patches (Wave21)
- rusty_h264-decoder 0.17.4 (BSD-2-Clause) uses an exact local source
  patch rejecting gaps and overlapping macroblock coverage in admitted
  multislice pictures. The original source and Wave09 license notice
  remain preserved. No new third-party source package/version.
- fabric_av1 0.1.1 retains original attribution, notices and pinned
  pristine source. Its existing strict patch admits the separately
  qualified Professional chroma/depth profiles, not full AV1 parity.
- Both exact diffs, source identities and local lock transition are
  documented in drafts/r03/dependency-provenance/WAVE21_PATCHES.md;
  no FFmpeg runtime dependency or patent clearance is asserted.

## Mainstream profile patch (Wave23)
- fabric_av1 0.1.1 retains pristine source and existing notices. The
  strict patch additionally admits selected 12-bit Professional
  monochrome sequence headers; the native adapter independently
  qualifies Gray10/Gray12 bounded profiles. No new dependency/version
  or broad AV1 conformance claim. See
  drafts/r03/dependency-provenance/WAVE23_PATCHES.md.
