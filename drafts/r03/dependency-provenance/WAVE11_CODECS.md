# Wave11: AV1 decode and FFV1 source admission

Linux x86_64 development profile only, Rust/Cargo 1.85.1. Source reuse;
no external codec runtime, proprietary decoder, or independent algorithm
authorship claim. Prior 104 registry entries, including versions, checksums
and dependency rows, are unchanged. Only the draft's dependency row adds two
local path-patched crates. No additional registry dependencies.

* fabric_av1=0.1.1, exact published crate SHA256
  `2f0f43d6e6ac18baa70fdb0272a36ffe374b65198545b6f5f94e71b7182d9366`
  compared against crates.io index. Safe Rust, no dependencies, edition 2024,
  no declared MSRV. Its original Rust source uses four let-chain expressions
  and unsigned is_multiple_of newer than Rust1.85.1, repaired as nested
  conditions/ordinary modulo with positive geometry divisors (including
  test-only expression). Strict semantic patch additionally verifies entropy
  exit as specified in AV1 §8.2.4, rejects overrun beyond -14 and invalid
  trailing marker/padding. Standalone Rust1.85.1 build and actual reference
  decode evaluated separately by codec agent. Exact unified diff
  `patches/fabric_av1.strict.diff`; upstream bytes retained separately.
  Upstream gives MIT OR Apache-2.0 plus BSD-2-Clause AOM/libaom attribution
  in LICENSE-AV1 and Alliance for Open Media Patent License 1.0 in
  PATENTS-AV1. Preserve all four published license files. Source history
  declared by publisher; no comprehensive third-party IP audit or patent
  clearance. This source is not rav1d, nor a C/libdav1d wrapper.
* codec_ffv1=0.1.0, exact published crate SHA256
  `1b4c79f6d82b0846479d7c652fbf8839266ad2a416f919a6a462ca7227921583`
  compared against crates.io index. MIT license retained verbatim; safe Rust,
  edition 2024, no dependencies and no default feature; v4 experimental
  feature remains disabled. Standalone MSRV build passes. Strict profile
  patch adds bounded v0/v1 coder1 YUV420p8 key-only decode entry, early
  extent/parameter checks before allocation, quantization-table context
  cap, checked signed values, range-decoder EOF read guard (at most one
  implied byte), and explicitly wrapping reconstruction operations.
  Exact diff `patches/codec_ffv1.strict.diff`. Four modified published files;
  original retained separately. Broader upstream profiles not qualified
  by this patch.

Both complete official package archives (72 regular members) accounted
for with exact directory checksum manifests generated directly from
published files. No new exclusions; six old Wave08 excluded items remain
absent. 104 registry lock rows remain and seven separately retained
pristine upstream directory sources for local patches. Current lock:
`5c20b8d21f990973f8b7fdf196085daaa3b51a4d30b29af1973c4afca31f2024`.

Other candidates evaluated without admission: opus-decoder 0.1.1 (MIT
alternative and BSD3 original port notice obtained, compiled Rust1.85.1,
but actual external stereo reconstruction mismatch and ordinary debug
panic reported by codec agent; not shipped/locked). rusty_av1d heavy C-style
API fork and alternative crates investigated but not needed. VP8
reuses existing image-webp; existing opus-rs supports separate bounded
encoder work. Do not equate candidate compilation with behavior or
safety qualification.

From drafts/r03:
```sh
python3 dependency-provenance/verify.py
cargo metadata --offline --locked --format-version 1 --filter-platform x86_64-unknown-linux-gnu
# Optional original archive replay from originals:
python3 dependency-provenance/verify_wave11_archives.py /path/to/registry/cache/index.crates.io-...
```

Actual offline metadata/tree resolution from empty CARGO_HOME succeeds.
Root and codec agents perform full integration tests. These checks are
dependency evidence only, not a production codec or release gate.
