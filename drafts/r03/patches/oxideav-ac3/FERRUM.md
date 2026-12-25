MIT upstream oxideav-ac3 0.0.11, with the original archive preserved in
vendor/oxideav-ac3-0.0.11. Wave60 src/encoder.rs change:
for the fixed 3-block exponent reuse runs, bound the anchor per coefficient
by the smallest exponent of all three blocks, before legal D15 delta
clamping. This independently adapts the upstream 0.0.13 r457 exponent
sharing fix to its 1.80-compatible predecessor (0.0.13 is MSRV 1.95;
archive SHA256 ee9b9b189b44ee1934f1166cd69e6bd3be03af0430bb26e46c74395771f1a6d0).
No upstream fixtures copied to patched product directory; originals
remain in vendor. Only qualified mono encode profiles should be advertised.

Wave64 extends the same independently admitted patch with 44.1 kHz 384 kb/s
six-block frame word cadence (835 + 45/49 words) in src/encoder.rs and
src/eac3/encoder.rs before the size-dependent budget, header and CRC.
Original Wave60 exponent fix preserved exactly; no new dependencies or other
profile claims. The exact combined diff is oxideav-ac3.strict.diff;
dependency-provenance/wave60-oxideav-ac3.strict.diff retains the previous diff.
