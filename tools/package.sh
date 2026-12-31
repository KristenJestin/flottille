#!/usr/bin/env bash
# The archive of a build (docs/releases.md): `flottille-<version>-x86_64-linux.tar.gz`, holding
# the binary, Flottille's licence, those of the fonts and of the icons and the launcher's files (`share/`: the
# desktop entry and the icon, from packaging/linux) in one folder, and its SHA-256 sum beside
# it, as `sha256sum --check` reads it; beside them, the face's fixture of this version,
# `face-fixture-<version>.txt` (docs/reference/face.md), and, when the program has debug sections,
# these in a file of their own, `flottille-<version>-x86_64-linux.debug.gz`, which nobody
# downloads but who diagnoses a stuck daemon (docs/reference/daemon.md).
#   tools/package.sh <version> <binary> <out folder>
set -euo pipefail

version=${1:?package.sh: the version}
binary=${2:?package.sh: the binary}
out=${3:?package.sh: the folder to write to}
root=$(cd "$(dirname "$0")/.." && pwd)
name="flottille-$version"
archive="$name-x86_64-linux.tar.gz"

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/$name"
install -m 0755 "$binary" "$work/$name/flottille"
# The debug sections (the line tables of Flottille's crates) are half of the program: they go in
# a file of their own, tied to the program by its build id and by its debug link, and the
# archive keeps the symbols, which name each frame of a stuck daemon's stacks
# (docs/reference/daemon.md). A program without them (a script, in the tests) is left as it is.
debug="$name-x86_64-linux.debug"
if readelf -S "$work/$name/flottille" 2>/dev/null | grep -qE '\.debug_(info|line)'; then
  objcopy --only-keep-debug "$work/$name/flottille" "$work/flottille.debug"
  objcopy --strip-debug "$work/$name/flottille"
  # The link names the file as `gdb` looks for it, beside the program; who fetches the published
  # one unpacks it under this name.
  (cd "$work" && objcopy --add-gnu-debuglink=flottille.debug "$name/flottille")
fi
install -m 0644 "$root/LICENSE" "$work/$name/LICENSE"
# The window's own faces, then the kit's Geist, which it still carries.
window_fonts=$root/crates/flottille-window/assets/fonts
cat "$window_fonts/Figtree-OFL.txt" "$window_fonts/DMMono-OFL.txt" "$root/assets/brand/fonts/OFL.txt" \
  >"$work/$name/LICENSE-fonts.txt"
chmod 0644 "$work/$name/LICENSE-fonts.txt"
# The window's icons come from three sets, and the marks of the models' makers from another, each
# under its licence.
window_assets=$root/crates/flottille-window/assets
cat "$window_assets"/icons/licences/*.txt "$window_assets"/brands/licences/*.txt \
  >"$work/$name/LICENSE-icons.txt"
chmod 0644 "$work/$name/LICENSE-icons.txt"
(cd "$root/packaging/linux" && find flottille.desktop icons -type f | sort) | while read -r file; do
  case "$file" in
    flottille.desktop) target="share/applications/$file" ;;
    *) target="share/$file" ;;
  esac
  install -D -m 0644 "$root/packaging/linux/$file" "$work/$name/$target"
done
mkdir -p "$out"
# The same archive from the same files: no owner, no time of the build.
tar --sort=name --owner=0 --group=0 --numeric-owner --mtime=@0 -C "$work" -cf - "$name" |
  gzip -9 -n >"$out/$archive"
(cd "$out" && sha256sum "$archive" >"$archive.sha256")
# Beside the archive and not an archive itself: `.debug.gz`, never `.tar.gz`, which is what
# `install.sh` and `flottille update` take a release's archive by.
if [ -f "$work/flottille.debug" ]; then
  gzip -9 -n <"$work/flottille.debug" >"$out/$debug.gz"
fi
# What a port of the living face is checked against: the very file `flottille-face`'s `phone.rs`
# holds the window to.
install -m 0644 "$root/crates/flottille-face/src/phone.txt" "$out/face-fixture-$version.txt"
echo "$out/$archive"
