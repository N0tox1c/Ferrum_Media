Ferrum Media narrow raw AAC-LC profile, based on the vendored Symphonia codec
0.5.5 (MPL-2.0); modified src/aac/mod.rs retains its original license notice.
The adjacent unified diff documents the change. This is not upstream Symphonia.

Admit exactly one SCE (mono) or CPE (stereo) and an explicit END followed by
at most seven zero alignment bits. Reject LFE, DSE and non-fill extension
payloads, including in-band SBR, rather than silently discarding them.
EXT_FILL is intentionally skipped. Not all compliant LC files are admitted;
the decoder does not implement gapless trimming, SBR, PS, or DRC. This scope
check is not a general security audit or a codec-conformance certification.
