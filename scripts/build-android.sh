#!/bin/bash
# The Android APK, in the Android build container (scripts/android.sh) or on a CI machine with the SDK and NDK.
#   bash scripts/android.sh bash scripts/build-android.sh [--debug]
# A test build (package ".test", the public test key of app/build.gradle.kts), not debuggable:
# dist/android/d256Shell-test.apk with arm64-v8a and x86_64. `--debug`: x86_64 only, debuggable (for the emulator tests), dist/android/d256Shell-debug.apk.
set -euo pipefail
cd "$(dirname "$0")/.."
mode=release; [ "${1:-}" = --debug ] && mode=debug
(cd ui && npm ci --no-audit --no-fund >/dev/null && npm run build >/dev/null)
# Gradle and cargo run one after another inside one build: a small Gradle and few compiler jobs fit into 8 GB
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-3}"
export GRADLE_OPTS="${GRADLE_OPTS:--Dorg.gradle.workers.max=2 -Dorg.gradle.daemon=false}"
out=dist/android; mkdir -p "$out"
cd src-tauri
if [ $mode = debug ]; then
  cargo tauri android build --debug --apk --target x86_64 -- --locked
  cp gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk "../$out/d256Shell-debug.apk"
  ls -l "../$out/d256Shell-debug.apk"
else
  cargo tauri android build --apk --target aarch64 x86_64 -- --locked
  cp gen/android/app/build/outputs/apk/universal/release/app-universal-release.apk "../$out/d256Shell-test.apk"
  (cd "../$out" && sha256sum d256Shell-test.apk > SHA256SUMS-android.txt)
  ls -l "../$out/d256Shell-test.apk"
fi
