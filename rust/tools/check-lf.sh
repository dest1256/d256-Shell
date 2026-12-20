#!/usr/bin/env bash
# Fails if any text file under rust/ has CRLF line endings (all files must be LF, see .gitattributes).
# Usage: tools/check-lf.sh   (also run as the Rust test crates/core/tests/line_endings.rs inside `cargo test`)
set -euo pipefail
cd "$(dirname "$0")/.."
bad=0
while IFS= read -r -d '' f; do
  if grep -Iq . "$f" && [ "$(LC_ALL=C tr -cd '\r' < "$f" | wc -c)" -gt 0 ]; then
    echo "CRLF: $f"
    bad=1
  fi
done < <(find . \( -path ./target -o -path ./dist -o -path ./parity/reference -o -path ./parity/actual \) -prune -o -type f \
  ! -name '*.ps1' ! -name '*.bat' ! -name '*.png' ! -name '*.ttf' ! -name '*.otf' ! -name '*.woff2' ! -name '*.exe' -print0)
exit "$bad"
