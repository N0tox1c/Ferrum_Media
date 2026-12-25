# Wave65 dependency admission

- oxideav-dirac 0.0.9, MIT, Rust 1.80; official crates.io sparse index non-yanked SHA256 `d5501c3432c5c6af532287e3c7cab27415afcd428dd4866fac588b2a6c254fb9`.
- Repository https://github.com/OxideAV/oxideav-dirac ; VCS cd8dd5454f4a3e9ba370329988dd95063c2dd8e8; upstream declares clean-room BBC Dirac / SMPTE VC-2 specification implementation.
- Exact default-features=false pin; already locked oxideav-core 0.1.41 is sole normal dependency, criterion dev-only. No native dependency, build script or unsafe source marker (one test-doc marker). All 61 published regular members examined, 60 exact UTF-8 members vendored; one upstream binary fixture intentionally excluded (131,191 bytes, SHA256 `760aad6e0a33ee3bccec282744e2e58ab526771681011cc5d7283fd1ac189f98`), not needed by product. Vendor checksum manifest `463f0131bcad094f670ea245589a5d91775c80ce3db2499d90c50159165081cb`.
- Prior lock `4abec0ba398f06106817a901409988a8e84b81c0be2a6f6fd177634cae953c31`, new `87e2be3ddcef371a6021423396cd5d9d651749b11c96a71fea7473086681cd92`. Only one package/edge added; reverse exact text delta preserves all prior MP3/Dolby lock receipts.
- Synthetic independently authored FFmpeg9.1 oracle; no third-party media corpus or runtime FFmpeg. Bounded VC-2 HQ decode only; no patent clearance claim.
