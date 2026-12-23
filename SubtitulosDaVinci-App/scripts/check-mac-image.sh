#!/usr/bin/env bash

# Checks a disk image: signature, architecture and libraries of the app, and a
# transcription without internet, all outside of /Applications and of the user's own
# folders.
#
#   check-mac-image.sh <image> <folder with models> <output folder>
#
# An Apple Silicon computer checks the image for Intel too, with Rosetta.

set -euo pipefail

image=$(realpath "$1")
models=$(realpath "$2")
mkdir -p "$3"
out=$(realpath "$3")
here=$(realpath "$(dirname "$0")")
speech=$(realpath "$here/../src-tauri/tests/speech")

work=$(realpath "$(mktemp -d)")
finish() {
  hdiutil detach -quiet "$work/image" 2>/dev/null || true
  rm -rf "$work"
}
trap finish EXIT

mkdir "$work/image" "$work/home"
hdiutil attach -quiet -nobrowse -readonly -mountpoint "$work/image" "$image"
ls "$work/image"
test "$(readlink "$work/image/Applications")" = /Applications
ditto "$work/image/SubtitulosDaVinci.app" "$work/SubtitulosDaVinci.app"
hdiutil detach -quiet "$work/image"

app=$work/SubtitulosDaVinci.app
program=$app/Contents/MacOS/subtitulos-davinci
case $image in
  *arm64*) architecture=arm64 ;;
  *) architecture=x86_64 ;;
esac

echo "== The app"
codesign --verify --deep --strict "$app"
test "$(lipo -archs "$program")" = "$architecture"
echo "needs macOS $(plutil -extract LSMinimumSystemVersion raw "$app/Contents/Info.plist") or later"
# Nothing from Homebrew or from the computer that built it.
otool -L "$program" | tail -n +2 | awk '{print $1}' | tee /dev/stderr |
  { ! grep -vE '^(/System/Library/|/usr/lib/)'; }

echo "== Transcribing without internet"
offline() {
  # Rosetta hides AVX2 unless it is told not to. Every Intel Mac that can run the app
  # has it, and the libraries use other instructions then.
  env -i HOME="$work/home" CFFIXED_USER_HOME="$work/home" TMPDIR="$TMPDIR" PATH=/usr/bin:/bin \
    ROSETTA_ADVERTISE_AVX=1 \
    sandbox-exec -p '(version 1)(allow default)(deny network*)(allow network* (local unix)(remote unix))' \
    "$program" "$@"
}
offline --version
offline --import-models "$models"
for clip in es en ja; do
  offline "$speech/$clip.flac" --format json --output "$out/$clip.json"
done
offline "$speech/es.flac" --output "$out/es.srt"
node "$here/check-transcripts.mjs" "$out"
echo "== $(basename "$image") works"
