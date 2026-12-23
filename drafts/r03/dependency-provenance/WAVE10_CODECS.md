# Wave10: HEVC, VP9, MP3 and AAC-LC source admission

Linux x86_64 development profile only, Rust/Cargo 1.85.1. Source reuse;
no external codec runtime or independent algorithm authorship claim.
Production acceptance, comprehensive provenance/security review, and
patent/distribution clearance remain separate.

* rusty_h265=0.7.3 + rusty_h265-accel=0.7.3, both exact. Declared Apache-2.0,
  publisher revision 55dd5e3f45ecd5984563b57ec01ea24cc1972790.
  Main crate's LICENSE applies to the upstream workspace; accel README
  confirms Apache-2.0, same revision. Upstream documentation admits HM
  reference-code transcription, including ContextTables.h. Preserve the
  original official HM-16.20 ContextTables.h header notice (ITU/ISO/IEC
  2010–2017 BSD-3-like, with explicit absence of patent grant) at
  HM_BSD_NOTICE.txt. This is supplementary attribution from a known
  official HM version, not a proof of the exact reference version used by
  every upstream file. Source: https://vcgit.hhi.fraunhofer.de/jvet/HM/-/raw/HM-16.20/source/Lib/TLibCommon/ContextTables.h.
  Disable default SIMD and optional bench allocator/profile/tracing features.
  Mandatory accel crate is pinned in no-feature configuration.
  Local HEVC patch in `patches/rusty_h265.strict.diff`: explicit
  incomplete-picture count before missing-CTB concealment; expose unsupported
  VUI display semantics; eliminate ambient environment-driven library
  diagnostics, ablation and filtering switches to preserve defaults.
  Eight files modified; original source retained separately.
  CLI-only upstream binary source is not executed or built by the draft.
* rusty_mp3=1.7.0, exact Apache-2.0 source and separate LICENSE-libm.txt
  (embedded libm-derived Rust math). No package runtime dependencies, and
  env-tuning, lab, profile and telemetry flags disabled. No ambient env
  tuning admitted. Do not equate this reuse with full MP3 parity or patent
  clearance.
* rusty_vp9=0.4.0, exact Apache-2.0 publisher source. No package runtime
  dependencies; env-tuning and telemetry flags disabled. Upstream
  encode/varpart.rs explicitly credits a port from libvpx, so include
  official libvpx v1.15.0 LICENSE and PATENTS in LIBVPX_LICENSE.txt and
  LIBVPX_PATENTS.txt. Source:
  https://github.com/webmproject/libvpx/tree/v1.15.0.
  This is supplementary upstream attribution and does not establish
  particular libvpx revision parity or unrestricted third-party patents.
* rust-motion-aacenc=1.3.0 and rust-motion-media-core=1.3.0 exact.
  Publisher revision 7277aabc44d51789ba3c1f5607fce4894dbb4668.
  AAC encoder declaration (MIT OR Apache-2.0) AND MPL-2.0: the
  Symphonia-derived tables retain the original MPL-2.0 author notice,
  with MPL-2.0.txt in this directory. Other code is used under MIT;
  RUST_MOTION_LICENSE-MIT.txt retrieved from exact publisher revision.
  Apache alternative standalone file was not found at its guessed
  path and is not the selected alternative. Local one-line MSRV shim
  for unstable unsigned is_multiple_of: check positive channel count
  before modulo. Exact diff in `patches/rust-motion-aacenc.strict.diff`.
  No codec table modifications. Media-core brings serde/thiserror;
  neither external native codecs nor an FFmpeg runtime is introduced.

All 11 new published archives, 412 regular members, accounted for with
exact crates.io lock or explicitly verified sparse-index SHA256s.
This wave uses a directory-source manifest generated directly from
all original archive members, not normalized/repacked cargo vendor
output. No new exclusions; the six old Wave08 excluded items remain absent.
104 registry lock rows (95 previous versions and checksums unchanged +9 new; Cargo qualifies three previous thiserror dependency names with the same version because thiserror 1 and 2 now coexist), plus five
pristine upstream directory sources for local patches. Current lock:
`a5da90bd3f143883bd86d139b098ae7d6ef9bb70603b848f336d37a526841392`.
The original HEVC and AAC patched crates' hashes are pinned against the
official registry index even though Cargo.lock selects local paths.
All license texts and supplemental attribution notices are required
alongside retained source. No source marker for GPL/LGPL identified in
targeted new codec header search; this is not comprehensive legal review.

From drafts/r03:
```sh
python3 dependency-provenance/verify.py
cargo metadata --offline --locked --format-version 1 --filter-platform x86_64-unknown-linux-gnu
cargo check --offline --locked --lib
# Optional original archive replay:
python3 dependency-provenance/verify_wave10_archives.py /path/to/registry/cache/index.crates.io-...
```
Observed target dependency features and exact archive receipts are
in `features-wave10.txt`, `registry.json`, `wave10-vendor.json`. These
checks do not establish any broad codec behavioral, security or
release gate qualification.
