# Subtítulos DaVinci agent guide

Subtítulos DaVinci (a modified version of [AutoSubs](https://github.com/tmoroney/auto-subs) by Tom Moroney, MIT) is a local-first Tauri v2 app (React + Rust) for generating subtitles. It runs standalone or integrates with DaVinci Resolve and Adobe Premiere Pro / After Effects.

## How the app fits together

Paths below are relative to `SubtitulosDaVinci-App/` unless noted.

- **Desktop shell:** React runs in a Tauri webview, not against a web server API. Start in `src/App.tsx` for pane routing, `src/contexts/` for app workflows, and `src-tauri/src/main.rs` for the production IPC command registry.
- **Transcription:** `TranscriptionRunContext.tsx` uses a local file or asks the active editor to export timeline audio. Both paths call the same `transcribe_audio` command (`transcription_api.rs`), which runs the native `transcription-engine` crate. Tauri events carry progress and draft segments; the command returns the final transcript. The editor exports audio and receives captions; it does not run the models. The default model, `auto`, detects the language and sends each stretch of speech to Parakeet or Whisper. Its rules, the times and every message between the parts are in the [design document](docs/local-subtitles-design.md).
- **CLI:** `subtitulos-davinci <file>` runs the same binary headlessly, without the React UI or an editor; no arguments launches the desktop app. The CLI entry point is `src-tauri/src/cli.rs`. On macOS and Windows, **Settings > Command-line tool** optionally adds the command to `PATH`; Linux packages already put it there. See the [CLI guide](CLI.md).
- **Resolve:** `src/api/resolve-api.ts` calls `resolve_bridge.rs`, which exchanges JSON files with sandboxed Lua (`resources/modules/` under `src-tauri/`; `subtitulos_davinci_core.lua` has the handlers). There is no socket server. Start the launcher from Resolve's Workspace > Scripts once per Resolve session; restarting Subtítulos DaVinci does not restart the resident Lua loop.
- **Adobe:** `src/api/adobe-api.ts` calls `adobe_bridge.rs`, the app's loopback WebSocket server on `8185`. The CEP panel in `Adobe-Extension/` at the repo root is the client and calls scripts inside the editor. For connection issues, check that the panel is running as well as the desktop app.

## Directory map

```text
.
|-- SubtitulosDaVinci-App/
|   |-- src/                         React desktop UI
|   |   |-- api/                     Editor IPC adapters
|   |   |-- components/
|   |   |   |-- kit/                 Purple-themed UI controls built on ui-sdk
|   |   |   `-- panes/               Screen and pane components
|   |   |-- contexts/                App workflows and state
|   |   `-- i18n/                    UI translations
|   `-- src-tauri/
|       |-- src/                     Rust commands and editor bridges
|       |-- crates/                  Audio reader, transcription engine, diarization
|       `-- resources/modules/       Lua that runs inside Resolve
|-- Adobe-Extension/                 CEP panel and Adobe host scripts
|-- Resolve-Integration/             Fusion macro, diagnostics and Resolve integration docs
|-- docs/                            Design, measurements, Arch Linux
`-- evaluation/                      Measures the finished app with public recordings
```

## Development

- In `SubtitulosDaVinci-App/`: `npm install`; `npm run dev` selects the platform's Cargo features. `npm run dev:frontend` is enough for the interface: `/?mock` runs the whole app in a browser against a pretend backend, and `/#kit` shows the controls. `npm run build:web` type-checks and builds the frontend.
- Tests, from `SubtitulosDaVinci-App/`: `npm test` (Node), `npm run test:lua` (the Resolve script against a model of Resolve) and `cargo test --workspace` in `src-tauri/`. After changing the engine, measure it with [`evaluation/`](evaluation/README.md).
- In `Adobe-Extension/`: `npm install` and `npm run build` for the CEP extension.
- For Resolve Lua, parse without executing: `luajit -bl <file> /dev/null`. Install the dev launcher with `npm run setup-resolve` from `SubtitulosDaVinci-App/`.
- For prerequisites and native builds, see [CONTRIBUTING.md](CONTRIBUTING.md#what-you-need).

## Rules that are easy to miss

- Everything runs on the user's computer. The only network use is downloading a model that the user accepted; add no other request, account, key or statistic.
- Never delete, move or overwrite what is on the user's timeline. Captions go on a new track, are read back and compared, and a failure removes only what the app added.
- Errors reach the interface as `code: sentence`. A new code needs its text under `errors` in the locales.
- Propagate native engine errors as Rust `Result`s so Tauri can reject the frontend call rather than crash.
- For any UI change, use the [ui-sdk skill](.claude/skills/ui-sdk/SKILL.md). ui-sdk supplies interaction primitives such as keyboard navigation, focus, and popup dismissal; Subtítulos DaVinci builds its own styled controls on top in `src/components/kit/`. Reuse those controls and their `size` prop instead of reimplementing behavior. Use `data-region` to find UI code, not to style it.
- Add or remove UI translation keys in all eight locales together. For compact UI, cap titles at 25 characters and descriptions at 60 in every locale. Use plain language and no em or en dashes.
- Resolve caption logic must handle both the bundled Fusion macro and user-supplied Text+ / Fusion titles. Use `src/lib/caption-style.ts` for what the app sends and `caption_style.lua` for what Resolve applies; don't branch separately in send, restyle, and preview. Fusion owns style editing; skip unknown preset keys rather than adding migrations.

## Read only what applies

- React layout, component kit, Alt+R region finder: [Finding UI code](SubtitulosDaVinci-App/README.md#finding-ui-code).
- UI copy and locale checks: [Translation guide](SubtitulosDaVinci-App/src/i18n/README.md).
- For Resolve integration work, read the [Resolve integration guide](Resolve-Integration/README.md#integration-constraints). For Resolve scripting or Fusion authoring, use the [davinci-resolve-fusion skill](.claude/skills/davinci-resolve-fusion/SKILL.md).
- Fusion macros, presets, and previews: [Caption styles](Resolve-Integration/docs/caption-styles.md).
- Adobe panel setup and host scripting: [Adobe extension](Adobe-Extension/README.md).
- Rust engine and app layout: [App architecture](SubtitulosDaVinci-App/README.md#architecture).
