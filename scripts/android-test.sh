#!/bin/bash
# Host side: the debug APK on an emulator, driven by e2e/android-emulator.mjs. Needs KVM, the dev container's test sshd
# servers (scripts/dev.sh) and dist/android/d256Shell-debug.apk (scripts/android.sh bash scripts/build-android.sh --debug).
#   bash scripts/android-test.sh [API level] [steps...]      screenshots: e2e/screenshots/android/
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/docker.sh
api="${1:-34}"; [ $# -gt 0 ] && shift
steps=("$@")
[ ${#steps[@]} -gt 0 ] || steps=(vault server connect keys jump who terminal rotate background files tablet upload download editor network back phone exchange recreate renderer logcat)
apk="${APK:-dist/android/d256Shell-debug.apk}" # APK=<path inside the repository>: another build, e.g. the one of CI
[ -f "$apk" ] || { echo "no $apk"; exit 1; }
[ -d e2e/node_modules/playwright ] || { echo "e2e/node_modules is missing: run scripts/test-e2e.sh once"; exit 1; }
sum=$(sha256sum .devcontainer/Dockerfile.android | cut -c1-16)
image=d256-android-emulator:$sum
docker image inspect "$image" >/dev/null 2>&1 || docker build --target emulator -t "$image" -f .devcontainer/Dockerfile.android .devcontainer
server=$(docker ps -q --filter label=com.docker.compose.service=sshd-password | head -1)
[ -n "$server" ] || { echo "the test sshd is not running: bash scripts/dev.sh true"; exit 1; }
net=$(docker inspect -f '{{range $n, $v := .NetworkSettings.Networks}}{{$n}} {{end}}' "$server" | cut -d' ' -f1)
name=d256-emu-test
docker rm -f "$name" >/dev/null 2>&1 || true
trap 'docker rm -f "$name" >/dev/null 2>&1' EXIT
docker run -d --init --name "$name" --device /dev/kvm --group-add "$(stat -c %g /dev/kvm)" --memory "${D256_MEMORY:-5g}" \
  --network "$net" -v "$PWD":/workspaces/shellport "$image" sleep infinity >/dev/null
docker exec "$name" bash scripts/android/emulator.sh "$api"
docker exec -e APK="$apk" "$name" bash -c 'adb install -r "$APK" >/dev/null && timeout 120 adb shell am start -W -n com.dest1256.d256shell.test/com.dest1256.d256shell.MainActivity >/dev/null'
sleep 8
# the test keys, as files the phone has downloaded (step keys)
keys=$(docker ps -q --filter label=com.docker.compose.service=sshd-key | head -1)
for k in id_ed25519 id_enc; do
  docker exec "$keys" cat "/testkeys/$k" | docker exec -i "$name" sh -c "cat > /tmp/$k && adb push /tmp/$k /sdcard/Download/$k >/dev/null"
done
address() { docker exec "$name" getent hosts "$1" | cut -d' ' -f1; }
docker exec -e SSH_HOST="$(address sshd-password)" -e KEY_HOST="$(address sshd-key)" -e JUMP_HOST="$(address sshd-jump)" \
  "$name" timeout 1500 node e2e/android-emulator.mjs "${steps[@]}"
