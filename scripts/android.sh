#!/bin/bash
# Host side: run a command in the Android build container (its image from .devcontainer/Dockerfile.android; the dev
# container is not touched).   bash scripts/android.sh bash scripts/build-android.sh
# Building the image accepts the licence of the Android SDK (.devcontainer/Dockerfile.android).
# D256_CPUS, D256_MEMORY as in dev.sh.
set -euo pipefail
cd "$(dirname "$0")/.."
[ $# -gt 0 ] || { sed -n '2,6s/^# \{0,1\}//p' "$0"; exit 1; }
. scripts/docker.sh
sum=$(sha256sum .devcontainer/Dockerfile.android | cut -c1-16)
image=d256-android-build:$sum
docker image inspect "$image" >/dev/null 2>&1 || docker build --target build -t "$image" -f .devcontainer/Dockerfile.android .devcontainer
limits=()
[ -z "${D256_CPUS:-}" ] || limits+=(--cpus "$D256_CPUS")
[ -z "${D256_MEMORY:-}" ] || limits+=(--memory "$D256_MEMORY")
docker run --rm --init "${limits[@]}" -v "$PWD":/workspaces/shellport \
  -v d256-android-cargo:/home/dev/.cargo -v d256-android-target:/build/target -v d256-android-gradle:/home/dev/.gradle \
  -v d256-android-node:/workspaces/shellport/ui/node_modules \
  -e D256_ABI="${D256_ABI:-}" "$image" "$@"
