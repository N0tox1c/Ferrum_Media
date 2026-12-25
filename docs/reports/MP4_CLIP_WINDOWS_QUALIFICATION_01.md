# MP4 clip Windows x64 MSVC — bounded native qualification

**PASS_BOUNDED_WINDOWS_X64_MSVC_MP4_CLIP**, 2026-12-25.
R04 FMT-01..06 and CLI-03/06 subset, PLAT-01 scoped Windows x64;
not full release acceptance, R03 remains OPEN.

Actual standard GitHub-hosted [Windows run 51827123284](https://github.com/N0tox1c/Ferrum_Media/actions/runs/51827123284)
completed on `win25-vs2026` image 20261213.340.1, Rust 1.85.1
`x86_64-pc-windows-msvc`, Python 3.12.10, local NTFS.
Exact [triggering source commit](https://github.com/N0tox1c/Ferrum_Media/commit/63a8dc340785e4956bf86354bdc3e8350a208e0a9e91ba7665c792934472089c)
tree `66587502a3ad252a89a95aac96a5b4e1fd0867bf47dd1df00a6a0341f4c1626e`.
79-path source manifest SHA256
`48ca82f9c524ef80f21a7d5ff9a3a834f9522edb8f451c5ef7094e908a1fea24`
verified before/after. Product Rust source, dependencies, lock and
prior R03 source manifest unchanged.

- Locked offline Windows Debug 62/62 and Release 62/62 tests passed.
  One Unix-only test does not apply; Linux 63/63 remains separately verified.
- Built actual native PE32+ AMD64 console release `rffmpeg.exe` (5 sections),
  SHA256 `218e6a65da0d9fa0ccfbb63d95af2c38d0f57e918140cb83c9992a79016977b5`.
- 5 positive and 14 negative native smoke scenarios. Real NTFS
  hardlink identity, Unicode Cyrillic/spaces in executable/source/output
  paths, metadata consent, no-clobber on each output, same-file, hardlink,
  malformed/truncated files, zero/out-of-range duration and initial-empty
  edit overlap all checked. Source/output hashes unchanged for negatives;
  no stage leftovers. Fixture manifest exact pinned SHA
  `44d314e8d4790b4efcde74f2e8a6b8b6b8092d59d3ef14d3aa785b35089757f3`.
- Official runner job ID 160227207690, artifact ID 17865245053,
  artifact ZIP SHA256
  `6cc447a7d96fd764abd9c9d2fa146dbe527fa107c987c410637e9d244542799b`,
  all 13 extracted members exact. Raw receipt, logs and member digests
  preserved. No execution of PE on Linux.
- Independent external FFmpeg9.1/ffprobe cross-read of all five
  actual Windows outputs PASS. Each precisely 3.2 → 23.2s visible,
  20.000s, 550 selected video and 939 selected AAC packets,
  contiguous exact packet hashes and relative DTS/PTS/durations/flags,
  exact edit mapping and output SHA. Each 500 decoded displayed frames
  exactly matches source trim (2,500 total); each 960,000 decoded
  mono 48kHz AAC sample frames (4,800,000 total).
  All five output MP4 byte-identical to frozen Linux outputs.
  No bit-exact decoded AAC waveform assertion.
- Root and independent reviewer external cross-read JSON byte-identical
  SHA256 `bb7ee1865e03252122d2ace6b5ee3854f1d926b77c15e684919cefa858f63d84`.
  No scoped blocker. First attempt's CRLF mismatch
  [documented and corrected](MP4_CLIP_WINDOWS_LINE_ENDING_01.md) rather
  than weakening verifier or falsely counting that run.

The qualified executable is an unsigned limited private preview, not
a GitHub release. Standard Windows/UCRT and VCRUNTIME140.dll imports
remain (Microsoft VC++ x64 Redistributable may be required); FFmpeg
is not linked or run by the engine. User's physical Windows PC,
other file profiles, full Windows SDK/ABI/device and hardware support,
macOS and mobile remain unverified. No broad metadata preservation
or full release claim. Full gate checker remains BLOCKED.

[Evidence](evidence/MP4_CLIP_WINDOWS_QUALIFICATION_01/).
