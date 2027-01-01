#!/bin/bash
# In the emulator container: make the virtual device of the given API level, start it without a window and wait for it.
#   bash scripts/android/emulator.sh 34
set -euo pipefail
api="${1:-34}"
sdk="$ANDROID_HOME"
echo no | "$sdk/cmdline-tools/latest/bin/avdmanager" create avd -f -n "t$api" -k "system-images;android-$api;default;x86_64" -d pixel_5 >/dev/null
nohup "$sdk/emulator/emulator" -avd "t$api" -no-window -no-audio -no-boot-anim -no-snapshot -gpu swiftshader_indirect -memory 2048 >/tmp/emulator.log 2>&1 &
adb wait-for-device
for _ in $(seq 1 180); do
  [ "$(adb shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" = 1 ] && break
  sleep 2
done
[ "$(adb shell getprop sys.boot_completed | tr -d '\r')" = 1 ] || { tail -30 /tmp/emulator.log; exit 1; }
for s in window_animation_scale transition_animation_scale animator_duration_scale; do adb shell settings put global $s 0; done
adb shell input keyevent KEYCODE_WAKEUP
adb shell wm dismiss-keyguard
echo "booted: Android $(adb shell getprop ro.build.version.release | tr -d '\r') (API $api)"
