#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."

echo "==> Checking Rattle formal policy proofs (Linux x86-64)"
if [[ -n "${RATTLE_ROOT:-}" ]]; then
  test -f "$RATTLE_ROOT/MODULE.bazel" || { echo "Set RATTLE_ROOT to the built Rattle module"; exit 1; }
  mkdir -p .tools
  if [[ ! -e .tools/rattle ]]; then
    ln -sT "$(realpath "$RATTLE_ROOT")" .tools/rattle
  fi
  [[ .tools/rattle -ef "$RATTLE_ROOT" ]] || { echo "Check .tools/rattle path"; exit 1; }
  (cd rattle && bazel build :gate)
else
  echo "    RATTLE_ROOT unset; skipping native Rattle verifier (rustc still compiles rattle/src/lib.rt)"
fi

echo "==> Testing Blood WASM module parity"
node --test blood/test.mjs

if command -v blood >/dev/null 2>&1; then
  (cd blood && blood check && blood test --engine vm)
else
  echo "    blood CLI not found; using prebuilt public/priority.wasm"
fi

echo "==> Building frontend"
npm ci --prefer-offline
npm run build

echo "==> Building and testing Rust binary"
cargo build --release --locked
cargo test --release --locked

echo "==> Running end-to-end and workspace change tests"
node --test blood/test.mjs tests/e2e.mjs tests/changes.mjs

echo "==> Running headless smoke check"
smoke_home="$(mktemp -d)"
CODEY_HOME="$smoke_home" timeout 30 ./target/release/codey --smoke

echo "All Linux checks finished."
