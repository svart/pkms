#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
target=wasm32-unknown-unknown
asset=crates/pkms-web/src/serve/graph-layout.wasm
output=target/$target/release/pkms_web_layout.wasm

cargo build --locked --release --target "$target" --target-dir target -p pkms-web-layout
case "${1:-}" in
    --check) cmp "$output" "$asset" ;;
    "") install -m 644 "$output" "$asset" ;;
    *) echo "Usage: $0 [--check]" >&2; exit 2 ;;
esac
