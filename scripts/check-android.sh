#!/usr/bin/env bash
set -euo pipefail
artifact=$1
output=${2:-device-check}
mkdir -p "$output"
adb install -r "$artifact"
adb logcat -c
adb shell am start -W -n app.netboost.mobile/.NetBoostActivity | tee "$output/launch.txt"
grep -q 'Status: ok' "$output/launch.txt"
sleep 4
adb shell pidof app.netboost.mobile
adb exec-out screencap -p > "$output/home.png"
adb shell dumpsys meminfo app.netboost.mobile > "$output/memory.txt"
adb logcat -b crash -d > "$output/crashes.txt"
if grep -qE 'Process: app.netboost.mobile|>>> app.netboost.mobile <<<' "$output/crashes.txt"; then
    cat "$output/crashes.txt" >&2
    exit 1
fi
