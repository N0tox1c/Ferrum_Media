# Wave33 native Rust codec admission

Historical MIT registry source, edition 2021, Rust MSRV 1.80:
- oxideav-gsm 0.0.10 archive SHA-256 `3799e07d2bf2218881aecd4db1eace092065f457683b869d3b57e33c8c5ec380`.

Official non-yanked index row and all 53 archive members independently
checked: 43 vendor files, 2 extras, 8 exact non-product upstream binary
test media exclusions (path, size, SHA-256 retained). No prior lock
row or local patch change. Native GSM-FR encoding only, no GSM D claim:
preliminary decoder comparison differed from FFmpeg on noise. System
libgsm shared library is used strictly as external synthetic encoding
oracle, never linked or called by the product. No patent clearance.
