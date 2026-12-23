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
