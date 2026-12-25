Ferrum Media narrow raw AAC-LC profile, based on the vendored Symphonia codec
0.5.5 (MPL-2.0); modified src/aac/mod.rs retains its original license notice.
The adjacent unified diff documents the change. This is not upstream Symphonia.

Admit exactly one SCE (mono) or CPE (stereo) and an explicit END followed by
at most seven zero alignment bits. Reject LFE, DSE and non-fill extension
payloads, including in-band SBR, rather than silently discarding them.
EXT_FILL is intentionally skipped. Not all compliant LC files are admitted;
the decoder does not implement gapless trimming, SBR, PS, or DRC. This scope
check is not a general security audit or a codec-conformance certification.

Wave65 extends the existing strict LC terminator checks to named 48kHz
configurations 3 (3.0), 5 (5.0 back), and 6 (5.1 back): explicit element
sequence SCE0 followed by front CPE0, optional rear CPE1 and terminal LFE0.
Map wire center/left/right/rear/LFE order to canonical PCM order. Reject
multichannel PNS, unexpected tags, layouts, and previous unsupported tools.
Exactly three upstream source files changed; prior mono/stereo guards and
PCM layout unchanged. The immutable earlier diff is stored alongside the
Wave65 receipt; no new dependencies or registry lock change attributable
to this patch.

Wave66 adds strict named 4.0 and MPEG-4 AAC LC configuration 12 (7.1:
front L/R/C, LFE, rear L/R, side L/R) and 32/44.1 kHz to existing surround
profiles. Configuration 7 and PCE remain unsupported; only the explicit
standard element order and IDs are admitted. No PNS remains mandatory.
No source change to prior mono/stereo transform, overlap or tools.
