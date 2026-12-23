# Evaluation

Measures the app itself, the way a user runs it, with public recordings. The results of the
current version are in [docs/measurements.md](../docs/measurements.md).

```bash
python3 evaluate.py fetch  data                  # clips in 16 languages, about 630 MB
python3 evaluate.py make   data work [music]     # joins them into the recordings below
python3 evaluate.py run    work /Applications/SubtitulosDaVinci.app/Contents/MacOS/autosubs
python3 evaluate.py report work > results.md
```

It needs Python 3.9 and nothing else. The app needs the models of **Automatic** first:
`subtitulos-davinci any-recording.wav --download`. To repeat only some of the sets, name them:
`run work <program> clean short`.

| Set | What it is | What it tells |
| --- | --- | --- |
| `clean` | 16 sentences of one language, one second apart; 16 recordings | Wrong words, language, where subtitles start, speed |
| `terms` | The `clean` ones of six languages, with 22 names as key terms; each says 3 to 7 of them | Names come out right, and nowhere else |
| `accents` | 24 sentences of each of five countries in Spanish, and 12 of Puerto Rico | Wrong words by accent |
| `mixed` | Every sentence of 10 s or more, in turns: two neighbours never speak the same language | Language of each stretch with `--multi-language` |
| `talk` | Two sentences at a time, cut at their pauses and shuffled like two people who interrupt each other, 0.2 to 0.4 s apart; 16 languages | Nobody left without text |
| `short` | Up to 40 phrases of 0.5 to 2 s in Spanish and in English | Nothing missing, no other alphabet |
| `noise` | Eight sentences with other voices, a room or music under them, 10 and 5 dB below | How far quality falls |
| `silent` | Silence, a room, hum and the recordings of `music` | No subtitles where nobody speaks |
| `long` | Two hours of the same sentences over and over | Times that don't drift |

`music` is a folder of your own with recordings without voices: WAV, 16 kHz, mono, 16 bits
(`ffmpeg -i in.mp3 -ac 1 -ar 16000 out.wav`). Without it those rows are left out.

## The clips

They are downloaded from their sources and are not in this repository.

`clips.json` names 614 clips of the test part of
[FLEURS](https://huggingface.co/datasets/google/fleurs) (Conneau et al., 2022; CC BY 4.0).

- `tuned`: used while the engine was being adjusted. `make` never uses them.
- `unseen`: the rest. The engine was not adjusted with them.
- `onsets`: where the voice starts in 48 of the unseen clips, in seconds. They were read on
  spectrograms at 1 ms per pixel, without knowing what the app had answered. The reading was
  made by the AI model that wrote this version, not by a person, and its own error was not
  measured.
- `terms`: names that are said in the `clean` recording of that language.

`accents.json` names 132 sentences of
[Crowdsourcing Latin American Spanish for Low-Resource Text-to-Speech](https://aclanthology.org/2020.lrec-1.801/)
(Guevara-Rukoz et al., 2020; CC BY-SA 4.0), OpenSLR [61](https://openslr.org/61/) and
[71 to 75](https://openslr.org/resources.php): Argentina, Chile, Colombia, Peru, Puerto Rico
and Venezuela. Every sentence is by a different speaker where there are enough of them. Only
those sentences are read out of archives of up to a gigabyte.

## How it counts

"Wrong words" is the word error rate: words changed, missing or extra, divided by the words
of the sentence, without capitals or punctuation. Numbers count as wrong when the app writes
`15` and the text says `fifteen`. Japanese and Chinese are counted by character.
