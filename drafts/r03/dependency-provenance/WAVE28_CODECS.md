# Wave28 exact native Rust codec admissions

Two new historical MIT registry sources, edition 2021, Rust MSRV 1.80:
oxideav-dts 0.0.2, SHA256
9762858ba5165eedaed243808cebbefca285c619bd1a2c337d0f7f02204a2918;
oxideav-theora 0.0.12, SHA256
a281972a3686302a189a2170646890066808e15309e0440539f0f4da068792f5.
Non-yanked official sparse rows, archive member inventory, license and
selected offline graph independently checked. No prior dependency version
changed. Theora depends on existing oxideav-core 0.1.41; DTS optional
registry feature disabled. Excluded 26 upstream DTS binary test files
with path, size and digest retained; no runtime source omitted.
Lexical unsafe marker in DTS source is explanatory documentation.
No build-script/native link or FFI dependency observed. Rust 1.85.1
pinned. No patent clearance or full upstream parity inferred.
