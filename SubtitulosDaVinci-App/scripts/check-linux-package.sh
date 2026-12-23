#!/usr/bin/env bash

# Installs a Linux package in a clean system, transcribes without internet, opens the
# window and removes the package again:
#
#   check-linux-package.sh <image> <package> <folder with models> <output folder>
#   check-linux-package.sh debian:12 SubtitulosDaVinci.deb models out
#
# The system runs in a container (Docker) and only gets what the package itself asks
# for. The screen is a virtual one of this computer (Xvfb, ImageMagick), so that the
# container needs nothing for it either.

set -euo pipefail

image=$1
package=$(realpath "$2")
models=$(realpath "$3")
mkdir -p "$4"
out=$(realpath "$4")
here=$(realpath "$(dirname "$0")")
speech=$(realpath "$here/../src-tauri/tests/speech")
file=$(basename "$package")
script=/home/person/.local/share/DaVinciResolve/Fusion/Scripts/Utility/SubtitulosDaVinci.lua
display=:$((RANDOM % 900 + 100))

Xvfb "$display" -screen 0 1280x800x24 -ac >/dev/null 2>&1 &
screen=$!
container=
finish() {
  [ -z "$container" ] || docker rm -f "$container" >/dev/null
  kill "$screen" 2>/dev/null || true
}
trap finish EXIT

container=$(docker run -d --ipc=host -e DISPLAY="$display" \
  -v /tmp/.X11-unix:/tmp/.X11-unix \
  -v "$package:/package/$file:ro" -v "$models:/models:ro" -v "$speech:/speech:ro" \
  "$image" sleep infinity)
as_root() { docker exec "$container" bash -euc "$1"; }
as_user() { docker exec -u person -w /home/person -e HOME=/home/person "$container" bash -euc "$1"; }

echo "== Installing $file on $image"
as_root 'grep PRETTY_NAME /etc/os-release; useradd -m person'
# What the processor can do decides how ONNX Runtime multiplies, and once the text.
grep -m1 'model name' /proc/cpuinfo
grep -owE 'avx2|avx512f|avx512_vnni|avx_vnni' /proc/cpuinfo | sort -u | xargs
# Resolve makes this folder the first time it is opened. The script goes there.
as_user 'mkdir -p .local/share/DaVinciResolve'
case $file in
  *.deb)
    as_root "apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends /package/$file" >/dev/null
    program=subtitulos-davinci
    ;;
  *.rpm)
    as_root "dnf install -y -q --setopt=install_weak_deps=False /package/$file" >/dev/null
    program=subtitulos-davinci
    ;;
  *.AppImage)
    # What every desktop has: the graphics drivers and a font.
    as_root 'if command -v dnf; then
        dnf install -y -q mesa-dri-drivers mesa-libEGL mesa-libGL dejavu-sans-fonts
      else
        pacman -Sy --noconfirm mesa ttf-dejavu
      fi' >/dev/null
    as_user "cp /package/$file SubtitulosDaVinci.AppImage && chmod +x SubtitulosDaVinci.AppImage"
    # A container has no FUSE.
    program='env APPIMAGE_EXTRACT_AND_RUN=1 ./SubtitulosDaVinci.AppImage'
    ;;
esac
if [[ $file != *.AppImage ]]; then
  as_root "ldd /usr/bin/subtitulos-davinci | tee /dev/stderr | { ! grep 'not found'; }"
  # The script for Resolve, which the user can change, and what it loads from the folder
  # it names. In Resolve's folder for everybody too it would be in the menu twice.
  as_user "
    test -O $script
    folder=\$(grep -om1 '\[\[/usr/lib/[^]]*' $script | tr -d '[')
    test -f \"\$folder/modules/bootstrap.lua\"
    test -f \"\$folder/caption-bin.drb\"
    test ! -e /opt/resolve"
fi

echo "== Without internet from here on"
for network in $(docker inspect -f '{{range $name, $_ := .NetworkSettings.Networks}}{{$name}} {{end}}' "$container"); do
  docker network disconnect "$network" "$container"
done
as_user "$program --version"
as_user "$program --import-models /models"
as_user 'mkdir out'
for clip in es en ja; do
  as_user "$program /speech/$clip.flac --format json --output out/$clip.json"
done
as_user "$program /speech/es.flac --output out/es.srt"
docker cp "$container:/home/person/out/." "$out"
node "$here/check-transcripts.mjs" "$out"

echo "== The window"
docker exec -d -u person -w /home/person -e HOME=/home/person "$container" \
  bash -c "$program > window.log 2>&1 & echo \$! > window.pid; wait"
for _ in $(seq 60); do
  sleep 1
  import -display "$display" -window root "$out/window.png" 2>/dev/null || continue
  # An empty screen has one colour.
  if [ "$(identify -format %k "$out/window.png")" -gt 200 ]; then break; fi
done
sleep 5
import -display "$display" -window root "$out/window.png"
as_user 'cat window.log; kill -0 $(cat window.pid)'
colours=$(identify -format %k "$out/window.png")
echo "colours on the screen: $colours"
[ "$colours" -gt 200 ]
# The script as the app writes it, with the folder where both leave their messages.
as_user "grep -qF '[[/home/person/' $script"

if [[ $file != *.AppImage ]]; then
  echo "== Removing it"
  case $file in
    *.deb) as_root "apt-get remove -y -qq \$(dpkg-deb -f /package/$file Package)" >/dev/null ;;
    *.rpm) as_root "rpm -e \$(rpm -qp --qf '%{NAME}' /package/$file)" ;;
  esac
  as_root "
    for left in /usr/bin/subtitulos-davinci /usr/lib/SubtitulosDaVinci /usr/lib/subtitulos-davinci $script; do
      [ ! -e \"\$left\" ] || { echo \"\$left is still there\"; exit 1; }
    done"
fi
echo "== $file works on $image"
