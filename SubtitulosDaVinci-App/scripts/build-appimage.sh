#!/usr/bin/env bash

# Makes the AppImage out of the .deb:
#
#   build-appimage.sh SubtitulosDaVinci.deb SubtitulosDaVinci.AppImage
#
# It carries every library, the C library and WebKitGTK included. That way it also
# runs where the packages can't be installed: Rocky Linux 8 and 9, the systems that
# Blackmagic supports for DaVinci Resolve, have a glibc older than 2.35 and no
# WebKitGTK 4.1, which Tauri needs. Graphics drivers are the ones of each computer.
#
# The bundling is done by quick-sharun (MIT). It works on Arch Linux, as root: with
# any other system this script starts itself again in a container of Arch Linux.

set -euo pipefail

deb=$(realpath "$1")
output=$(realpath -m "$2")
here=$(realpath "$(dirname "$0")")

# It downloads its own tools, and checks their SHA-256 too.
quick_sharun_url=https://raw.githubusercontent.com/pkgforge-dev/Anylinux-AppImages/01fe4d3e6fb009da33e7e849712d572795dfe155/useful-tools/quick-sharun.sh
quick_sharun_sha256=c69917649a4671eb32b44303fd36d0b246c670d19a51612f78bd5f6cc78fd7e9

if ! command -v pacman >/dev/null; then
  mkdir -p "$(dirname "$output")"
  exec docker run --rm \
    -v "$here:/scripts:ro" \
    -v "$(dirname "$deb"):/deb:ro" \
    -v "$(dirname "$output"):/out" \
    archlinux:base-devel \
    bash /scripts/build-appimage.sh "/deb/$(basename "$deb")" "/out/$(basename "$output")"
fi

pacman -Syu --noconfirm --needed \
  binutils curl dbus fakeroot file gst-plugins-base gst-plugins-good gtk3 hyphen-en hyphen-es \
  librsvg mesa patchelf strace vulkan-icd-loader webkit2gtk-4.1 xorg-server-xvfb >/dev/null

work=$(mktemp -d)
cd "$work"
curl -fsSL --retry 4 -o quick-sharun "$quick_sharun_url"
echo "$quick_sharun_sha256  quick-sharun" | sha256sum -c -
chmod +x quick-sharun

# The app has to be in /usr while its libraries are looked up.
ar x "$deb"
tar -xf data.tar.* -C / --exclude ./opt --exclude ./etc

export APPDIR="$work/AppDir"
export DESKTOP=/usr/share/applications/SubtitulosDaVinci.desktop
export ICON=/usr/share/icons/hicolor/128x128/apps/subtitulos-davinci.png
export OUTPATH="$work/out"
export OUTNAME=SubtitulosDaVinci.AppImage
export USE_HOST_DRIVERS=1

./quick-sharun /usr/bin/subtitulos-davinci
# Where the app looks for its own files, relative to bin/subtitulos-davinci.
cp -r /usr/lib/SubtitulosDaVinci /usr/lib/subtitulos-davinci "$APPDIR/lib/"

# The licences of the packages that the libraries come from, and where the source of
# exactly those versions is: many of them are LGPL. THIRD_PARTY_NOTICES.md names it.
licenses="$APPDIR/share/licenses"
mkdir -p "$licenses"
export LC_ALL=C
join \
  <(find "$APPDIR" -name '*.so*' -printf '%f\n' | sort -u) \
  <(pacman -Ql | sed -nE 's|^([^ ]+) .*/([^/]+\.so[^/]*)$|\2 \1|p' | sort -u) |
  cut -d ' ' -f 2 | sort -u >"$work/packages"
while read -r package; do
  pacman -Qi "$package" | sed -nE 's/^(Name|Version|Licenses|URL) +: (.*)/\1: \2/p'
  version=$(pacman -Q "$package" | cut -d ' ' -f 2)
  base=$(sed -n '/%BASE%/{n;p}' "/var/lib/pacman/local/$package-$version/desc")
  echo "Source: https://gitlab.archlinux.org/archlinux/packaging/packages/$base/-/tree/${version/:/-}"
  echo "Package: https://archive.archlinux.org/packages/${package::1}/$package/"
  echo
  # Some are links into /usr/share/doc, which the container leaves out. What those say
  # is in spdx.
  if [ -d "/usr/share/licenses/$package" ]; then
    (cd /usr/share/licenses && find -L "$package" -type f -exec cp -L --parents -t "$licenses" {} +)
  fi
done <"$work/packages" >"$licenses/packages.txt"
cp -rL /usr/share/licenses/spdx "$licenses/"
echo "$(wc -l <"$work/packages") packages inside"
grep -q '^Name: webkit2gtk-4.1$' "$licenses/packages.txt"

./quick-sharun --make-appimage

install -Dm755 "$OUTPATH/$OUTNAME" "$output"
echo "made $(basename "$output"), $(du -h "$output" | cut -f1)"
