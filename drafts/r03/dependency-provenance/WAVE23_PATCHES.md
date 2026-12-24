# Wave23 local patch update

No new third-party package/version. The existing fabric_av1 0.1.1
strict patch extends admission only for the separately qualified 12-bit
Professional monochrome profile. The original source and attribution,
license and patent notices remain preserved. The project-owned adapter
adds typed Gray10Le and Gray12Le little-endian lanes and checks bounded
profile geometry/depth. Native encode and decode are independently
compared with pinned FFmpeg/libdav1d; FFmpeg is an external oracle only.

wave23-patches.json records the unchanged Cargo.lock and the original
Wave21 strict-diff hash plus the new exact diff. Earlier provenance
metadata stays immutable; verifier checks the chain. patch-files.json
records every current patch file. Independent replay of the exact diff
against the preserved pristine vendor source is recorded in Wave23
evidence. No general Professional/monochrome conformance or patent
clearance is claimed.
