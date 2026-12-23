# Wave13 dependency admission: VP8 key and inter picture decoding

The decoder is reused Rust, not a Ferrum-authored algorithm. Exactly
fabric_vp8 0.1.3 builds unmodified with Rust 1.85.1, edition 2024, on
x86_64 Linux. No dependency, build script, proc macro, native-code backend
or runtime FFmpeg. The upstream implementation credits the BSD-licensed
Google reference decoder in RFC 6386; distribution retains LICENSE-VP8
and PATENTS-VP8 as well as LICENSE-MIT and LICENSE-APACHE. This is not
a grant beyond those texts or independent patent clearance.

Original: https://static.crates.io/crates/fabric_vp8/fabric_vp8-0.1.3.crate
Official registry SHA-256: f510daf743a2eadfa774e6dbffe2580ca36f1791a269337cd565389fb8f15c86
The published package has 21 regular files: 20 in vendor, 1 upstream
Cargo.lock in registry-extras. No member omitted, no patch applied.
Upstream excluded its test fixtures from the published archive; do not
infer external sample fidelity from a library build. The independent
sequence qualification provides separate evidence. All 108 prior locked
registry package tables (including their dependency lists and checksums)
are unchanged; 109 now. Existing eight local path patches are unchanged.

Run from drafts/r03 with the downloaded original archive in ARCHIVE_DIR:
    python3 dependency-provenance/verify_wave13_archives.py ARCHIVE_DIR
    cargo tree --locked --offline -e features

## Progressive grayscale JPEG decoding
jpeg-decoder 0.3.2, MIT OR Apache-2.0, original license files retained;
declared MSRV 1.61, Rust 1.85.1 offline build passed. Exact dependency
default-features=false excludes optional Rayon; no extra resolved
transitive package, native source or Cargo native link. Rust SIMD
intrinsics are present in upstream code; archive provenance is
not proof of absence of runtime faults.

Original: https://static.crates.io/crates/jpeg-decoder/jpeg-decoder-0.3.2.crate
Official registry SHA-256: 00810f1d8b74be64b13dbf3db89ac67740615d6c891f0e7b6179326533011a07

All 41 original regular files retained (37 vendor + 4 extras), no patch.
The extras preserve Cargo.lock, .gitignore, CI metadata, rust-toolchain
without applying upstream toolchain-selection policy to Ferrum. Both
Wave13 archives matched 62 files. 110 locked registry rows in total;
all earlier 108 remain unchanged. Actual behavior is qualified separately.
