# R00 – Rust workspace / toolchain

Astra 6.2 core specialist provided Rust sources; root integrated them in the authorised workspace after the specialist's write permission timed out. Proposed baseline Rust 1.85.1, Edition 2021, resolver 2, no Cargo dependencies. This is not an implemented media runtime or R01.

- CLI fm-check-reference compares a trusted expected digest to a digest calculated by the host GNU sha256sum on an owned regular file in a stable trusted directory. Linux developer-tool scope. It does NOT prove a signature, source trust or parity inventory.
- Unit tests: canonical hex parsing and invalid input; integration: digest match/mutation, missing archive and invalid digest. Four tests authored. **NOT_RUN**: no rustc/cargo on PATH; official toolchain retrieval unavailable (permission timeout), no bypass attempted. Bootstrap lockfile unverified.
- Run in authorised Rust environment: cargo test --workspace --locked --offline.

Update (22 December UTC): official Rust 1.85.1 downloaded under approval
and SHA-256 verified. Linux x86_64 workspace actually compiles and 237/237
tests passed in debug and release without filtering. See
R01_LINUX_QUALIFICATION_01.md for logs and exact hashes. Windows NOT_RUN.
