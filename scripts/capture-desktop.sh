#!/usr/bin/env bash
set -euo pipefail
out=${1:-desktop-check}
mkdir -p "$out"
export SLINT_BACKEND=winit-software
target/debug/netboost-app &
pid=$!
trap 'kill "$pid" 2>/dev/null || true' EXIT
window=$(timeout 30 xdotool search --sync --onlyvisible --pid "$pid" --name NetBoost | head -1)
xdotool windowsize "$window" 420 790
sleep 1
pages=(home speed bdix tools setup)
for index in "${!pages[@]}"; do
  xdotool mousemove --window "$window" "$((42+84*index))" 760 click 1
  sleep 0.4
  import -window "$window" "$out/${pages[index]}.png"
done
