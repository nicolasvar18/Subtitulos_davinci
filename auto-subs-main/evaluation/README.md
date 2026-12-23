# Evaluation

Measures the app itself, the way a user runs it, with public recordings. The results of the
current version are in [docs/measurements.md](../docs/measurements.md).

```bash
python3 evaluate.py fetch  data                  # 614 clips in 16 languages, about 550 MB
python3 evaluate.py make   data work [music]     # joins them into the recordings below
python3 evaluate.py run    work /Applications/AutoSubs.app/Contents/MacOS/autosubs
python3 evaluate.py report work > results.md
```

It needs Python 3.9 and nothing else. The app needs the models of **Automatic** first:
`autosubs any-recording.wav --download`. To repeat only some of the sets, name them:
`run work <program> clean short`.

| Set | What it is | What it tells |
| --- | --- | --- |
| `clean` | 16 sentences of one language, one second apart; 16 recordings | Wrong words, language, where subtitles start, speed |
| `mixed` | Every sentence of 10 s or more, in turns: two neighbours never speak the same language | Language of each stretch with `--multi-language` |
| `short` | 40 phrases of 0.5 to 2 s in Spanish and in English | Nothing missing, no other alphabet |
| `noise` | Eight sentences with other voices, a room or music under them, 10 and 5 dB below | How far quality falls |
| `silent` | Silence, a room, hum and the recordings of `music` | No subtitles where nobody speaks |
| `long` | Two hours of the same sentences over and over | Times that don't drift |

`music` is a folder of your own with recordings without voices: WAV, 16 kHz, mono, 16 bits
(`ffmpeg -i in.mp3 -ac 1 -ar 16000 out.wav`). Without it those rows are left out.

## The clips

`clips.json` names clips of the test part of
[FLEURS](https://huggingface.co/datasets/google/fleurs) (Conneau et al., 2022; CC BY 4.0).
They are downloaded from there and are not in this repository.

- `tuned`: used while the engine was being adjusted. `make` never uses them.
- `unseen`: the rest. Nothing was adjusted with them.
- `onsets`: where the voice starts in 48 of the unseen clips, in seconds. They were read on
  spectrograms at 1 ms per pixel, without knowing what the app had answered. The reading was
  made by the AI model that wrote this version, not by a person: a reader's own error is
  around 10 to 20 ms, more for voices that start softly.

"Wrong words" is the word error rate: words changed, missing or extra, divided by the words
of the sentence, without capitals or punctuation. Numbers count as wrong when the app writes
`15` and the text says `fifteen`. Japanese and Chinese are counted by character.
