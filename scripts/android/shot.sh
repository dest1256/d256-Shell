#!/bin/bash
# In the emulator container: a screenshot through the emulator console (screencap of a headless emulator is empty).
#   bash scripts/android/shot.sh name   ->  e2e/screenshots/android/name.png
set -e
d=$(mktemp -d)
sleep "${SHOT_WAIT:-1}"
adb emu screenrecord screenshot "$d/" >/dev/null
mkdir -p e2e/screenshots/android
mv "$d"/*.png "e2e/screenshots/android/$1.png"
rmdir "$d"
