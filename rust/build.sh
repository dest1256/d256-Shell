#!/usr/bin/env bash
# Release builds of d256 Shell (Rust) for Linux and Windows -> rust/dist/. Runs inside the build image:
#   bash rust/docker/dev.sh bash build.sh            (from the repository root; the container starts in rust/)
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")"
T="${CARGO_TARGET_DIR:-target}"
targets="${TARGETS:-x86_64-unknown-linux-gnu x86_64-pc-windows-gnu}"
mkdir -p dist
for tg in $targets; do
  cargo build --release --locked --target "$tg" -p d256-app -p vault-check
  case "$tg" in
    *windows*) cp "$T/$tg/release/d256shell.exe" "$T/$tg/release/vault-check.exe" dist/ ;;
    *) cp "$T/$tg/release/d256shell" "$T/$tg/release/vault-check" dist/ ;;
  esac
done
( cd dist && sha256sum d256shell* vault-check* > SHA256SUMS && ls -l --time-style=+ d256shell* vault-check* | awk '{printf "%-20s %6.1f MB\n", $NF, $5/1048576}' )
if [ -f dist/d256shell.exe ]; then
  echo "--- DLLs imported by d256shell.exe:"; x86_64-w64-mingw32-objdump -p dist/d256shell.exe | awk '/DLL Name/{print $3}' | sort -u | tr '\n' ' '; echo
fi
