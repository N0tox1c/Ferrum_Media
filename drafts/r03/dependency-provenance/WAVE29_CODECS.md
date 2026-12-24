# Wave29 exact native Rust codec admissions

Two historical MIT registry sources, edition 2021, Rust MSRV 1.80:
- oxideav-vorbis 0.0.12, archive SHA-256
  `08878d1ec255f403363cad0a42273cbea90c01b817d49e45ad8ec13416b9e913`;
- oxideav-ogg 0.1.9, archive SHA-256
  `b2f64e5e8b7ca99ce6e7ad4cab064cd554d1c4c1161eea015cbcb12b9c5ced0d`.

Official non-yanked sparse index rows and complete 89/65 archive member
hashes independently checked against shipped vendor and registry extras.
No runtime source or test media excluded in these two packages. No earlier
locked registry or path package version or checksum changed; only two new
registry rows and the draft's direct dependency list. Existing oxideav-core
0.1.41 retained. No native build scripts/link metadata or FFI observed in
these two source packages. Ogg is used for qualification wrapping of real
Vorbis elementary packets, not a qualified Ferrum Ogg container API.
Rust 1.85.1 offline build. No patent clearance or full upstream parity inferred.

Two additional exact MIT Rust 1.80 sources after independent VVC preflight:
- oxideav-h266 0.0.10 SHA-256 `6ba9bdddb7efe158b4ec33cd016161f344b779ec1456102ddb2d275e5de95a5c`;
- oxideav-pixfmt 0.1.11 SHA-256 `fc833c0153f85ac063618f3b346f3381de83b048b67376b8bcb85ceb25deaed6`.
Complete 123/70 text-member inventories; no omissions. Featureless Pixfmt
is a required package dependency, but the qualified VVC path uses directly
PictureBuffer and encoder_pipeline, not its raw/SIMD converters. Pixfmt
contains unsafe SIMD and plane-access code; no whole-graph memory safety
claim. Optional bench/criterion and nightly features disabled. No native
build/link metadata. Exactly four new registry packages, old graph unchanged.
