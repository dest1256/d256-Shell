#!/bin/bash
# Build the Windows exe from the already built UI and refresh dist/ (dev container).
set -e
cd "$(dirname "$0")/.."
. scripts/in-dev.sh
. scripts/env.sh
# DIST=dist-dev bash scripts/make-dist.sh: a development build into its own folder (dist/ keeps the released version)
DIST="${DIST:-dist}"
export XWIN_ACCEPT_LICENSE="${XWIN_ACCEPT_LICENSE:-1}"
cargo tauri build --runner cargo-xwin --target x86_64-pc-windows-msvc --no-bundle -- --locked 2>&1 | grep -E "^error|Finished|Built application"
EXE=${CARGO_TARGET_DIR:-target}/x86_64-pc-windows-msvc/release/d256shell.exe
rm -rf "$DIST/d256Shell" "$DIST/d256Shell.zip"
mkdir -p "$DIST/d256Shell/data" "$DIST/win-tests"
cp "$EXE" "$DIST/d256Shell/d256Shell.exe"
cp LICENSE NOTICE "$DIST/d256Shell/"
cp ui/src/licenses.txt "$DIST/d256Shell/THIRD-PARTY.txt"
cp scripts/run-win-tests.ps1 "$DIST/win-tests/"
(cd "$DIST" && zip -qr d256Shell.zip d256Shell && sha256sum d256Shell/d256Shell.exe d256Shell.zip | tee SHA256SUMS.txt)
ls -l "$DIST/d256Shell/d256Shell.exe"
