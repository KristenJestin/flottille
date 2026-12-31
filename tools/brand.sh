#!/usr/bin/env bash
# Renders the pictures of assets/brand from its SVGs, with the window's own fonts only: a fontconfig
# made for the run, so no font of the machine changes the drawing. Needs rsvg-convert (librsvg) and
# python3. What it writes is committed; run this again after changing an SVG, then tools/icons.sh and
# apps/android/icons.sh.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
brand="$root/assets/brand"
run="$(mktemp -d)"
trap 'rm -rf "$run"' EXIT

cat >"$run/fonts.conf" <<CONF
<?xml version="1.0"?>
<!DOCTYPE fontconfig SYSTEM "fonts.dtd">
<fontconfig><dir>$root/crates/flottille-window/assets/fonts</dir><cachedir>$run/cache</cachedir></fontconfig>
CONF
export FONTCONFIG_FILE="$run/fonts.conf"

render() { # svg side png
  rsvg-convert -w "$2" -h "$2" "$brand/$1.svg" -o "$3"
}

mkdir -p "$brand/png"
# Under 32 px, the drawing made for it.
for size in 16 24; do render icon-small "$size" "$brand/png/icon-$size.png"; done
for size in 32 48 64 128 256 512 1024; do render icon "$size" "$brand/png/icon-$size.png"; done
render icon-macos-small 16 "$run/mac-16.png"
for size in 32 64 128 256 512 1024; do render icon-macos "$size" "$run/mac-$size.png"; done
for name in screen social-preview social-preview-fr; do
  rsvg-convert "$brand/$name.svg" -o "$brand/png/$name.png"
done

# Windows' icon and macOS's: a header, then the PNGs as they are.
python3 - "$brand" "$run" <<'PY'
import struct, sys
from pathlib import Path

brand, run = map(Path, sys.argv[1:])
sizes = [16, 24, 32, 48, 64, 128, 256]
pictures = [(brand / f"png/icon-{size}.png").read_bytes() for size in sizes]
at = 6 + 16 * len(sizes)
head = struct.pack("<HHH", 0, 1, len(sizes))
for size, picture in zip(sizes, pictures):
    head += struct.pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32, len(picture), at)
    at += len(picture)
(brand / "icon.ico").write_bytes(head + b"".join(pictures))

kinds = {"icp4": 16, "icp5": 32, "ic07": 128, "ic08": 256, "ic09": 512,
         "ic11": 32, "ic12": 64, "ic13": 256, "ic14": 512, "ic10": 1024}
body = b""
for kind, size in kinds.items():
    picture = (run / f"mac-{size}.png").read_bytes()
    body += kind.encode() + struct.pack(">I", 8 + len(picture)) + picture
(brand / "icon.icns").write_bytes(b"icns" + struct.pack(">I", 8 + len(body)) + body)
PY

# The site's.
cp "$brand/icon-small.svg" "$root/site/public/favicon.svg"
cp "$brand/png/icon-512.png" "$root/site/public/icon-512.png"
# iOS rounds it itself and shows a clear corner in black: the ground goes to the edge.
sed 's/ rx="16"//' "$brand/icon.svg" >"$run/touch.svg"
rsvg-convert -w 180 -h 180 "$run/touch.svg" -o "$root/site/public/apple-touch-icon.png"
cp "$brand/png/social-preview.png" "$brand/png/social-preview-fr.png" "$root/site/public/"
