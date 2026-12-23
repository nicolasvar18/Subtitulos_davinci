# Subtítulos DaVinci

**English** · [Español](README.es.md)

Subtitles for DaVinci Resolve, made on your computer. No cloud, no accounts, nothing to pay.

The app takes the audio of your timeline, detects the language spoken, transcribes it and
puts the subtitles where they belong. It also works with single files, and with Premiere Pro
and After Effects. > **Modified version of [AutoSubs](https://github.com/tmoroney/auto-subs)** by
> **[Tom Moroney (@tmoroney)](https://github.com/tmoroney)** (MIT licence). Renamed, rebranded in
> purple and reorganized so it can be installed alongside the original AutoSubs without conflicts.

<img width="820" alt="Subtítulos DaVinci with a transcript open" src="docs/images/review-en.png">

- **Detects the language on its own**, one or several in the same recording.
- **Transcribes on your computer** with Parakeet TDT 0.6B v3 in 25 languages, and with Whisper in the rest. If you prefer another, there are 29 models to choose from.
- **Subtitles ready to publish**: whole phrases, two lines at most, a careful reading speed and times fitted to the voice.
- **Two ways to put them in Resolve**: Text+ titles with a style, or Resolve's own subtitle track. Always on a new track, and the app checks every one.
- **Editor**: correct, split, join, find and replace, listen to any part, and go only through what is doubtful.
- Works with **DaVinci Resolve, free and Studio**, on **Windows, macOS and Linux**.

## Repository Structure

```text
.
|-- SubtitulosDaVinci-App/    Desktop app (Tauri 2 + React + Rust + CLI)
|   |-- src/                  React UI (purple theme, 8 locales, ui-sdk kit)
|   |-- src-tauri/            Rust backend, ASR crates, Resolve Lua bridge
|   |-- scripts/              Build, installer and verification scripts
|   `-- tests/                Lua mock tests for DaVinci Resolve
|-- Resolve-Integration/      Fusion macro, diagnostics and Resolve docs
|-- Adobe-Extension/          CEP panel for Premiere Pro and After Effects
|-- docs/                     Architecture, measurements, images and plans
|-- evaluation/               Quality benchmark harness (FLEURS / OpenSLR)
|-- licenses/                 Third-party runtime license texts
`-- Mac-Package/              macOS .pkg postinstall script
```

## Differences from Original AutoSubs

- Purple visual identity (`#7C3AED` / `#8B5CF6`) and new app icon to distinguish it from the original blue AutoSubs.
- Independent product name, app ID (`com.subtitulosdavinci`), CLI (`subtitulos-davinci`), data folders, Adobe CEP ID (`com.subtitulosdavinci.adobe`) and Resolve script (`SubtitulosDaVinci.lua`) so both apps can coexist safely.
- Repository flattened to the root (`auto-subs-main/` removed) and cleaned up (`plans/` moved under `docs/plans/`, obsolete duplicate scripts removed).

## Install

Download the file for your system from
[Releases](https://github.com/nicolasvar18/Subtitulos_davinci/releases/latest):

| System | File |
|---|---|
| Windows 10 and 11 (64 bits) | `SubtitulosDaVinci-…-windows-x64.exe` |
| macOS 13.3 or later, Apple Silicon | `SubtitulosDaVinci-…-macos-arm64.dmg` |
| macOS 13.4 or later, Intel | `SubtitulosDaVinci-…-macos-intel.dmg` |
| Ubuntu 22.04, Debian 12 or later | `SubtitulosDaVinci-…-linux-x64.deb` |
| Fedora | `SubtitulosDaVinci-…-linux-x64.rpm` |
| Rocky Linux or RHEL 8, 9 and 10, Arch and others | `SubtitulosDaVinci-…-linux-x64.AppImage` |

On Windows, Linux and Intel Macs the processor needs AVX2, which nearly all have since 2015.
Count on 4 GB of free memory, and 1 GB of disk for the models.

You don't need to install Python, FFmpeg or anything else.

### The warnings from your system

The installers are not signed: Apple's and Microsoft's certificates have to be paid every
year. That is why the system warns you the first time. To know that the file is the original,
compare its SHA-256 with the one in `SHA256SUMS.txt`, on the same download page.

- **Windows**: in "Windows protected your PC", press **More info** and **Run anyway**.
- **macOS**: drag the app to **Applications** and open it. macOS stops it: press **Done**, open **System Settings > Privacy & Security**, scroll down and press **Open Anyway**. It only happens once.
- **Linux**: `sudo apt install ./AutoSubs-….deb`, `sudo dnf install ./AutoSubs-….rpm`, or make the AppImage executable (`chmod +x`) and open it.

## The first time

**The models.** The first time you transcribe, the app tells you which models are missing, how
much space they take (810 MB for Automatic), who made them and under which licence, and
downloads them only if you accept. If the download stops, it carries on where it was. After
that it needs no internet.

**Without internet.** On another computer, copy the app's folder of models
([where it is](SubtitulosDaVinci-App/README.md#where-the-app-keeps-things)) or download the files from
Hugging Face. On the one without internet, open the list of models and choose
**Import from folder…** The app knows them by their content.

## With DaVinci Resolve

1. **Connect.** Open your project. In Resolve's menu choose **Workspace > Scripts > SubtitulosDaVinci**. It has to be done once each time you open Resolve. Your timeline shows up in the app.
2. **Configure.** Choose the whole timeline or the part between the In and Out points, and which tracks have dialogue. The language is detected on its own; if they speak more than one, choose **Several languages**. Choose the style too: Standard, YouTube, Vertical, Broadcast, Film & TV or Custom.
3. **Transcribe.** Resolve exports only the audio, and the app leaves your tracks, marks, page and render settings as they were.
4. **Review.** Correct what needs it. The **Review** filter shows only what is doubtful.
5. **Insert.** Choose one of the two ways:

| | Text+ titles | Subtitle track |
|---|---|---|
| What they are | A title for each subtitle | Resolve's own subtitles |
| They are placed | On their own | With two clicks of yours: the app tells you which |
| Style | Font, colour, border and animation by word; edited in the inspector | The track's |
| Good for | Social media, a striking style | Delivering subtitles apart (SRT, CEA-608) and long videos |

The two clicks are needed because Resolve 21 doesn't let an app insert native subtitles: it
says that it did, and inserts nothing. The app waits, checks the result and tells you if any
is missing.

With more than 500 subtitles use the track: Resolve keeps up to 9 MB of memory for each
Text+ title until you open another project or close it.

**What it never does.** It doesn't delete, move or cover anything on your timeline. If
something fails or you stop it, it removes only what it added.

> DaVinci Resolve from the Mac App Store is not supported. Use the one from
> [blackmagicdesign.com](https://www.blackmagicdesign.com/products/davinciresolve/).

## With a file, Premiere Pro or After Effects

- **File.** Choose **File** and drop one or several, of audio or video. It exports SRT, VTT, text or JSON.
- **Premiere Pro and After Effects**, on Windows and macOS. Choose the editor in the app: it installs its extension and connects on its own. In Premiere the subtitles arrive as a caption track; in After Effects, as text layers.
- **Terminal.** `subtitulos-davinci interview.mp4 -o interview.srt`. [Every option](CLI.md).

## Styles

| Style | Lines | Line length | Characters per second | Duration |
|---|---|---|---|---|
| Standard | 2 | 42 characters | 17 | 0.83 to 7 s |
| YouTube | 1 | 42 characters | 20 | 0.83 to 7 s |
| Vertical (Reels, TikTok) | 1 | 3 words | 20 | 0.83 to 7 s |
| Broadcast | 2 | 37 characters | 17 | 1 to 7 s |
| Film & TV | 2 | 42 characters | 20 | 0.83 to 7 s |

Every value can be changed in **Custom**. Chinese, Japanese, Korean and Thai have their own
limits and their own rules for breaking lines. The app never changes the words to make them
fit.

In a vertical video the Text+ titles go higher, so that the description and the buttons of
TikTok, Reels and Shorts don't cover them. On the subtitle track, raise them yourself: select
the track and change the position in the inspector.

## What to expect

- **Parakeet's languages**: Bulgarian, Croatian, Czech, Danish, Dutch, English, Estonian, Finnish, French, German, Greek, Hungarian, Italian, Latvian, Lithuanian, Maltese, Polish, Portuguese, Romanian, Russian, Slovak, Slovenian, Spanish, Swedish and Ukrainian. They come out best.
- **The rest** are written by Whisper base, which is small and makes more mistakes, above all in Arabic and Hindi. For those, choose a larger Whisper model in the list.
- **Measured**: wrong words by language, times, noise, music and silence, in [measurements.md](docs/measurements.md).
- **Tested** in the free DaVinci Resolve 21.0.4.5 on macOS. Other versions, Studio, Windows and Linux have a [checklist](Resolve-Integration/docs/manual-checklist.md) still to be done.

**Limits**

- With music as loud as the voice more words are wrong, up to one in five.
- If two people speak at once, only one comes out.
- Automatic doesn't translate. Whisper can translate into English, and Canary between its languages.
- It doesn't read files with Dolby audio, nor AVI, MXF, MPEG-TS or WMA, unless FFmpeg is already installed on your computer.

## If something goes wrong

| What happens | What to do |
|---|---|
| SubtitulosDaVinci is not in Resolve's menu | Open the app once: the entry appears by itself within seconds, also with Resolve open. The menu only shows with a project open. |
| The app says "Not connected" | Run the script again from the menu: it has to be done each time Resolve is opened. |
| "Resolve is not answering" | Stop the playback in Resolve and close its open windows: until then it keeps the app waiting. It goes on by itself in a few seconds. |
| "Resolve did not start the export" (above all on Linux) | In Resolve, **Preferences > System > Media Storage**, add your `Videos` folder. Empty the render queue and restart Resolve. |
| Words are missing | Transcribe that part again from the subtitle's menu. Check too that you chose the right dialogue track. |
| A name comes out wrong | Add it to **Key terms** before transcribing, written the way you want to see it. |
| The language is not the one they speak | Choose **Fixed language** or **Only these languages** and run it again. You can also correct only a part. |
| The subtitles come out as empty boxes | The font doesn't have those letters. The app changes the font on its own if it can; if not, install a [Noto](https://fonts.google.com/noto) for that language. |
| Nothing shows up when inserting in the native track | Use the menu's **Using Timecode** option, and don't delete the empty track that the app creates. |
| "Only Whisper was used" | There was no memory for Parakeet. Close other apps and run it again. |
| It doesn't open on Windows | Install [WebView2](https://developer.microsoft.com/microsoft-edge/webview2/) if your computer had no internet during the installation. |
| The window is blank (Linux) | Open it with `GDK_BACKEND=x11`. |

If that doesn't solve it, use the button that copies the diagnostic, in the error, and
[tell us here](https://github.com/nicolasvar18/Subtitulos_davinci/issues). The diagnostic has
neither your subtitles nor your user name.

## Privacy

Your audio and your text don't leave your computer. There are no accounts, keys or
statistics. The app only goes online to download the models that you accept, from Hugging
Face. The audio that Resolve exports is deleted at the end, and that of each transcript when
the app closes.

## Uninstall

- **Windows**: **Settings > Apps > SubtitulosDaVinci > Uninstall**.
- **macOS**: in the app, **Settings > Remove from this computer**. Then take SubtitulosDaVinci to the Bin.
- **Linux**: `sudo apt remove subtitulos-davinci` or `sudo dnf remove subtitulos-davinci`. With the AppImage, **Settings > Remove from this computer** and delete the file.

They all remove the script for Resolve too. Your transcripts stay unless you ask otherwise:
on Windows, with the box **Delete the application data**, which deletes the models as well; on
macOS and with the AppImage, the app asks you. The Linux packages leave the models and the
transcripts in [their folders](SubtitulosDaVinci-App/README.md#where-the-app-keeps-things).

## The models

**Automatic** is the default and the one we recommend. The others are chosen in the app's list
of models. Accuracy is from 1 to 5, according to the original AutoSubs authors.

| Model | Size | Languages | Accuracy |
|---|---|---|---|
| **auto** (Parakeet and Whisper base) | 810 MB | Nearly 100 | 4.5 |
| parakeet | 660 MB | 25 European | 5 |
| orukeet | 672 MB | 25 European | 5 |
| canary | 1 GB | 25 European; translates between them | 5 |
| cohere, cohere-2, cohere-2-nano | 2, 3.5 and 0.9 GB | 14: Arabic, Chinese, Japanese, Korean… | 5, 5 and 4.5 |
| large-v3, large-v3-turbo | 3.1 and 1.6 GB | Nearly 100 | 5 and 4.5 |
| medium, small, base, tiny | 1.5 GB, 480, 150 and 80 MB | Nearly 100, or only English (`.en`) | 4, 3, 1 and 1 |
| sense-voice | 230 MB | Chinese, Cantonese, Japanese, Korean, English | 4 |
| gigaam-v3, gigaam-v4-ctc | 225 and 242 MB | Russian (v4, English too) | 5 and not rated |
| gigaam-multilingual | 592 MB | Russian, Kazakh, Kyrgyz, Uzbek, English | 4 |
| omni-asr-1b-ctc | 3.9 GB | Over 1600, without punctuation | 3.5 |
| moonshine-base, moonshine-tiny | 67 and 32 MB | English | 2 and 1 |
| moonshine-tiny-… | 151 MB each | Arabic, Chinese, Japanese, Korean, Ukrainian, Vietnamese. **Non-commercial** | 2 to 3 |

## Licence and credits

The code is free, under the [MIT licence](LICENSE). This is a modified version of [AutoSubs](https://github.com/tmoroney/auto-subs) by
[Tom Moroney (@tmoroney)](https://github.com/tmoroney) (starting from 3.11.0).

The speech recognition is by others: [Parakeet TDT 0.6B v3](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3)
by NVIDIA (CC BY 4.0), [Whisper](https://github.com/openai/whisper) by OpenAI (MIT) and
[Silero VAD](https://github.com/snakers4/silero-vad) (MIT). The full list, with the licence of
each model and each library, is in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

To build it or change something, read [CONTRIBUTING.md](CONTRIBUTING.md).

DaVinci Resolve is a trademark of Blackmagic Design, and Premiere Pro and After Effects are
Adobe's. This project has nothing to do with either.
