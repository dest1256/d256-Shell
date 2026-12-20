#!/usr/bin/env bash
# Pixel comparison of the Rust UI snapshots (parity/actual/<theme>/<name>.png, written by `cargo test -p d256-app --test parity`)
# against the references of the old UI (parity/reference/<theme>/<name>.png). Writes a diff image (changed pixels in red over a
# faded copy of the reference) to parity/diff/<theme>/<name>.png and a summary table to parity/diff/summary.md.
# Runs inside the build image (ImageMagick): bash rust/docker/dev.sh bash parity/compare.sh
set -uo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")"
FUZZ="${FUZZ:-12%}"            # per-channel tolerance (font anti-aliasing differs between WebView and egui)
rm -rf diff; mkdir -p diff
{ echo "| shot | differing pixels | share | status |"; echo "|---|---:|---:|---|"; } > diff/summary.md
n=0
for f in actual/*/*.png; do
  [ -f "$f" ] || continue
  theme=$(basename "$(dirname "$f")"); name=$(basename "$f")
  ref="reference/$theme/$name"
  if [ ! -f "$ref" ]; then echo "| $theme/$name | - | - | no reference |" >> diff/summary.md; continue; fi
  mkdir -p "diff/$theme"
  cnt=$(compare -metric AE -fuzz "$FUZZ" "$ref" "$f" -compose src -highlight-color red -lowlight-color 'gray(30%)' "diff/$theme/$name" 2>&1 >/dev/null | awk '{print $1}')
  w=$(identify -format %w "$ref"); h=$(identify -format %h "$ref")
  total=$((w*h))
  share=$(awk -v c="${cnt:-0}" -v t="$total" 'BEGIN{printf "%.2f%%", 100*c/t}')
  echo "| $theme/$name | ${cnt:-?} | $share | compared |" >> diff/summary.md
  n=$((n+1))
done
echo "compared $n snapshot(s); see parity/diff/summary.md"; cat diff/summary.md
