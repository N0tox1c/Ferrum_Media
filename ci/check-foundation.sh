#!/usr/bin/env bash
# Developer checks. This is not R00 qualification or FULL-1.0 acceptance.
set -u
cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." || exit 2
failed=0
if ! command -v gpg >/dev/null 2>&1 || ! command -v gpgconf >/dev/null 2>&1; then
  printf "%s\n" "NOT_RUN: required GnuPG integration tools missing" >&2
  failed=1
fi
python3 -m unittest discover -s tests -p 'test_*.py' -v || failed=1
if command -v cargo >/dev/null 2>&1; then
  cargo test --workspace --locked --offline || failed=1
else
  printf '%s\n' 'NOT_RUN: Rust toolchain not on PATH' >&2
  failed=1
fi
exit "$failed"
