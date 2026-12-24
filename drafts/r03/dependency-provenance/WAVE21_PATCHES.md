# Wave21 local patch admission

No new third-party package/version or runtime FFmpeg dependency. Preserve the
pristine vendored registries and their locked archive SHA256 and original
license/notice materials. rusty_h264-decoder 0.17.4 (BSD-2-Clause; see
WAVE09_CODECS.md and RUSTY_H264_LICENSE.txt) changes from a locked registry
source to an exact local patch. The only upstream file modified is src/lib.rs:
fail closed unless each slice starts exactly at the decoded previous
macroblock end and remains within the picture. The adapter limits admission
to independently qualified Main/High CABAC multislice picture profiles.

Existing fabric_av1 0.1.1 patch (see WAVE08_AV1.md and WAVE11_CODECS.md)
extends the strict sequence guard only for the selected Professional
10-bit 4:2:2, 12-bit 4:2:0 and 4:4:4 chroma layouts, with independently
qualified wrapper preflight and reconstruction profiles. No broad AV1
Professional conformance claim.

wave21-patches.json binds the prior and current lock digest, pristine AVC
archive and vendor manifest, and both exact unified diffs.
patch-files.json inventories every local file. Zero-fuzz replay against
the preserved vendor source is independently verified in Wave21 evidence.
