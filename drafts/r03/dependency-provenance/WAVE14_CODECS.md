# Wave14 graph change: native planar progressive JPEG profile

No new registry package was admitted. JPEG uses the already-qualified
jpeg-decoder 0.3.2 original archive (MIT OR Apache-2.0; original archive
SHA-256 00810f1d8b74be64b13dbf3db89ac67740615d6c891f0e7b6179326533011a07).
The Wave13 archive receipt remains unchanged and is independently replayable
with the same original archives. The pristine source and extras are retained.
The JPEG package is now a path override; all other 109 registry lock rows
and eight prior path patches are unchanged. The lock digest is recorded in
wave14-vendor.json.

The ninth patch is precisely patches/jpeg-decoder.strict.diff. A new
opt-in native-planar mode crops the three conventional progressive DCT
component planes with the upstream component sizes and block strides.
It does not perform chroma upsampling or color conversion. Ordinary decode
behavior remains the default. Ferrum's adapter separately validates bounded
input, conventional profile and dimensions. No claim is made for arbitrary
JPEG modes or a security audit. Patents and distribution checks remain
separate. Optional Rayon stays disabled.

Reproduction from drafts/r03:
  python3 dependency-provenance/verify.py
  python3 dependency-provenance/verify_wave13_archives.py ARCHIVE_DIR
  cargo tree --locked --offline -e features
  cargo test --locked --offline --lib

Separate project-owned Wave14 core change adds a true signed 64-bit little-endian typed sample lane and signed i64 sample value; no dependency or float coercion is involved. See scope and independent PCM reference evidence in the Wave14 report.
