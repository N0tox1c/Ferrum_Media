#!/bin/bash
set -euo pipefail
P=$1; ROOT="$PWD"; R="$ROOT/ferrum-qualification-downloads/rust-1.85.1-local/bin"; export PATH="$R:$PATH" RUSTC="$R/rustc" RUSTDOC="$R/rustdoc" CARGO_HOME="$ROOT/cargo-wave54" CARGO_NET_OFFLINE=true; E="$ROOT/ferrum-wave54/docs/reports/evidence/R03_LINUX_WAVE54"; ARGS=(--locked --offline --jobs 2); if [ "$P" = release ]; then ARGS+=(--release); fi
cd "$ROOT/ferrum-wave54"; CARGO_TARGET_DIR="$ROOT/core-wave54-$P" cargo test --workspace "${ARGS[@]}" > "$E/core-$P-test.log" 2>&1
cd drafts/r02; export CARGO_TARGET_DIR="$ROOT/r02-wave54-$P"; cargo test "${ARGS[@]}" > "$E/r02-$P-test.log" 2>&1; cargo build --bins "${ARGS[@]}" > "$E/r02-$P-build.log" 2>&1
C="$CARGO_TARGET_DIR/$P/rffmpeg"; PROBE="$CARGO_TARGET_DIR/$P/rffprobe"; sha256sum "$C" > "$E/r02-$P-candidate.sha256"; CS=$(sha256sum "$C" | cut -d' ' -f1)
python3 tools/check_vertical.py --rffmpeg "$C" --rffprobe "$PROBE" > "$E/r02-$P-wav.json" 2> "$E/r02-$P-wav.stderr"
F="$ROOT/ferrum-qualification-downloads/reference-rebuilt/ffmpeg"; FP="$ROOT/ferrum-qualification-downloads/reference-rebuilt/ffprobe"; G=/usr/bin/ffmpeg
python3 tools/check_mp4_clip.py --candidate "$C" --candidate-sha "$CS" --ffmpeg "$F" --ffmpeg-sha fa56dcc7542a9926271548d41c536f5579ddbd108549691042ae981e5ff02651 --ffprobe "$FP" --ffprobe-sha 4449b09ba82a531f50534f712261f196a4afa20f6ccd3d73e34b642d93268154 --fixture-generator "$G" --fixture-generator-sha 51ed6e2755d9e0a99607670e0783784be02bde417c933e7fc41ec5693b450983 > "$E/r02-$P-mp4.json" 2> "$E/r02-$P-mp4.stderr"
echo "core/r02 $P PASS"
