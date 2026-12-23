# R01 first compiled Linux qualification — 2026-12-22 UTC

## Toolchain and execution

Official pinned Linux x86_64 Rust distribution archive was downloaded through
approved HTTPS from static.rust-lang.org. Its SHA-256 matched the separately
retrieved official checksum:

  912c76f602f5f630138fca2388b2688c2c1aabcf823d71890b2b9155f743792e

Installed locally into an isolated prefix (no system installation). Actual
cargo 1.85.1, rustc 1.85.1, rustdoc 1.85.1. Qualification ran the existing
`tools/qualify_core.py` collector against explicit real installed executables,
fresh Cargo home/target and host x86_64-unknown-linux-gnu.

**TEST_COMMAND_PASS: 237 passed, 0 failed, 0 ignored, 0 filtered, 10 harnesses.**
The independent reviewer re-parsed raw Cargo output, checked exact case
identities/counts and matched all 52 source hashes, collector and three
tool-binary hashes, all six raw logs. No source changes during execution.
Raw evidence is in `evidence/R01_LINUX_01/` next to this report:

* report.json SHA-256 ba11d25cd2b5d50a4272a56b6af095ad6d9e88d4454439abdab19b7b9ca8f271
* workspace-test.log SHA-256 966b63e27069e7b13fcb6407dcc717e1ddf8c545670995646074f07ff3c1418d

Windows remains NOT_RUN (236 authored applicable tests); no hardware driver
or real media-provider qualification is inferred from mock core tests.

## Reference prerequisite progress

Official FFmpeg 9.1 signed archive now independently verified:
archive SHA-256 1a4d394ae63d190a526cd052eb4415c156b5c5e2df37efab41a7de0b8fde2433,
primary/signing fingerprint FCF986EA15E6E293A5644F10B4322F04D67658D8.
`compat/reference.lock.json` records SOURCE_VERIFIED, exact source/signature/key
hashes, git_revision=null, inventory_locked=false. Never infer a Git revision
from the archive label. R00 still requires the locked inventory, exact build
profiles and independent review. Gate metadata remains R00 PARTIAL, R01 OPEN,
R02 OPEN; qualifying actual Linux core tests does not waive gate dependencies.

## Supplementary R02 actual run

Separate user-requested isolated R02 draft built offline from the same
trusted toolchain. 30/30 draft Rust tests passed; the actual rffmpeg and
rffprobe binaries passed 34 independent fixture/CLI checks. No change to
production workspace or gate. See evidence/R02_LINUX_01 and the R02 report.

## Additional optimized execution

Actual Linux x86_64 `cargo test --release --workspace --locked --offline`
using same Rust 1.85.1: exit 0, all 237 passed, no failed/ignored/filtered.
Pre/post exact input hashes matched. Raw log SHA-256
ba1b6e87b18789d9de84cbc5941f73e41fafe75b0d90c95540cc637694786114,
manifest and environment under evidence/R01_LINUX_RELEASE_01/. This adds
optimized CPU evidence, not a physical hardware adapter proof.

## Source inventory evidence

The authenticated archive contains RELEASE=9.1 and no VERSION. The source
scanner recognizes that release marker only for the exact signed archive
hash, not arbitrary local branch hints. 2,358 static registration observations
across 12 groups, no scanner issue; `complete=false` (not frozen denominator).
Source inventory: evidence/R00_SOURCE_01/source_inventory.json, SHA-256
8c3ebf7347f95a0db7dbad9448e39faf92a9a2e3680c8195d151bae73b9a8e95.
Python tools 83 total, 82 PASS, one local GnuPG ephemeral signing fixture
setup error. Actual official signature verification and tampered-archive /
wrong-pin rejection were separately exercised; the setup error is not hidden.

## Exact reference revision correlation

