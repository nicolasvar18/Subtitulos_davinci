# Subtítulos DaVinci Command Line Interface

Subtítulos DaVinci (modified from [AutoSubs](https://github.com/tmoroney/auto-subs) by Tom Moroney, MIT) can run from the terminal without opening a window, so scripts, AI agents and
people who live in the terminal can transcribe files directly. With a file it prints the
result and exits: `0` success, `1` something failed, `2` the command was not understood.
With **no** arguments it opens the app.

## Basic usage

```bash
# Readable transcript in the terminal. The language is detected.
subtitulos-davinci interview.mp4

# The first time: download the models that are missing (about 810 MB)
subtitulos-davinci interview.mp4 --download

# Subtitles. The extension says the format.
subtitulos-davinci interview.mp4 -o interview.srt
subtitulos-davinci interview.mp4 -o interview.vtt --style vertical --frame-rate 29.97

# Everything that is known about each word and subtitle
subtitulos-davinci interview.mp4 -o interview.json

# Who says what
subtitulos-davinci interview.mp4 --diarize --max-speakers 2

subtitulos-davinci --help
subtitulos-davinci --version
```

## Language

- `--lang es`: the language is known. Without it, it is detected from the sound.
- `--multi-language`: the speakers change language. It is decided for each stretch.
- `--languages es,en`: only choose from these when detecting.

The last two are for the `auto` model.

## Models

`--model` takes any model of the app; `subtitulos-davinci --list-models` prints them. The default is
`auto`, which transcribes with Parakeet TDT 0.6B v3 in its 25 languages and with Whisper
base in the rest.

**Nothing is downloaded on its own.** If a model is missing the command stops and says so;
`--download` downloads it. A computer without internet can copy the models from a folder,
whatever it is called or however its files are arranged: they are recognised by their
content.

```bash
subtitulos-davinci --import-models /media/usb/models
```

## Options

**Subtitles**

| Option | What it does |
|---|---|
| `--style` | `standard` (default), `youtube`, `vertical`, `broadcast` or `film` |
| `--frame-rate` | Frame rate of the video, such as `23.976` or `25`, to leave whole frames between subtitles |
| `--density` | `less`, `standard`, `more`, `single` or `custom`. Used instead of `--style` |
| `--max-lines` | Most lines in a subtitle |
| `--max-chars-per-line`, `--max-words-per-line` | With `--density custom` |
| `--text-case` | `none`, `lowercase`, `uppercase` or `titlecase` |
| `--remove-punctuation` | Without punctuation |

**Speakers**

| Option | What it does |
|---|---|
| `--diarize` | Says who speaks |
| `--max-speakers` | Never more than these |
| `--diarize-model` | `sortformer` (default, up to 8 speakers) or `pyannote` (lighter, any number) |

**Translation**

| Option | What it does |
|---|---|
| `--translate` | Whisper into English, or Canary between its languages. `auto` doesn't translate |
| `--target-language` | With Canary, the language to translate into |

**Recognition**

| Option | What it does |
|---|---|
| `--gpu` | Uses the graphics card. Without it, only the processor |
| `--no-vad` | Doesn't look for the voices first. For other models than `auto`, if words are missed |
| `--no-dtw` | Doesn't refine the word times of Whisper |
| `--forced-alignment` | Refines word times with the optional MMS model, for noncommercial use only |
| `--prompt` | Names and terms separated by commas, written the way they should come out: `"DaVinci Resolve, Usaquén"` |

## Formats

| Format | Contents |
|---|---|
| `text` *(default)* | Readable transcript: `[HH:MM:SS] Speaker N: …`, a paragraph for each turn |
| `srt`, `vtt` | Subtitles in UTF-8, from zero |
| `json` | Subtitles, words with their times and confidence, languages found, and what is worth reviewing |

`--format` sets it; without it, the extension of `--output` does.

In the JSON, `segments` are the finished subtitles and `originalSegments` the text as it was
recognised. The fields are described in
[docs/local-subtitles-design.md](docs/local-subtitles-design.md#per-segment-metadata).

## What it prints

Only the result goes to **stdout**, so `subtitulos-davinci file.mp4 -f srt > out.srt` works. Progress,
the language found and warnings go to **stderr**: a bar in a terminal, one line for each stage
otherwise. An error is one line of JSON there: `{ "error": "models_missing: …" }`.

On Windows the prompt may come back before the command has finished printing; `start /wait`
or `-o` avoid it.

## Having the `subtitulos-davinci` command

- **Linux**: the `.deb` and `.rpm` packages install it. With the AppImage, the file itself is
  the command: `./SubtitulosDaVinci-4.0.0-linux-x64.AppImage interview.mp4`. It needs a graphical
  session; on a server, run it with `xvfb-run`.
- **macOS and Windows**: **Settings > Command line > Install** in the app. On a Mac it makes a
  link in `/usr/local/bin` and may ask for your password; on Windows it adds the app's folder
  to your `PATH`. **Remove** undoes it.

## Related documentation

- [README](README.md): installation and use
- [Contributing](CONTRIBUTING.md): how to build it
- [SubtitulosDaVinci-App README](SubtitulosDaVinci-App/README.md): how it is made
