# ADR-013: isolated R03 codec preparation waves

Status: PROPOSED / development-only. User requested R03 following the
tested isolated R02 Linux vertical slice. R00/R01/R02 have not been formally
accepted; keep R03 source in a separate drafts/r03 Cargo workspace referencing
qualified R01 source. No changes to the production workspace, dependency
graph, accepted gates or full parity denominator. Promote only after all
prerequisites. Implement by specification and independent fixtures, not a
runtime FFmpeg wrapper or copied upstream implementation.

First wave: direct packed PCM variants and G.711, IMA ADPCM WAV block
decode, fixed-size PCM streaming framing and narrow AAC-LC ADTS parser /
header-removal + ASC. The many remaining video/audio/image/subtitle/data
codec rows are explicitly out of this wave, not N/A or implemented.
