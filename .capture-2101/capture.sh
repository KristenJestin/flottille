#!/bin/bash
# Throwaway (#2101), never committed: the bots of two machines in a real window on Xvfb, with
# throwaway daemons, a test hub, the fake agent and invented data.
set -uo pipefail
sudo apt-get install -y xvfb x11-apps imagemagick mesa-vulkan-drivers fonts-inter >/dev/null 2>&1
top=$PWD
cargo build -q --manifest-path .capture-2101/Cargo.toml --target-dir "$top/target" 2>&1 | tail -20
out=$(mktemp -d)
Xvfb :77 -screen 0 1280x900x24 &
XV=$!
sleep 2
STEPS="shot:1-rows;rowmenu:Scout;wait:800;shot:2-row-menu;rowhide:Scout;wait:300;shot:3-hiding;wait:1200;shot:4-hidden;open:Ada;wait:2500;shot:5-page;bymachine;wait:1500;shot:6-grouped;click:settings;wait:1500;click:settings-tabs-general;wait:1500;shot:7-settings"
DISPLAY=:77 OUT=$out CAPTURE=$top/target/debug/capture-2101 STEPS="$STEPS" \
  timeout 600 cargo test -q -p flottille --test group_window_shell capture_2101:: -- --ignored --nocapture 2>&1 | tail -40
kill $XV
cd "$out"
for x in *.xwd; do convert "xwd:$x" "png:${x%.xwd}.png"; done
for p in *.png; do echo "=====BEGIN $p"; base64 -w0 "$p"; echo; echo "=====END $p"; done
