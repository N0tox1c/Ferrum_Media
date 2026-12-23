# Wave09: H.264, Opus and WebP dependency admission

Development-only Linux x86_64 graph, pinned Rust/Cargo 1.85.1. No production acceptance or patent clearance. The new code is source reuse, not independently authored codec algorithms.

* **rusty_h264=0.17.4** and common, encoder, decoder subcrates exactly 0.17.4.
  All four publisher archive metadata identify revision
  `d4b6c952d30fef0838c3d28355f58bf419eef7ed` of
  https://github.com/remade-with-rust/rusty_h264. The published archives omit
  the standalone license; exact BSD-2-Clause LICENSE at this revision was
  retrieved from raw.githubusercontent.com and retained as
  `RUSTY_H264_LICENSE.txt`, SHA256
  `238db9d6a751f2ba7d6e33edf4a6131d95bc80f3d0f6dadb35e4589956108381`.
  Only feature libm selected; std, asm, global allocator, profile/telemetry
  disabled. The upstream no_std path disables common knob() environment-variable configuration; the std variant was replaced to avoid ambient coding/diagnostic configuration. libm 0.2.16 adds a pinned Rust math dependency. The global-alloc feature would install a process-wide allocator
  and brings in rusty_alloc-api 2.6.0+ (requires Rust 1.88);
  those crates are not locked/shipped. The selected graph has safe_arch/wide
  Rust intrinsics dependencies, but no external H264 library. Build scripts
  of common and encoder only declare cfg flags. We did not independently
  audit every source line against other codec implementations. Source
  declaration and license text are not proof of H.264 patent clearance.
* **opus-rs=0.1.42**, std+heap only, BSD-3-Clause and original libopus
  copyright in COPYING. Published crate SHA256
  `bafbcaf2ed381cdf68ced4ed8d16517de90ffd7424e36f0b9e45d67fbe30b1f9`,
  explicitly compared to the crates.io index. No declared MSRV; its
  published code fails Rust 1.85.1 on six unsigned is_multiple_of calls.
  The admitted local patch replaces these with modulo checks whose
  divisors are constants or validated positive values. Specifically
  enc_frame has an existing zero guard; f2_5 receives an explicit guard;
  frame_count was validated 1..=48 before its CBR division; KISS FFT p
  begins at 4 and its factor search advances through positive candidates.
  Exact diff in `patches/opus-rs.strict.diff`. Upstream source retained
  separately in vendor. No change of codec tables or algorithm profile.
  Unsafe code exists within upstream source; the adapter is separately
  reviewed. The port is not a libopus FFI wrapper.
* **image-webp=0.2.4**, MIT OR Apache-2.0, both original license texts
  included, published SHA256
  `525e9ff3e1a4be2fbea1fdf0e98686a6d98b4d8f937e1bf7402245af1909e8c3`,
  explicitly compared to crates.io index. Its lossless encoder/decoder are
  reused under a limited still-image profile. Local patch before allocation
  of Huffman tree groups rejects more than 64 groups with ImageTooLarge.
  This is a conservative scope limit, not a requirement of WebP generally
  and not a complete security audit. Upstream source retained separately
  and exact one-site diff in `patches/image-webp.strict.diff`.

All new package archives are checked against the exact registry SHA256
(Cargo lock or pre-patch registry version). 13 archives, 740 regular
members exactly accounted for. The previous 84 registry locks are
unchanged; +11 registry locks, and two local patched versions with
separately retained pristine crates (like the historical AAC patch).
No new omission; Wave08's six excluded files remain absent.
Current lock SHA256
`f69caee7dcbe8e8ff551a83933a660d8ba330f6207ad664d8938a11e93f1c86d`.
No source markers indicating a GPL/LGPL file were found in the selected
new codec sources by a targeted search; this is not comprehensive
intellectual-property review. No claims of license compatibility for
other build targets or codec profiles.

Run from drafts/r03:
```sh
python3 dependency-provenance/verify.py
cargo metadata --offline --locked --format-version 1 --filter-platform x86_64-unknown-linux-gnu
cargo check --offline --locked --lib
# Optional archive replay, with originals available locally:
python3 dependency-provenance/verify_wave09_archives.py /path/to/registry/cache/index.crates.io-...
```

Wave09 records per-package checksums, published-file count, licenses,
source/code markers and Linux feature graph. The original source
manifests for Waves07/08 remain as historical evidence. Feature graph
and source admission are not codec behavior or safety qualification.