Official public tag n9.1 fetched via approved read-only reference operation,
tag object 9d106a4c5a139fac2a62c349817017191217a9d8,
commit 74e4393595cf2b5857f0da925c4e0dd74ea306e5,
tree eed36c7cb77a542a4dcbda4805fafeec0ade05e7.
Compared the Git tree blob bytes with the independently signed release archive:
11,024 matching files, zero changed files, 27 Git-only metadata files (26
.gitignore + .gitattributes), one generated archive-only FF_VERSION = 9.1.
Independent reviewer repeated the comparison directly against the signed
tarball. Thus the exact content-correlated revision is pinned in reference
lock/gates. This is not a claim that the separate Git tag signature was
validated with the release archive key. Original signature-only lock and
comparison under evidence/R00_SOURCE_01/. Inventory remains unlocked.

## First native FFmpeg 9.1 reference build and actual catalog

Profile `linux-x86_64-gnu-builtin-cpu-noasm-v1`: source-configured
native Linux x86_64, no assembly/autodetect/network or ffplay, all seven
libraries, LGPL configure profile. This is intentionally not FULL.
Source copy matches all 11,025 signed archive files; executable modes
restored only per signed tar headers. Configure and make exit 0.
Actual reference binaries:
* ffmpeg SHA-256 fa56dcc7542a9926271548d41c536f5579ddbd108549691042ae981e5ff02651
* ffprobe SHA-256 4449b09ba82a531f50534f712261f196a4afa20f6ccd3d73e34b642d93268154

Portable verified build evidence under evidence/R00_LINUX_BUILD_01,
including configure flags, generated arrays (e.g. parsers not exposed
by CLI), public build logs and binary SHA. Internal inherited environment
logs are not exported. Signed-source/tag correlation preserved separately.

Runtime parser corrected for signed 9.1's two filter flags and exact
empty-hwaccel emission; version-specific Async AVOptions heading.
1,732 actual CLI commands, all exit 0; 3,464 raw output records verified.
Reproduction v2/v3 yielded identical snapshot SHA-256
c60f1a03cf72e0ebd0dc116e6263819afd2183c4ff5f74d87ac714b136f9e676.
11 catalogs, 2,684 rows, zero parser gaps; 1714 requested help selectors,
1709 recognized. Catalog counts (this build/profile only):

| Catalogue | Observations |
|---|---:|
| encoders | 167 |
| decoders | 482 |
| muxers | 187 |
| demuxers | 363 |
| formats | 416 |
| codecs | 546 |
| filters | 445 |
| bitstream filters | 56 |
| protocols (direction rows) | 18 |
| devices | 4 |
| hwaccels | 0 |

Five listed protocol selectors returned Unknown protocol in CLI help.
Verified source shows no private AVOptions class for concat, concatf,
data, md5, tee; source-backed candidate N/A for private options only,
not a protocol behavior PASS. See evidence/R00_PROTOCOL_HELP_01.json.
Capture remains complete=false and reconciliation DIAGNOSTIC_ONLY:
2,358 static observations, 2,978 runtime expanded observations, 1,232
unmatched source, 586 runtime unmatched, 4 alias-needs-override, 1,253
summary-only, 1,135 exact. These are counts of different observation
scopes, not an accepted inventory denominator or product parity.

Final Python tooling suite 88 cases: 87 PASS, one GnuPG ephemeral
key-generation setup error also reproduced with approved execution.
Actual signed-source verification succeeded and tampered input was rejected.
The error remains explicitly recorded, not waived or skipped.

### Remaining closure conditions

R00 still PARTIAL: full reference inventory/application rows on all
required platforms (Linux, Windows, macOS, Android, iOS), reviewed
reconciliation/aliases/exclusions and evidence/denominator freeze.
The narrow Linux profile is only one build. R01 remains OPEN by unchanged
ADR-011 and graph, despite successful compiled CPU core contracts.
No remaining compilation errors were found on Linux. Windows NOT_RUN,
real GPU adapter evidence separate. Full checker BLOCKED, zero VERIFIED
gates, release_authorized=false. No false DONE.

Independent final audit repeated both actual snapshot comparisons (all
1,732 exits and 3,464 raw sizes/hashes), source-backed AVOptions
classification and reconciliation count checks. No new P0–P2 defects in
scoped collector/revision changes. R00 FULL acceptance explicitly rejected.
