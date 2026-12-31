#!/usr/bin/env bash
# Headless PNGs of every catalog component, light and dark, from the gallery example.
# Usage: crates/mm-ui/snapshots.sh [out-dir]   (default: crates/mm-ui/snapshots)
set -euo pipefail
cd "$(dirname "$0")/../.."
out="${1:-crates/mm-ui/snapshots}"
mkdir -p "$out"
cargo build -p mm-ui --example gallery
bin=target/debug/examples/gallery
for scene in $("$bin" --list-scenes); do
  "$bin" --scene "$scene" --settle --scale 2 --size 720x560 --snap "$out/$scene.png" 2>/dev/null
  test -s "$out/$scene.png"
done
echo "snapshots: ok ($out)"
