# Wave27 exact historical codec source admissions

Two new MIT Rust registry packages, MSRV 1.80, edition 2021:
oxideav-h265 0.0.15 (SHA-256
1b3361cbebe79d6b5fbcc8c36dede89acf3ce8b5d1b28f673f43f98760d5dc46)
and oxideav-ape 0.0.4 (SHA-256
5136f03c1de1d4ba34762d43f75c3a974bebd7680920e6a77997a2f3d14a667c).
Official non-yanked sparse index rows and complete archive members independently
matched; only the 7 non-product APE binary test fixtures intentionally
omitted with per-file hashes. No old package version change. HEVC uses
existing oxideav-core 0.1.41; APE optional registry integration disabled.
No native link, external codec runtime, or build-script requirement.
Pin Rust 1.85.1. Retain all original notices and license texts. No claim
of upstream test-suite execution or codec patent clearance.
