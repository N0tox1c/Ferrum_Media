# Wave26 exact historical Rust codec admissions

Four registry packages added; no preexisting dependency version or patch
changed. The official crates.io sparse-index rows were independently
retrieved and matched to exact official archive SHA-256. All four editions
2021/MSRV 1.80, MIT; pinned Rust 1.85.1. No build scripts/native link
dependencies or native sources observed. Original Cargo.toml.orig and VCS
metadata preserved separately. Registry and vendor manifests verify all
published members; 188 binary media test fixtures excluded, each omission
bound to exact archive path, SHA-256 and size. They are not runtime
inputs; no claim that upstream test suites were executed. New differential
cases use independently generated test fixtures (FFmpeg only as oracle).

| Package | Version | Archive SHA-256 |
| --- | --- | --- |
| oxideav-wavpack | 0.0.4 | 9065d45b34cb4ff12f4e5c049ca8b861da5965e473a567e5098ddad0ca35eaea |
| oxideav-mpeg4video | 0.1.8 | d97ea47f6613029b60f1f743dda10dddc4bc993f7259f2ec52577e6c3dbeb384 |
| oxideav-h263 | 0.0.10 | dfd668342020a198294e4bb01da443adf3d928de1de540fb30a738dd8a05431c |
| oxideav-vp8 | 0.2.7 | 506f2495a728488c2fee1ee54bc7f819ca934dc3246369b4100c83848f057852 |

112 registered external registry lock rows, 10 local patches. New
WavPack/MPEG4/H263 use existing oxideav-core 0.1.41; VP8 optional
oxideav-core feature remains disabled. No network in the product.
The independent archive report records each upstream member and official
index checksum. MIT license files retained, no patent clearance implied.
The admission does not claim complete codec coverage or release readiness.
