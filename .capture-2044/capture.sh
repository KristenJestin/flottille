#!/bin/bash
# Throwaway (#2044): the task cards in a real window on Xvfb, and the proto's box in Chrome.
set -uo pipefail
sudo apt-get install -y xvfb x11-apps imagemagick mesa-vulkan-drivers fonts-inter >/dev/null 2>&1
cp .capture-2044/task_cards.rs crates/flottille-window/examples/task_cards.rs
cargo build -p flottille-window --example task_cards 2>&1 | tail -30
export XDG_RUNTIME_DIR=$(mktemp -d) HOME=$(mktemp -d)
unset WAYLAND_DISPLAY
Xvfb :77 -screen 0 900x1100x24 &
XV=$!
sleep 2
DISPLAY=:77 ./target/debug/examples/task_cards &
APP=$!
sleep 12
DISPLAY=:77 xwd -root -silent | convert xwd:- png:window.png
kill $APP $XV
google-chrome --headless=new --no-sandbox --hide-scrollbars --window-size=760,330 --screenshot=$PWD/proto.png file://$PWD/.capture-2044/proto-box.html 2>/dev/null
for f in window.png proto.png; do echo "=====BEGIN $f"; base64 -w0 $f; echo; echo "=====END $f"; done
