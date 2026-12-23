# License scope and third-party notices

The repository's root Apache-2.0 LICENSE governs Ferrum Media's original code
to the extent that the project has the rights to license it on those terms.
It does not relicense third-party materials.

- The Symphonia crates (0.5.5) and the modified AAC crate retain MPL-2.0.
  See `drafts/r03/dependency-provenance/MPL-2.0.txt`, the vendored sources,
  `drafts/r03/patches/symphonia-codec-aac/FERRUM.md`, and the adjacent patch.
  When distributing executable forms, comply with the applicable MPL
  source-availability and notice requirements.
- Other vendored Rust crates retain their own licenses and copyright notices.
  Their exact versions, checksums, license declarations and notices are
  recorded in `drafts/r03/dependency-provenance/registry.json` and the
  corresponding vendor directories.
- FFmpeg is an independent qualification reference, not a component of the
  Ferrum runtime. Captured reference outputs and other upstream materials
  retain any applicable original rights and terms. See
  https://ffmpeg.org/legal.html and the reference evidence documentation.

This snapshot is engineering work in progress, not an authorized product
release. This notice does not establish a completed provenance, distribution,
codec-patent or legal audit.

## AV1 encoder (Wave08)
- rav1e 0.8.1 is distributed under BSD-2-Clause and retains its upstream LICENSE and PATENTS files. The AOM Patent License 1.0 is reproduced verbatim in `PATENTS-AV1.txt`. Preserve the applicable license and patent notices in source and binary distributions.
- The AV1 encoder is a bounded Rust software profile using the pinned rav1e crate, not an original implementation of the entire AV1 specification, not an FFmpeg wrapper, and not a patent-clearance determination.
- External dav1d used by a separately configured FFmpeg reference binary is only a qualification oracle, not a Ferrum runtime dependency. See the exact profile and provenance in the Wave08 report.
