#!/bin/bash
# Makes the files in this folder: short rising tones (see ../signal/mod.rs) as ffmpeg's and
# Apple's encoders write them. Needs macOS and ffmpeg; the tests don't.
#
#   ./make.sh
set -euo pipefail
cd "$(dirname "$0")"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# tones <rate> <channels> <seconds> <start of each tone>... > file.wav
tones() {
  python3 - "$@" <<'PY'
import math, struct, sys, wave
rate, channels, seconds = int(sys.argv[1]), int(sys.argv[2]), float(sys.argv[3])
starts, length = [float(s) for s in sys.argv[4:]], 0.08
def tone(t):
    if not 0 <= t <= length:
        return 0
    window = 0.5 - 0.5 * math.cos(2 * math.pi * t / length)
    return 0.5 * window * math.sin(2 * math.pi * (400 * t + 0.5 * 2600 / length * t * t))
with wave.open(sys.stdout.buffer, "wb") as file:
    file.setparams((channels, 2, rate, 0, "NONE", None))
    for n in range(round(rate * seconds)):
        sample = sum(tone(n / rate - start) for start in starts)
        file.writeframesraw(struct.pack("<h", round(sample * 32767)) * channels)
PY
}
ff() { ffmpeg -v error -y "$@" -map_metadata -1 -fflags +bitexact; }

long=$work/long.wav short=$work/short.wav
tones 48000 2 1 0.1 0.62 > "$long"
tones 16000 1 0.2 0.1 > "$short"
picture=(-f lavfi -i testsrc=s=32x32:r=25:d=1)
late=(-itsoffset 0.5 -i "$long" -map 0 -map 1 -c:v mpeg4)

ff -i "$long" -c:a libmp3lame -b:a 64k lame.mp3
ff "${picture[@]}" "${late[@]}" -c:a aac -b:a 64k late-aac.mp4
ff "${picture[@]}" "${late[@]}" -c:a aac -b:a 64k late-aac.mkv
ff -i "$long" -c:a aac -b:a 64k -movflags +frag_keyframe+delay_moov -frag_duration 300000 fragments-aac.mp4
ff -i "$long" -c:a libopus -b:a 48k opus.mp4
ff -i "$long" -c:a libopus -b:a 48k opus.ogg
ff -i "$long" -c:a libopus -b:a 48k opus.webm
ff -i "$long" -c:a vorbis -strict -2 -ar 44100 vorbis.ogg
ff -i "$long" -c:a flac flac.flac
ff -i "$long" -c:a ac3 -b:a 64k dolby.mkv
ff -i "$long" -c:a adpcm_ima_wav -ar 16000 -ac 1 adpcm.wav
ff -i "$short" -c:a pcm_s24le -filter_complex "pan=3c|c0=c0|c1=c0|c2=c0" three-channels-24-bit.mov
ff -i "$short" -c:a pcm_s16be big-endian.mov
ff -i "$short" -c:a pcm_f32le float.mp4
ff -i "$short" -c:a pcm_s24be 24-bit.aiff
afconvert -f m4af -d aac -b 64000 "$long" apple-aac.m4a
afconvert -f m4af -d aach -b 40000 "$long" apple-he-aac.m4a
afconvert -f m4af -d alac "$long" apple-alac.m4a
afconvert -f caff -d aac -b 64000 "$long" apple-aac.caf
