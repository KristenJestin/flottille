#!/usr/bin/env bash
# Writes the packaged icon: packaging/linux/icons/hicolor/scalable/apps/flottille.svg is
# assets/brand/icon.svg, and the PNGs are the brand's (16 and 24 px of icon-small.svg, 32 px and more
# of icon.svg), rendered by tools/brand.sh, to run first. They are committed, not built by CI: the
# archive then needs no renderer, and the same files give the same archive.
#   tools/icons.sh
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
hicolor="$root/packaging/linux/icons/hicolor"
cp "$root/assets/brand/icon.svg" "$hicolor/scalable/apps/flottille.svg"
for size in 16 24 32 48 128 256; do
  mkdir -p "$hicolor/${size}x${size}/apps"
  cp "$root/assets/brand/png/icon-$size.png" "$hicolor/${size}x${size}/apps/flottille.png"
done
