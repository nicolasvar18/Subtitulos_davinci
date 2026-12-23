# Third-party notices

This repository (**Subtítulos DaVinci**) is a modified version of [AutoSubs](https://github.com/tmoroney/auto-subs)
by [Tom Moroney (@tmoroney)](https://github.com/tmoroney), under the [MIT licence](LICENSE), which also covers all modifications.

This page is the summary. Every installer carries `THIRD_PARTY_LICENSES.txt`, with the
full licence of each library in it (`npm run build:tauri-prep` writes it from what the
build really uses, and stops if one is missing).

## Speech models

The installers don't contain any model. The app downloads them from Hugging Face after
asking, shows these licences before it does, and checks the SHA-256 of every file.

| Model in the app | Made by | Licence | Commercial use |
| --- | --- | --- | --- |
| `orukeet` | Orukeet by Oruk, a fine-tune of NVIDIA Parakeet TDT 0.6B v3 (CC BY 4.0) | [CC-BY-SA-4.0](https://creativecommons.org/licenses/by-sa/4.0/) | Yes |
| `parakeet` | NVIDIA Parakeet TDT 0.6B v3; ONNX conversion by istupakov | [CC-BY-4.0](https://creativecommons.org/licenses/by/4.0/) | Yes |
| `tiny`, `tiny.en`, `base`, `base.en`, `small`, `small.en`, `medium`, `medium.en`, `large-v3-turbo`, `large-v3` | OpenAI Whisper; GGML conversion by the whisper.cpp authors | [MIT](https://github.com/openai/whisper/blob/main/LICENSE) | Yes |
| `moonshine-tiny`, `moonshine-base` | Moonshine by Moonshine AI (Useful Sensors) | [MIT](https://github.com/moonshine-ai/moonshine/blob/main/LICENSE) | Yes |
| `moonshine-tiny-ar`, `moonshine-tiny-zh`, `moonshine-tiny-ja`, `moonshine-tiny-ko`, `moonshine-tiny-uk`, `moonshine-tiny-vi` | Moonshine by Moonshine AI (Useful Sensors) | [Moonshine Community](https://github.com/moonshine-ai/moonshine/blob/main/LICENSE) | **No** |
| `sense-voice` | SenseVoiceSmall by FunAudioLLM (Alibaba Group); ONNX conversion by csukuangfj | [FunASR Model License 1.1](https://github.com/modelscope/FunASR/blob/main/MODEL_LICENSE) | Read the licence |
| `canary` | NVIDIA Canary 1B v2; ONNX conversion by istupakov | [CC-BY-4.0](https://creativecommons.org/licenses/by/4.0/) | Yes |
| `cohere` | Cohere Transcribe by Cohere Labs; ONNX conversion by cstr | [Apache-2.0](https://www.apache.org/licenses/LICENSE-2.0) | Yes |
| `gigaam-v3` | GigaAM v3 by ai-sage; ONNX conversion by istupakov | [MIT](https://huggingface.co/istupakov/gigaam-v3-onnx) | Yes |
| `gigaam-multilingual` | GigaAM Multilingual by ai-sage; ONNX conversion by istupakov | [MIT](https://huggingface.co/istupakov/gigaam-multilingual-large-ctc-onnx) | Yes |
| `omni-asr-1b-ctc` | Omnilingual ASR by Meta; ONNX conversion by csukuangfj | [Apache-2.0](https://www.apache.org/licenses/LICENSE-2.0) | Yes |
| `gigaam-v4-ctc` | GigaAM v4 by ai-sage; ONNX conversion by ai-babai (Apache-2.0, see NOTICE) | [MIT](https://huggingface.co/ai-babai/gigaam-v4-onnx/blob/main/LICENSE) | Yes |
| `cohere-2-nano` | Cohere Transcribe 2.0 Nano by Cohere Labs; ONNX conversion by tom-moroney | [Apache-2.0](https://www.apache.org/licenses/LICENSE-2.0) | Yes |
| `cohere-2` | Cohere Transcribe 2.0 by Cohere Labs; ONNX conversion by tom-moroney | [Apache-2.0](https://www.apache.org/licenses/LICENSE-2.0) | Yes |
| `silero-vad` | Silero VAD; GGML conversion by ggml-org | [MIT](https://github.com/snakers4/silero-vad/blob/master/LICENSE) | Yes |
| `speaker-diarize` | pyannote speaker-diarization-community-1; ONNX conversion by altunenes | [CC-BY-4.0](https://creativecommons.org/licenses/by/4.0/) | Yes |
| `speaker-diarize-sortformer` | NVIDIA Nemotron-3-Diarization; ONNX conversion by altunenes | [OpenMDW-1.1](https://openmdw.ai/license/1-1/) | Yes |
| `mms-forced-aligner` | Meta MMS forced-alignment model; upstream conversion by MahmoudAshraf; ONNX conversion by onnx-community | [CC-BY-NC-4.0](https://creativecommons.org/licenses/by-nc/4.0/) | **No** |

**Parakeet TDT 0.6B v3** is by NVIDIA, under
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/):
<https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3>. The app uses
[istupakov's version](https://huggingface.co/istupakov/parakeet-tdt-0.6b-v3-onnx), which
changes the format to ONNX and the precision to 8 bits. NVIDIA does not endorse this app.

The optional MMS aligner and the Moonshine models for languages other than English can't
be used commercially. The app says so before it downloads them.

## Code included in the app

| Part | Licence | Notes |
| --- | --- | --- |
| [ONNX Runtime](https://github.com/microsoft/onnxruntime) | MIT | Microsoft's own files on Linux and Intel Macs, built in elsewhere. [Its notices](licenses/onnxruntime-ThirdPartyNotices.txt) |
| [DirectML](https://www.nuget.org/packages/Microsoft.AI.DirectML) | [Microsoft](licenses/directml-LICENSE.txt) | Windows only |
| Visual C++ runtime | Microsoft | Windows only, the files Visual Studio lets programs ship |
| [whisper.cpp and ggml](https://github.com/ggml-org/whisper.cpp) | MIT | With the voice detection |
| [transcribe-rs](https://github.com/cjpais/transcribe-rs) | MIT | Copied and changed in `crates/transcription-engine` |
| [pyannote-rs](https://github.com/thewh1teagle/pyannote-rs), [parakeet-rs](https://github.com/altunenes/parakeet-rs) | MIT | Copied and changed in `crates/diarize` |
| [kaldi-native-fbank](https://github.com/csukuangfj/kaldi-native-fbank) | Apache-2.0 | |
| [BudouX](https://github.com/google/budoux) | Apache-2.0 | Its models say where a line may end in Chinese, Japanese and Thai |
| [OpenCC](https://github.com/BYVoid/OpenCC) | Apache-2.0 | Its table turns traditional Chinese characters into simplified ones |
| [Symphonia](https://github.com/pdeljanov/Symphonia) | MPL-2.0 | Reads audio and video files. Used without changes; its source code is at that address |
| [Tauri](https://github.com/tauri-apps/tauri) | MIT or Apache-2.0 | |
| [React](https://github.com/facebook/react), [ui-sdk](https://www.npmjs.com/package/@ui-sdk/react) | MIT | |
| [dkjson](http://dkolf.de/src/dkjson-lua.fsl/) | MIT | In the script for DaVinci Resolve |
| Geist and Noto fonts | OFL-1.1 | |
| CSInterface and Vulcan | [Adobe](https://github.com/Adobe-CEP/CEP-Resources) | Only in the extension for Premiere Pro and After Effects |

The AppImage for Linux also carries the libraries that the packages take from the system:
WebKitGTK, GTK and glibc (LGPL-2.1 or later), and what they need. They are the packages of
Arch Linux without changes, as separate files that can be replaced. Their names, versions,
licences and addresses are in `share/licenses/packages.txt` inside the AppImage (run it
with `--appimage-extract` to see it), and their sources in the
[Arch Linux Archive](https://archive.archlinux.org/).

## Recordings used in the tests

- `SubtitulosDaVinci-App/src-tauri/tests/speech`: three sentences of
  [FLEURS](https://huggingface.co/datasets/google/fleurs) by Google (Conneau et al.,
  2022), under CC BY 4.0. [Details](SubtitulosDaVinci-App/src-tauri/tests/speech/README.md)
- `SubtitulosDaVinci-App/src-tauri/crates/audio-input/tests/data`: tones made for the tests.
- [`evaluation`](evaluation/README.md) downloads more, which are neither here nor in the app:
  other clips of FLEURS, and sentences of the Latin American Spanish recordings by Google
  (Guevara-Rukoz et al., 2020; [OpenSLR](https://openslr.org/resources.php) 61 and 71 to
  75), under CC BY-SA 4.0.

DaVinci Resolve is a trademark of Blackmagic Design, and Premiere Pro and After Effects
are trademarks of Adobe. This project has nothing to do with either company.
