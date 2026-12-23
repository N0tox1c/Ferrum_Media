# R00 / Static registration inventory
COMPAT-01. Tool: tools/source_inventory.py.
Run: python3 tools/source_inventory.py --source /path/to/ffmpeg-9.1.tar.xz --expect-version 9.1 --expected-sha256 "$VERIFIED_REFERENCE_SHA256" > static-inventory.json

12 static categories (encode/decode, parse/BSF, mux/demux, filter/protocol registration, capture/output, accelerator/hw_context), scoped registration identity, source paths, 1-based lines, per-file digest. Directory or unpinned archive yields source_sha256=null. Per-family exceptions are explicit issues. 0=scanned scope, 1=integrity/version/input error, 2=partial observations. complete always false: public aliases, options, profiles, I/O direction, conditional runtime and generated lists still require independent reconciliation.

Root integration: 4 tests PASS (scope, partial, VERSION/RELEASE distinction and CLI on synthetic tar). No actual 9.1 archive tested (NOT_RUN); no counts reported for 9.1.
