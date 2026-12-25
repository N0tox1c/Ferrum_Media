# Windows MP4 qualification: first attempt and exact fixture checkout correction

[First Windows CI run](https://github.com/N0tox1c/Ferrum_Media/actions/runs/51826634574)
completed native x64 MSVC debug/release tests and five positive /
fourteen negative smoke checks, including NTFS hardlinks. However the
independent Linux cross-read correctly rejected the artifact before
acceptance: the Windows checkout manifest SHA256
`ee36794c589bfb87331a53bb356925c2483ef8796d14ad6a9943acb669d183af`
equals the exact original LF manifest transformed to CRLF, not the
pinned SHA256
`44d314e8d4790b4efcde74f2e8a6b8b6b8092d59d3ef14d3aa785b35089757f3`.

No Windows qualification is asserted from that attempt. Scoped Git
attributes now preserve LF for the byte-addressed manifest and fixture
transfer text; the workflow checks the exact manifest SHA before running
the harness. The fixture content, native product code, harness and
independent verifier are unchanged. The verifier still requires byte-exact
manifest identity and all prior acceptance checks. A second native run is
necessary; no normalization bypass, weakened acceptance, or release claim.
[First-run evidence](evidence/MP4_CLIP_WINDOWS_LINE_ENDING_01/).
