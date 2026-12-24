# Wave32 exact native Rust codec admissions

Two historical MIT registry sources, edition 2021, Rust MSRV 1.80:
- oxideav-jpeg2000 0.0.17 archive SHA-256 `7ff7a682a941fb351fbb7c45ff7abdd81f2946a61dd56af7fadec5d17f8023f0`;
- oxideav-h261 0.0.7 archive SHA-256 `b681d9fc5539330914b3ae72989c781f1e886e42667bac4e3cd24ceb242b1b2b`.

Official non-yanked sparse index rows and all 34/49 original text archive
members independently checked against shipped vendor/extras. No omissions;
old locked registry and local patch graph unchanged. Existing oxideav-core
0.1.41 and oxideav-pixfmt0.1.11 retained, no native build/link metadata.
No patent clearance or whole-graph allocator/memory safety claim.
VP6 candidate not admitted due provenance concern regarding extracted
vendor binary Huffman tables; no runtime qualification claim.
