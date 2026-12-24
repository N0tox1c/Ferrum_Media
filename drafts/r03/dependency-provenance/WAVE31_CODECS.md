# Wave31 native Rust codec admission

Historical MIT registry source, edition 2021, Rust MSRV 1.80:
- oxideav-prores 0.1.1 SHA-256 `62324df6b4a40e1af30e6a885946b1b56d0e83aa3b6cb5706701de3fca042b09`.

Official non-yanked sparse index row and all 66 text archive members
independently checked against shipped vendor and registry extras. Existing
oxideav-core 0.1.41 retained, no native build/link metadata. No omitted
product sources, no earlier registry/path package version/checksum change.

G.722 candidate oxideav-g722 0.0.7 was not admitted: actual reference
waveform comparison failed (including saturation on silent input); no
claim of G.722 compatibility. WMA 0.0.4 was not admitted because upstream
README described extraction from proprietary vendor decoder tables and
independent source-rights/provenance was not established. These negative
candidate probes are not release feature claims. No patent clearance.
Speex0.0.10 also was not admitted: actual independent libspeex/FFmpeg9.1
cross-read checks found substantially wrong relative RMS and packet errors.
No compatible profile claimed; no arbitrary threshold relaxation.
