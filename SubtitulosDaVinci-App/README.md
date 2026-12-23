# Subtítulos DaVinci App

Modified version of [AutoSubs](https://github.com/tmoroney/auto-subs) by [Tom Moroney (@tmoroney)](https://github.com/tmoroney) (MIT).

The desktop app: a React interface and a Rust backend in one Tauri program, which is also
the command line. This page says how it is made and where things are. To use the app, read
the [README](../README.md); to build it, [CONTRIBUTING](../CONTRIBUTING.md).

- [Local subtitles: design and contracts](../docs/local-subtitles-design.md): every rule of the automatic model, the times and the messages with Resolve
- [CLI guide](../CLI.md)
- [Resolve integration](../Resolve-Integration/README.md) and [Adobe extension](../Adobe-Extension/README.md)
- [AGENTS.md](../AGENTS.md)

## What it is made of

- **Interface:** React and TypeScript (Vite), controls built on ui-sdk
- **Program:** Tauri 2, Rust with Tokio
- **Speech recognition:** whisper.cpp through whisper-rs, and ONNX Runtime for Parakeet, Moonshine, Canary and the others
- **Voice detection:** Silero VAD
- **Speakers:** Sortformer or pyannote
- **Reading audio and video:** Symphonia. No FFmpeg

## Architecture

```mermaid
graph TB
    subgraph Interface ["Interface (React + TypeScript)"]
        UI[Panes and dialogs]
        CTX[Contexts and stores]
        UI <--> CTX
    end

    subgraph Program ["Program (Rust)"]
        CMD[Tauri commands]
        CLI[Command line]
        AI[audio-input crate<br><i>any file to 16 kHz mono</i>]
        RB[Resolve bridge]
        AB[Adobe bridge]
    end

    subgraph Engine ["transcription-engine crate"]
        AUTO[Automatic model<br><i>voice, language, router, times</i>]
        ONE[A single model]
        SPK[Speakers]
        FMT[Formatter<br><i>phrases, lines, times</i>]
        MM[Model manager<br><i>download, import, SHA-256</i>]
    end

    CTX <-->|IPC| CMD
    CMD --> AI --> AUTO & ONE --> FMT
    CLI --> AI
    CMD --> SPK
    MM -->|only when asked| HF[Hugging Face]
    CMD --> RB <-->|JSON files| LUA[SubtitulosDaVinci.lua<br><i>inside DaVinci Resolve</i>]
    CMD --> AB <-->|WebSocket on 127.0.0.1:8185| CEP[Extension<br><i>inside Premiere Pro and After Effects</i>]
```

**A transcription, from beginning to end**

1. The user picks a file, or the active timeline. For a timeline, the editor exports its audio.
2. `audio-input` reads it as 16 kHz mono, on the file's own clock.
3. The engine finds the voices, detects the language, chooses the recogniser for each stretch and checks its text. With another model than Automatic, that model does all of it.
4. The formatter makes subtitles: phrases, lines, reading speed, whole frames.
5. Drafts and progress reach the interface as events; the command returns the transcript.
6. The user reviews it and inserts it in the timeline, or saves it as SRT, VTT or text.

---

## Key directories

| Directory | Purpose |
|---|---|
| `src/` | React interface: components, contexts, hooks, stores and helpers in `lib/` |
| `src/components/` | By what is on screen: `panes/` (setup, source, running, queue, subtitles, output), `shared/`, `dialogs/`, and `kit/` (the shared controls) |
| `src/contexts/` | Workflows and state (transcript, progress, models, settings, editors) |
| `src-tauri/src/` | Commands, command line, bridges with the editors, logging |
| `src-tauri/crates/audio-input/` | Reads audio and video files |
| `src-tauri/crates/transcription-engine/` | Recognition, languages, times, subtitles, models |
| `src-tauri/crates/transcription-engine/src/auto/` | The automatic model |
| `src-tauri/crates/diarize/` | Who speaks |
| `src-tauri/resources/` | The script for DaVinci Resolve and its caption template |
| `src-tauri/{macos,windows,linux}/` | What each installer needs |
| `models.json` | Every model: files, SHA-256, licence, languages. Used by the interface and the engine |
| `scripts/` | Development, installers and their checks |

## Finding UI Code

`src/components/` follows the screen:

| Folder | What's in it |
|---|---|
| `panes/setup/` | The left pane: transcription settings, Format, Speakers, models (`setup-pane.tsx`) |
| `panes/source/` | The right pane before a run: Timeline/File, file list, Generate (`source-pane.tsx`) |
| `panes/running/` | The right pane during a run (`running-pane.tsx`) |
| `panes/queue/` | The right pane for a batch of files (`queue-pane.tsx`) |
| `panes/subtitles/` | The right pane after a run: search, subtitle list (`subtitles-pane.tsx`) |
| `panes/output/` | The captions page: style, presets, send to timeline (`output-pane.tsx`) |
| `shared/` | Pieces several panes use: pane header, editor picker, export and history popovers |
| `dialogs/` | Modal windows |
| `kit/` | The controls everything is built from, styled in `kit/styles/` (one CSS file per control) |

**Region names.** Each pane's main areas carry a `data-region` attribute named `<pane>-<area>`, such as `source-actions` (the Generate button row), `subtitles-search` or `setup-format`. To find the code for something on screen:

1. Run `npm run dev` (or `npm run dev:frontend` for the browser).
2. Press **Alt+R** (Option+R on macOS). Every region gets a dashed outline, and the one under the pointer shows its path, e.g. `setup-pane › setup-body › setup-format`.
3. Search the code for the last name in the path.

Spacing *between* things usually lives on the region itself (its `gap` or padding), and the look of a control lives in its file in `kit/styles/` (`buttons.css`, `segmented.css`, `popups.css` and so on). When you add a new area, give it a name in the same pattern. The names are for finding code only, so don't style or select on them.

**Controls and sizes.** Build with the kit (`@/components/kit`) and size controls with their `size` prop (`sm` 28px, `md` 32px, `lg` 40px, and `xl` 48px for a pane's main action) rather than height classes, so a row of controls lines up. The heights are the `--control-*` variables in `kit/styles/tokens.css`. Transitions use the `--motion-*` durations and easing in the same file, never a hard-coded `ms` value, so every popup opens at the same pace. Popover triggers open on press, like menus. `#kit` in `npm run dev:frontend` shows every control at every size.

**Checking UI changes.** The app needs Tauri, so a plain browser shows nothing. With `npm run dev:frontend` two addresses do:

- `/?mock` is the whole app against a pretend backend (`src/dev/mock-backend.ts`): Resolve with a timeline, models, a transcription, inserting. Its first lines say what to add to the address, such as `&lang=es`, `&theme=dark` or `&fail=transcribe_audio:models_missing`.
- `/#kit` (`src/dev/kit-preview.tsx`) shows the kit's controls at every size, in light and dark. When you add or change a kit control, add it there.

What the pretend backend can't tell (the window, files, the engine, Resolve) needs `npm run dev`.

**Building kit controls.** Kit controls wrap ui-sdk parts imported from their entries (`@ui-sdk/react/menu`, docs in `node_modules/@ui-sdk/react/docs/`) and are styled in `kit/styles/` by class and `data-slot` attributes. A new control gets its own CSS file there, imported from `kit.css`. Turn a button into a trigger with `render={<PillButton />}` (there's no `asChild`), use `onSelect` on menu items, and `toast` from `@ui-sdk/react/toast`. Don't add a second component library or a `components/ui` folder.

## Where the app keeps things

| | macOS | Windows | Linux |
|---|---|---|---|
| Models | `~/Library/Application Support/com.subtitulosdavinci/models` | `%LOCALAPPDATA%\com.subtitulosdavinci\models` | `~/.local/share/com.subtitulosdavinci/models` |
| Transcripts | `~/Library/Application Support/com.subtitulosdavinci/Transcripts` | `%LOCALAPPDATA%\com.subtitulosdavinci\Transcripts` | `~/.local/share/com.subtitulosdavinci/Transcripts` |
| Settings | `~/Library/Application Support/com.subtitulosdavinci` | `%APPDATA%\com.subtitulosdavinci` | `~/.local/share/com.subtitulosdavinci` |
| Logs | `~/Library/Logs/com.subtitulosdavinci` | `%LOCALAPPDATA%\com.subtitulosdavinci\logs` | `~/.local/share/com.subtitulosdavinci/logs` |

The audio of a transcript is kept while the app is open, to play it and to transcribe a
section again. It is deleted when the app closes.
