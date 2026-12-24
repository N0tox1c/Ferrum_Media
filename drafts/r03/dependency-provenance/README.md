# R03 wave 07 dependency evidence (development profile only)

**Current Wave12 graph:** See [AC-3/E-AC-3 source admission](WAVE12_CODECS.md).

**Previous Wave11 graph:** See [AV1 decode and FFV1 admission](WAVE11_CODECS.md). Previous waves below are historical.

**Current Wave10 graph:** See [HEVC, VP9, MP3 and AAC-LC admission](WAVE10_CODECS.md). Previous waves below are historical.

**Current Wave09 graph:** See [H.264, Opus and WebP admission](WAVE09_CODECS.md). Previous waves below are historical.

**Current graph:** Wave08 adds a pinned scalar AV1 encoder. See [Wave08 admission](WAVE08_AV1.md) for the updated manifest, toolchain check, exclusions and license notes. The original Wave07 evidence below is historical.

The draft uses Rust implementations from Symphonia, not an FFmpeg wrapper. Four direct Symphonia dependencies are pinned to 0.5.5; the MP bundle builds mp1, mp2, mp3 only. Symphonia optional FFT/SIMD backends are off. Besides local fm-core, encoding_rs 0.8.35 is pinned to keep Symphonia's metadata dependency compatible with Rust 1.85.1. The registry resolver initially picked 0.8.44 (MSRV 1.88); that graph is not shipped or used. features.txt gives the resolved Cargo feature tree.

Acquisition: Cargo 1.85.1, crates.io registry, cargo vendor --versioned-dirs. On acquisition each downloaded .crate SHA-256 was compared to its Cargo checksum, each published file to the vendor copy (or saved under registry-extras if Cargo stripped it), and each vendored file to its .cargo-checksum.json. registry.json binds registry hashes, vendor manifests, features, declared licenses, licenses/notices and source repository links. The original AAC crate is not currently a registry lock row: the pristine source including the published tests is supplied in vendor and the upstream .crate checksum is separately recorded in registry.json. The path patch is the version actually built. patch-files.json binds the patched sources, notice, tests and exact diff. registry-extras.json covers original manifests and VCS records omitted by Cargo vendor. No autonomous endorsement, upstream signature, exhaustive audit or external vulnerability-database result is claimed.

Cargo.lock SHA-256: e74648a48b7345254a6141f3811e9c10b6751e29075ec37eedc703c0aebb323c.
Upstream AAC revision **as declared by its publisher**: 6d533f26150953a882a6a111ebd13f0abf7129d5. The pristine source and the patched MPL-covered src/aac/mod.rs are available here. See patches/symphonia-codec-aac/FERRUM.md and the adjacent unified diff. This is a different implementation profile, not an unmodified upstream decoder.

Licensing: all six Symphonia crates are MPL-2.0; retain source notices and preserve access to the actual covered source, including modified covered files, when distributing binaries. MPL-2.0.txt is the license text copied from Debian's /usr/share/common-licenses/MPL-2.0 (the published crates declare MPL but omit the standalone text). Other package licenses/notices remain in their directories; notably encoding_rs declares (Apache-2.0 OR MIT) AND BSD-3-Clause and includes COPYRIGHT and LICENSE-WHATWG. Package metadata is evidence, not clearance for a distribution channel or codec patents.

Source review scope: registry.json lists per-package lexical markers, including cfg-gated code, tests, and comments; it is not a reachability proof. None of the selected crates has a Cargo custom-build target, proc macro or declared native link dependency. No C/C++/assembly source or Rust native link attribute was seen. bytemuck's explicit external ABI occurrences are function-pointer type trait implementations, not calls into a codec. arrayvec, bitflags, bytemuck, encoding_rs, lazy_static and log contain unsafe markers (including code outside selected features). The mp3 bundle marker is explanatory prose. A Rust dependency graph is not a guarantee of Rust-only safe code. Security, patent and distribution review and codec qualification remain separate.

Reproduce from drafts/r03 (Cargo config discovery depends on the working directory):
  python3 dependency-provenance/verify.py
  cargo metadata --format-version 1 --offline --locked
  cargo tree --offline --locked -e features
  cargo check --lib --offline --locked

Rust/Cargo 1.85.1 on x86_64-unknown-linux-gnu successfully checked this graph from an empty target directory. That only establishes local compilation, not acceptance of packets, media parity or a production gate.

Wave21: 108 registry-locked packages and 10 local patches; no new
third-party package/version. See WAVE21_PATCHES.md and wave21-patches.json.
The registry-to-local transition for rusty_h264-decoder preserves the
pristine source and original notice. AV1 strict patch update retains the
pinned pristine source. Independent replay receipts are in Wave21 evidence.

Wave23: same 108 registry packages and 10 local patches, no version
movement. Existing fabric_av1 strict diff is advanced through
wave23-patches.json; historical Wave21 metadata is retained.

Wave26 adds four pinned historical MIT Rust codec dependencies without
updating previous packages or the MSRV. See [Wave26 source admission](WAVE26_CODECS.md)
and wave26-vendor.json / wave26-independent-admission.json.

Wave27 adds exact historical HEVC/APE Rust packages, compatibility and
independent source verification in [Wave27 source admission](WAVE27_CODECS.md).

Wave28 adds exact historical DTS and Theora Rust packages, see
[Wave28 source admission](WAVE28_CODECS.md).
