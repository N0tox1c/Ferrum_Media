# Wave08: rav1e source admission (development Linux profile only)

- Exact upstream: [rav1e 0.8.1](https://crates.io/crates/rav1e/0.8.1),
  [publisher project](https://github.com/xiph/rav1e). Published MSRV 1.83;
  checked using the project's unmodified Rust/Cargo 1.85.1.
- SHA-256 of published rav1e crate: `43b6dd56e85d9483277cde964fd1bdb0428de4fec5ebba7540995639a21cb32b`,
  also independently compared to the version record from the crates.io sparse
  index. The version was not yanked at acquisition. A registry hash is not an
  upstream author signature.
- Exact Cargo.lock: `d77614de33b9e56216f736f824edd05167f42254aa08057bac77e37e4c117465`.
  Cargo resolved a compatible graph from the previous lock with MSRV fallback;
  offline builds use the frozen lock. All 12 previous registry package records
  (name, version, checksum and declared dependency edges) are unchanged; so is
  the local Symphonia AAC patch. The only previous package entry updated is the
  draft itself, which now depends on rav1e.
- This is encoder source reuse, not an independently authored AV1 algorithm.
  It is not an AV1 decoder. The published upstream rav1d 1.1.0 documents its
  C-style API; the reviewed release wasn't admitted as a safe Rust-facing
  decoder here. The alternative rav1d-safe currently documents MSRV 1.89,
  above this project's 1.85.1 pin. No C wrapper or external codec fallback.
- `default-features = false` on rav1e: no assembly backend, CLI, C API,
  optional decoder tests, git-version integration, signal support or optional
  threading feature. The upstream raw source still contains optional assembly;
  preserving that source does not mean compiling it. `features-wave08.txt`
  gives the resolved Linux feature graph. av-scenechange also has no active
  package features. Rayon-core and system libc declarations are dependencies;
  this is not a claim that the executable has no OS runtime calls. The Linux
  graph has no libdav1d/libaom/FFmpeg backend.
- All 72 new crate archives were checked against Cargo.lock registry SHA-256s;
  **3,526** original regular members were accounted for against the actual bytes
  supplied by Cargo vendor, the supplemental published files Cargo left out
  (`registry-extras/`), or explicit hash-only omissions (below). The previous
  12 registry crates and one pristine path-patched upstream remain verified by
  their Wave07 records. Total: 84 registry locks plus one separately retained
  pristine AAC source.
- 47 of the 72 new registry packages were in the target-specific resolved
  graph on Linux x86_64. Others concern e.g. other targets or `cfg(fuzzing)`;
  this scope does not enable fuzz harnesses. The new graph includes Rust build
  scripts and procedural macros, including legitimate rustc configuration and
  generated code, and contains unsafe code in transitive crates. Source markers
  and license declarations in `registry.json` are lexical inventory, not full
  memory-safety/ABI/licensing or vulnerability assessments. Cargo's
  `rayon-core` links metadata alone is not evidence of a native video codec.
- Licensing: upstream rav1e declares BSD-2-Clause and includes a separate
  Alliance for Open Media Patent License 1.0. Preserve LICENSE and PATENTS
  (including its distribution and conditions provisions). Third-party licenses
  and notices remain applicable file-by-file, including Unicode, NCSA and
  other terms where declared; no blanket project relicense. This review does
  not give patent clearance for any particular product or territory.

## Reproducible checks

From the repository's `drafts/r03` directory with Rust/Cargo 1.85.1:

```sh
python3 dependency-provenance/verify.py
cargo metadata --offline --locked --format-version 1 --filter-platform x86_64-unknown-linux-gnu
cargo check --offline --locked --lib
```

Cargo's directory replacement is selected from the current working directory.
No registry/network connection is needed for these steps. The first command
verifies the exact locked and vendored graph against the recorded admission
manifests, including filenames and bytes, and the unchanged local patch. To
independently replay the original archive comparison (optional; local
official archives required, no implicit download):

```sh
python3 dependency-provenance/verify_wave08_archives.py /path/to/registry/cache/index.crates.io-...
```

`wave08-vendor.json` records per-package upstream archive SHA, canonical and
shipped Cargo directory-manifest SHA, target resolution, build-script and
macro flags, source-member counts and exact exclusions. Optional upstream
assembly source is retained, inactive; the six deliberately **not shipped**
files are (1) y4m's historical encrypted CI documentation deployment key;
(2–6) five prebuilt WASI object/archive/module artifacts from a target-only
wit-bindgen package. Their hashes, not their contents, are recorded. The
shipped directory checksum manifests for these two packages reflect those
omissions while preserving the original registry archive checksum identity.
Every retained source byte is upstream-identical. Do not infer standalone
WASI build support from this curated Linux development bundle; other targets
are not qualified. The feature graph and source-integrity checks do not prove
a full AV1 profile, quality level or project release readiness.
