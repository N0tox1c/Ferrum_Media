# Wave12: AC-3 / E-AC-3 dependency admission

The codec is reused MIT-licensed Rust software, not an original Ferrum
algorithm. Both direct versions are exact; neither has a C decoder backend.
Their published manifests declare Rust 1.80; a separate crate importing
both builds with Rust/Cargo 1.85.1 on x86_64 Linux, offline, with a single
build job. The newer oxideav-ac3 0.0.13 is **not** pinned: its published
MSRV is 1.95. All 104 previously locked registry package tables, including
their dependency lists and original archive checksums, are unchanged.
The four new registry packages bring the count to 108; oxideav-ac3 is
a new local path patch with pristine registry original retained. The seven
existing path patches remain unchanged; eight total, no new omitted file.
The sole patch bounds reused exponent anchors before D15 clipping (mono
encode only to the independently qualified extent), adapted to 0.0.11
from the documented 0.0.13 r457 fix. Exact patch in patches/oxideav-ac3.strict.diff;
see patches/oxideav-ac3/FERRUM.md for provenance.

| Package | Archive SHA-256 (official crates.io sparse index) | Declared license |
| --- | --- | --- |
| [itoa 1.0.18](https://crates.io/crates/itoa/1.0.18) | `8f42a60cbdf9a97f5d2305f08a87dc4e09308d1276d28c869c684d7777685682` | MIT OR Apache-2.0 |
| [oxideav-ac3 0.0.11](https://crates.io/crates/oxideav-ac3/0.0.11) | `efb5f931133bf47e30ed9d809ae1cc6b2c95f5643a73b39fc75fffc0329184be` | MIT |
| [oxideav-core 0.1.41](https://crates.io/crates/oxideav-core/0.1.41) | `3be7e0bb531e2acacae221b386a6a2892a5dce4ef1ce6b58e48888c568e9139f` | MIT |
| [serde_json 1.0.154](https://crates.io/crates/serde_json/1.0.154) | `e7e9cc8b1b85264074fbcc02a88680c4096b1e47df8f739dceb03bf482f04bd6` | MIT OR Apache-2.0 |
| [zmij 1.0.23](https://crates.io/crates/zmij/1.0.23) | `29666d0abbfad1e3dc4dcf6144730dd3a3ab225bbbdac83319345b1b44ccfc1b` | MIT |

Each package's actual license file(s), published Cargo manifest, VCS
metadata and source are retained. The vendored upstream tests include
two generated audio fixtures (sine tone and transient bursts) and some
test-only FFmpeg invocation code: they do not supply a product codec.
No native-code source, Cargo native link metadata, or new proc macro
in this five-package admission. Two build scripts: serde_json selects
target arithmetic width from Cargo environment; zmij checks rustc --version
and optimization level. Actual feature resolution is in features-wave12.txt.
Source reuse, checksum integrity and a successful build are **not**
evidence of decoded fidelity, codec patent clearance, release readiness,
or support for every AC-3/E-AC-3 profile. See separately verified codec
scenarios for any behavior claim.

All five published Cargo.lock files are preserved byte-for-byte in
registry-extras rather than under upstream .gitignore rules. No archive
members were omitted. The original source-archive replay compared 235
regular files; current R03 lock SHA-256 is
`33014fd2f1a6ebd397d49eeaa98470a037ac9d88338c581212202fc8920a8fca`.

Reproduce from drafts/r03:
```sh
cargo metadata --offline --locked --format-version 1 --filter-platform x86_64-unknown-linux-gnu
python3 dependency-provenance/verify.py
python3 dependency-provenance/verify_wave12_archives.py /path/to/official-crates
```
