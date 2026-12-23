# Subtítulos DaVinci - DaVinci Resolve Integration

This document describes how Subtítulos DaVinci (modified from [AutoSubs](https://github.com/tmoroney/auto-subs) by Tom Moroney, MIT) integrates with DaVinci Resolve: architecture, communication protocol, Lua server, Fusion macro, and development workflow.

## Quick Navigation

**What do you want to do?**

- **Set up development environment** → [Development Workflow](#development-workflow)
- **Change Resolve integration logic** → [Lua Server](#lua-server-subtitulos_davinci_corelua)
- **Modify the animated caption** → [Caption styles](docs/caption-styles.md)
- **Understand the architecture** → [Architecture](#architecture)

## Integration constraints

- Keep the [file mailbox](#why-the-file-mailbox) as the bridge transport. Use `SDV_require` and `SDV_loadfile` to work within the Lua sandbox.
- Never look up `fu.UIManager`, even as a feature check: it opens an upgrade dialog in the free edition.
- Start the [resident bridge](#resident-server) from Workspace > Scripts, never via `fusion:Execute`, which blocks Fusion's shared script executor.
- Never pass a subtitle clip to `MediaPool:AppendToTimeline` on 21.x. It can report success and place nothing, and with `clipInfo` it has crashed Resolve 21.0.3 Free and 21.1.2 Studio ([report](https://github.com/samuelgursky/davinci-resolve-mcp/issues/335)). Import the SRT into the Media Pool and let the user insert it.
- For [caption previews](docs/caption-styles.md#editing-a-style), export a timeline frame with `Project:ExportCurrentFrameAsStill`, on the Color page. `Composition:Render` from the bridge can crash Resolve.
- Never close a clip's composition with `comp:Close()`: Resolve crashes later on. Never call `GetInput` on an input that another tool drives: Resolve stops answering.
- Change tracks and clips only on the Edit, Cut or Color page and only on the open timeline, then read them back. Elsewhere the calls return true and do nothing. See [What Resolve does not tell](#what-resolve-does-not-tell).
- Compare no text that Resolve shows to the user. Job states, clip types, and even the names of Fusion's animation curves are translated.

## Architecture

```mermaid
flowchart TD
    ReactFE[React Frontend] <-->|Tauri IPC| RustBE[Rust Backend]
    RustBE <-->|Tauri command| resolve_bridge[resolve_bridge.rs]
    resolve_bridge <-->|File mailbox| LuaServer[Lua Server in Resolve]
    LuaServer <-->|Resolve API| Resolve[DaVinci Resolve]
    LuaServer <-->|Fusion API| Fusion[Fusion Page]
    Fusion <-->|Macro| Macro[autosubs-macro.setting]
```

- **React Frontend**: UI for timeline selection, export settings, subtitle preview
- **Rust Backend (`resolve_bridge.rs`)**: writes mailbox requests and polls the mailbox for the answer
- **Lua Server (`subtitulos_davinci_core.lua`)**: file-mailbox loop running inside Resolve (Workspace > Scripts)
- **Fusion Macro (`autosubs-macro.setting`)**: Fusion template for animated captions with per-word highlighting

### Why the File Mailbox?

Resolve 21.1 (free edition) sandboxes the Lua state that runs Workspace > Scripts scripts: `io`, `ffi`, `package`, `require`, `os.execute` and `bmd.readdir` are all nil, so the old `ljsocket` HTTP server on port 56002 can no longer exist. Resolve 21.1.2 also removed `loadfile`, `dofile`, `bmd.readfile`, `fu:SavePrefs` and `fu:LoadPrefs`. The bridge is a file mailbox in a shared dir (`<data_local_dir>/com.subtitulosdavinci/resolve-bridge`), the only transport:

- **App → script**: `resolve_bridge.rs` writes `request.json` next to its place and renames it, so it is never seen half-written. An empty `cancel-<id>` stops the request that is running.
- **Script → app**: `ack.json` when it takes a request, again with the progress while it works, and `response.json` with the result.

A request and a response have a JSON header on the first line, with the protocol version, the id and the length of the body, and the JSON body on the lines after it. The body is cut every 32 KB because `ReadLine` returns at most 65535 bytes. Without `io` the script can't rename, so the length is what tells a finished file. Everything is ASCII: the app escapes other characters, and the script marks the bytes it can't name (Resolve returns ANSI code page strings on Windows).

The contents are parsed as JSON and never run. A request with another protocol version gets an error that asks to restart the script. Expired requests, repeated ids and files that stay unreadable are dropped. When the script can't write into the folder, it puts the same messages in `Fusion.prefs`, which the app looks at less often.

[`docs/local-subtitles-design.md`](../docs/local-subtitles-design.md#resolve-bridge) has the fields, the functions answered without Resolve and the error codes.

The Lua side must not use `io`, `ffi`, `package`, `require`, `loadfile`, `dofile`, `os.execute` or `bmd.readdir` directly anywhere: modules come through `SDV_require`, and files through `modules/files.lua`, which uses `io` where it exists and `fu:OpenFile` elsewhere. For requests with a `filePath`, Rust attaches the parsed JSON as `subtitleData`.

#### What 21.1.2 leaves for file access

Measured with [`diagnostics/sandbox_probe.lua`](diagnostics/sandbox_probe.lua) on Linux, and again on macOS 15 (Apple Silicon) with Resolve 21.2 free, which gives the same results apart from the `GetSubFolderList` row; the `fu:SetData` flush was not measured there. Re-run the probe when a Resolve update breaks the bridge.

| Call | Result on 21.1.2 |
|---|---|
| `fu:OpenFile(path, 1)` + `file:ReadLine()` | Reads text, line ending included, max 65535 bytes per line, nil at the end. `FILE_MODE_READ` is nil, the value is 1 |
| `file:Read(n)` | Returns a `MemBlock`, not a string. `bmd.writestring(block)` renders it as hex text |
| `fu:OpenFile(path, 2)` + `file:WriteLine(text)` | Writes text plus a line break, 1 MiB in one call works. `FILE_MODE_WRITE` is nil, the value is 2 |
| `file:Write(text)` | Silently writes nothing. `Write` only takes a `MemBlock` |
| `fu:SetData(key, value)` | Writes `Fusion.prefs` to disk at once as a side effect, so the launcher uses it where `SavePrefs` is gone. A big value lands in the file too |
| `fu:RunScript(path)` | Works, starts within 50 ms from a Scripts-menu loop, in a separate Lua state without a shared `_G`. Parses `.py` files as Lua |
| `fu:LoadComp(path, true, true, true)` | Reads a comp hidden. `comp:Save` and `comp:SaveCopyAs` are nil |
| `MediaStorage:GetSubFolderList(path)` | Empty for anything outside the registered Media Storage volumes. On macOS the boot volume is one of them (`/Volumes/Macintosh HD`), so any path under the home folder lists, as `/Volumes/Macintosh HD/Users/...` |

Older versions are not restricted like this. On 21.0.4.5 free (macOS, Apple Silicon), `io`, `require`, `ffi`, `os.execute`, `loadfile`, `dofile`, `bmd.readfile`, `bmd.readdir` and `fu:SavePrefs` all exist, and `fu:OpenFile` behaves as in the table: a 70000-byte line comes back as 65535 + 4465 bytes plus its line break, and a 1 MiB `WriteLine` works. A path with accents, Japanese, Greek or Arabic characters works too.

Never touch `fu.UIManager`, not even to test whether it exists: on the free edition that lookup alone opens the "You have reached a limitation" upgrade dialog.

### What Resolve does not tell

Measured on 21.0.4.5. Each of these calls reports success, or nothing at all:

| Call | What happens |
|---|---|
| `SetTrackEnable` on the Deliver page | Returns true, changes nothing |
| `SetMarkInOut` on the Deliver page | Loses the Out point |
| `GetRenderPresetList`, `SetRenderSettings`, `LoadRenderPreset`, `AddRenderJob` | Open the Deliver page. A render range also becomes the timeline's In/Out marks |
| `AddRenderJob` without a render location | Opens a message, and the script waits until somebody closes it |
| `DeleteRenderPreset`, of any preset | Leaves no preset chosen on the Deliver page. When that page closes, the file name goes back to the timeline's |
| `ExportRenderPreset` of a preset that comes with Resolve | Returns false |
| `SetTrackEnable`, `AddTrack`, `DeleteClips` on a timeline that isn't open | Do nothing. Its tracks all read as disabled |
| `AppendToTimeline` over an occupied slot | Returns a dead item and adds nothing |
| `AppendToTimeline` on the Cut and Color pages | Opens the Edit page |
| `AppendToTimeline` with a clip that is added | Clears the In and Out points of the timeline and leaves the playhead after the clip. Use `resolve_env.append`, which puts the points back |
| `ExportCurrentFrameAsStill` on the Edit page | Exports what the viewer shows, which may be a clip of the media pool |
| `SetSetting("timelineFrameRate", ...)` on a timeline | Takes 24, 25, 30, 50 and 60. A fractional rate only when it is the project's own |
| `GetCurrentTimecode` on the Fusion and Media pages, `GetCurrentPage` during a render | nil |
| `tool:GetData(key)` without that key | Returns no value, so `tonumber(tool:GetData(key))` is an error |
| `SetInput` on a control of the caption macro | Its script runs 30 to 330 ms later, and now and then not at all |

[`diagnostics/RESULTS-21.0.4.5.md`](diagnostics/RESULTS-21.0.4.5.md) has the measurements.

### Resident server

The user starts the bridge once per Resolve session from Workspace → Scripts → SubtitulosDaVinci. From then on it is **resident**: it keeps running after the app closes (so reopening the app reconnects immediately) and the app never starts or stops it. It runs in a process of its own, notices within a second that Resolve is gone, and leaves too.

3.10.0 tried a zero-click start: an `AutoSubs.scriptlib` in the Scripts root handed the bootstrap to `fusion:Execute()` at Resolve launch. That was removed in 3.10.1, and the app now deletes any installed copy. A loop started with `fusion:Execute` holds Fusion's shared script executor until it returns (macro control scripts, `comp:Execute` and the Console all queue behind it, and `bmd.wait` does not yield it), so every scripted macro control stopped responding and Fusion text fields dropped focus for the whole session. **Never run a long-lived loop via `fusion:Execute`.** Details: [docs/resident-bridge-fusion-regression.md](docs/resident-bridge-fusion-regression.md).

In-memory prefs keys coordinate launches (never `SavePrefs`'d). A launch checks `bridge_alive()` before starting: a fresh `Global.SubtitulosDaVinciBridge.Heartbeat` (written once a second by pre-probe loops, and once at claim time) means alive, otherwise the launch writes a unique `Global.SubtitulosDaVinciBridge.Probe` token and waits ~1.5 s for the loop to echo it into `Global.SubtitulosDaVinciBridge.ProbeAck` (the loop polls prefs ~2x/sec). The idle loop deliberately writes **no** prefs: every bound `fusion:` call is marshaled through Resolve's UI event queue, and a queued prefs event landing during Resolve's shutdown teardown crashed the app in `FusionApp::PrefsChanged` — minimal traffic is the mitigation. The winner claims `Global.SubtitulosDaVinciBridge.Owner` with a unique token (last-writer-wins after a settle window), and a running loop that sees a foreign `Owner` exits. The Utility/Dev scripts launch with `mode = "manual"` (takeover: set `Stop` to the current timestamp, wait up to 4 s for the old loop to exit and clear it, then start fresh) — so running Workspace → Scripts → SubtitulosDaVinci is the "restart the bridge" path. A loop exits when `Stop` differs from the value it read at startup, so a takeover aimed at a loop busy in a Resolve call still lands when it resumes, and never kills the replacement. Each mailbox request is claimed via `Global.SubtitulosDaVinciBridge.Claim` before handling, so two briefly-coexisting loops can't run the same request twice.

### Open from Resolve

The free 21.1 sandbox cannot launch the app: `bmd.openfileexternal` is unavailable, `fusion:Execute("!Py3: ...")` does not run Python, and UI Manager is Studio-only. Do not retry those paths.

The production launcher instead sets `Global.SubtitulosDaVinciBridge.LaunchRequest` and flushes it to `Fusion.prefs` with `SavePrefs()`, or `fu:SetData` when `SavePrefs()` is unavailable. The dev launcher does not signal the installed app. The external [`--resolve-watcher`](../SubtitulosDaVinci-App/src-tauri/src/resolve_launcher.rs) starts at login and on app startup, watches for that request, and opens or focuses Subtítulos DaVinci. The setting is on by default; disabling it writes a `resolve-launcher-disabled` marker. The Windows installer stops the watcher before checking whether the app is running.

## Communication Flow

```text
React Frontend
  → invoke('resolve_bridge', { payload, timeoutSecs })
  → Rust resolve_bridge.rs
  → write request.json into the mailbox dir
  → Lua server (subtitulos_davinci_core.lua) takes it and writes ack.json
  → Resolve/Fusion API, with progress in ack.json
  → Lua writes response.json
  → Rust checks it → result as JSON text → Frontend JSON.parse()
```

A handler that could not do its work answers:
```json
{ "error": "Short user-facing message", "code": "insert_mismatch", "detail": "Raw error" }
```

When there is no answer at all, the command fails with `{ code, message, detail }`. The frontend turns both into a `ResolveApiError` and shows a translated text for the `code`.

## Development Workflow

### Setup

```bash
# In SubtitulosDaVinci-App/
npm install
npm run setup-resolve   # generates SubtitulosDaVinci (Dev).lua in Resolve's Scripts folder
npm run dev             # starts the app in dev mode
```

### Using the Dev Launcher

1. Open DaVinci Resolve
2. Go to **Workspace → Scripts → SubtitulosDaVinci (Dev)**
3. The Lua server starts (no app window)
4. Edit files in `src-tauri/resources/modules/` and re-run the script to pick up changes
5. Re-run `npm run setup-resolve` if you move the repository

### Key Lua Files

| File | Purpose |
|---|---|
| `modules/subtitulos_davinci_core.lua` | The server loop and the handler of every function |
| `modules/mailbox.lua` | Requests, progress and answers in the mailbox folder |
| `modules/files.lua` | Reading and writing files with and without the sandbox |
| `modules/audio_export.lua` | Exports the audio and puts everything back |
| `modules/caption_plan.lua` | Which frames each caption gets, without Resolve |
| `modules/caption_insert.lua` | Adds captions on new tracks, checks them, and undoes it |
| `modules/caption_style.lua` | Everything that differs between the two caption kinds |
| `modules/caption_fit.lua` | The text size and position that keep the captions inside the frame |
| `modules/font_fallback.lua` | A font that has the characters of the text |
| `modules/speakers.lua` | Finds the speaker of a caption and their style |
| `modules/timecode.lua` | Exact frame rates, seconds, frames and timecode |
| `modules/resolve_env.lua` | Access to Resolve and Fusion that doesn't throw |
| `modules/bootstrap.lua` | Platform, module loading, and one server at a time |

### Debugging

- **Lua**: Use `print()`. The output appears in Resolve's Console (**Workspace → Console**, in Spanish **Área de trabajo → Consola de comandos**)
- **Tests without Resolve**: `npm run test:lua` in `SubtitulosDaVinci-App/` runs the script against `tests/mock_resolve.lua`, a model of Resolve that behaves as measured, with and without the sandbox. `VERBOSE=1` prints what the script says
- **Bridge**: Check Rust backend logs for `resolve_bridge` requests; the mailbox dir is `<data_local_dir>/com.subtitulosdavinci/resolve-bridge`. With the script running, `cargo test live_resolve -- --ignored --nocapture` in `src-tauri/` talks to the real Resolve and only reads
- **Sandbox**: `Resolve-Integration/diagnostics/sandbox_probe.lua` reports what the current Resolve version still allows. Run `sh sandbox_probe_setup.sh` next to it with Resolve closed, then start **SubtitulosDaVinci Sandbox Probe** from Workspace → Scripts. On macOS with 21.2 the Console can stay empty, and Resolve may crash a few seconds after the probe ends (SIGSEGV in `Fusion::loadstringval`, in a separate script thread; the bridge never uses the calls involved). Start Resolve from a terminal with stdout redirected (`"/Applications/DaVinci Resolve/DaVinci Resolve.app/Contents/MacOS/Resolve" > probe.log 2>&1`) to keep the output either way
- **Audio export, Text+ and SRT**: [`diagnostics/timeline_probe.lua`](diagnostics/README.md#timeline-probe) measures how the current Resolve version renders, places captions and imports subtitles at every frame rate
- **Fusion**: Inspect tool inputs in the Fusion inspector or check node connections in the Flow view

### Common Issues

| Symptom | Fix |
|---|---|
| Server not responding | Confirm Resolve is running and start the script again from Workspace → Scripts. It has to be started once each time Resolve opens |
| "different versions" | The script in Resolve is older than the app. Start it again from the menu |
| Resolve gets slow after many Text+ captions | It keeps their compositions open. Open another project, or quit Resolve; use native subtitles for long videos |
| Every call hangs | Look for a message window in Resolve. The script waits until it is closed |
| Macro not found | Verify `autosubs-macro.setting` is in the correct location and re-import if needed |
| Animation not working | Check KeyStretcherMod connection, verify animation length > 0 and the animation is enabled |

## Lua Server (`subtitulos_davinci_core.lua`)

### Server Startup

Both scripts are thin **launchers** — they run `modules/bootstrap.lua`, which sets up module loading (`SDV_require`) and calls `AutoSubs:Init()`. All real logic lives in `subtitulos_davinci_core.lua`; there is almost never a reason to edit the launchers.

- **Production** (`SubtitulosDaVinci.lua`): Carries `bootstrap.lua` and every module as strings and runs them with `load`, with `mode = "manual"` (restarts the resident bridge). It needs no file access to start.
- **Development** (`SubtitulosDaVinci (Dev).lua`): Reads `bootstrap.lua` from your repo checkout (`loadfile`, or `fu:OpenFile` on 21.1.2) with `dev_mode = true`. Lua edits take effect on next script run.

### How the Launchers Are Generated

`SubtitulosDaVinci.lua` is generated — do not hand-edit the installed copy:

- **Template**: `src-tauri/resources/SubtitulosDaVinci.lua` contains `[[__SDV_RESOURCES_FOLDER__]]` / `[[__SDV_APP_EXECUTABLE__]]` placeholders, plus two bare expressions: `__SDV_MAILBOX_DIR__`, which the app substitutes with a `[[...]]` path (ANSI-safe on Windows so file APIs see the mailbox), and `__SDV_MODULE_BUNDLE__`, which the build substitutes with the modules. Unsubstituted they read as nil globals: bootstrap then derives the mailbox from the environment, and the launcher falls back to the resources folder, which needs a Resolve with `loadfile`.
- **Bundle**: `npm run build:tauri-prep` runs `scripts/gen-resolve-linux.js`, which writes `src-tauri/resources/SubtitulosDaVinci.bundled.lua` (gitignored): the template with every file in `modules/` inlined as a long string (`scripts/resolve-bundle.js`). Modules stay separate chunks, so Lua's per-function limits on locals and upvalues still apply to each module alone. All installers below start from this one file.
- **App startup**: release builds run `resolve_scripts.rs`, which substitutes the real paths and writes `Utility/SubtitulosDaVinci.lua` into the user's Resolve Scripts folder, but only when the content differs, and deletes a 3.10.0 `AutoSubs.scriptlib` from the Scripts root. This means a Tauri app update refreshes the launcher without a reinstall. Dev builds skip it entirely so the dev launcher wins.
- **Installers** also drop the launcher before the app first runs: the NSIS hook runs `subtitulos-davinci.exe --install-resolve-scripts` (the same Rust path, but pre-seeding the Scripts tree), and after installing the deb/rpm `linux/postinst.sh` copies the one that `scripts/gen-resolve-linux.js` generated into the Scripts tree of each user who has opened Resolve. The macOS disk image and the AppImage install nothing: there the app writes the launcher when it opens.
- **Hot reload**: `ReloadServer` drops the bundle and reads the updated modules from the resources folder through `SDV_loadfile`. If that fails the running code restarts from the bundle.
- **Windows**: Lua's `loadfile` and `io` read narrow `fopen` paths, so the baked bytes are ANSI code page (falling back to the 8.3 short path, then UTF-8) rather than UTF-8. Paths in a request that the code page can't express are sent as 8.3 names and changed back in the answer. How `fu:OpenFile` treats these bytes has not been measured on Windows; if the reply file can't be written, the Lua side falls back to `Fusion.prefs`.

`SubtitulosDaVinci (Dev).lua` follows the same pattern: `npm run setup-resolve` reads the template from `src-tauri/resources/SubtitulosDaVinci (Dev).lua` and writes a generated copy — with your repo's absolute path baked in — to Resolve's Scripts folder.

### Exposed Functions

**Every function must be defined in two places:**

1. **`src/api/resolve-api.ts`** — TypeScript wrapper that calls `callResolve({ func: 'FunctionName', ...params })` and handles errors
2. **`modules/subtitulos_davinci_core.lua`** — Lua handler that runs inside Resolve and does the actual work

Adding a function in only one place will silently do nothing (the call reaches the Lua server but finds no matching handler, or the frontend has no way to invoke it).

A typical pair looks like:

```ts
// resolve-api.ts
export async function jumpToTime(seconds: number) {
  return callResolve({ func: 'JumpToTime', seconds });
}
```

```lua
-- subtitulos_davinci_core.lua, in the `handlers` table
JumpToTime = function(req)
    JumpToTime(req.seconds)
    return { message = "Jumped to time" }
end,
```

Handlers take the decoded request table rather than positional arguments, so a
field renamed on the TypeScript side arrives as `nil` instead of silently
shifting every argument after it. The return value is encoded as the response
body; a handler that stops or reloads the server returns a control table
(`{ quit = true }`) as its second result.

| Function | Description |
|---|---|
| `GetTimelineInfo` | The open timeline: exact frame rate, start, end, marks and tracks. |
| `ExportAudio` | Starts exporting the chosen tracks to a WAV file. Poll with `GetExportProgress`. |
| `GetExportProgress` | Progress of the export, and once how it ended. |
| `CancelExport` | Stops the export and puts everything back. |
| `GetTemplates` | Fusion titles in the media pool. |
| `AddSubtitles` | Adds captions as Text+ on a new track, or prepares native subtitles. |
| `CheckNativeSubtitles` | Whether the user inserted the native subtitles, and where they landed. |
| `CancelNativeSubtitles` | Takes out what the native mode added. |
| `GeneratePreview` | An image of an example caption. |
| `BatchApplyStyle` | Restyles captions that are already on the timeline. |
| `OpenPresetEdit` | Opens a caption in Fusion for editing and keeps it open. |
| `SavePresetEdit` | Reads the open caption's values, renders its thumbnail, closes. |
| `CancelPresetEdit` | Closes the edit session without reading anything. |
| `JumpToTime` | Moves the playhead to a given time in seconds. |
| `GetVersion`, `Ping`, `ReloadServer`, `Exit` | The script itself. |

For parameters and return shapes, the Lua handlers in `subtitulos_davinci_core.lua` are the authoritative reference.


## Caption styles and the Fusion macro

The two kinds of caption, the preset format, and how a style is edited are
documented separately:

- [`docs/caption-styles.md`](docs/caption-styles.md) - the two caption kinds, the preset format, the macro, and the editing round trip
- [`docs/animation-system.md`](docs/animation-system.md) - how the macro implements its animations
- [`docs/maintainer-template-release.md`](docs/maintainer-template-release.md) - regenerating `caption-bin.drb` for a release

What has to be checked in a real Resolve, and what was, is in
[`docs/manual-checklist.md`](docs/manual-checklist.md).

## Platform-Specific Notes

### Windows

- Windows paths from `os.getenv` are ANSI-codepage bytes, which is what `loadfile` expects — do not convert them
- App: `%LOCALAPPDATA%\SubtitulosDaVinci\subtitulos-davinci.exe`
- Resources: `%LOCALAPPDATA%\SubtitulosDaVinci\resources`
- Scripts: `%APPDATA%\Blackmagic Design\DaVinci Resolve\Support\Fusion\Scripts\Utility\`

### macOS

- App: `/Applications/SubtitulosDaVinci.app`
- Resources: `/Applications/SubtitulosDaVinci.app/Contents/Resources/resources`
- Scripts: `~/Library/Application Support/Blackmagic Design/DaVinci Resolve/Fusion/Scripts/Utility/`

### Linux

- App: `/usr/bin/subtitulos-davinci`
- Resources: `/usr/lib/SubtitulosDaVinci/resources`
- Scripts: `$HOME/.local/share/DaVinciResolve/Fusion/Scripts/Utility/`. Resolve also reads `/opt/resolve/Fusion/Scripts/Utility/`, and a script that is in both is in the menu twice.

## API Reference

App-specific docs live here; all general Resolve/Fusion reference lives in the skill (single source of truth):

- `docs/caption-styles.md` — the two caption kinds, the preset format, and the editing round trip (app-specific)
- `docs/animation-system.md` — how the bundled Fusion macro implements its animations (app-specific)
- `docs/maintainer-template-release.md` — regenerating `caption-bin.drb` (maintainers)
- `davinci-resolve-fusion/` — the general Resolve/Fusion skill (distributed separately; also the reference for this project):
    - `references/resolve-api.txt` — Resolve scripting API (re-sync with `davinci-resolve-fusion/scripts/update-resolve-api.sh`)
    - `references/fusion-manual/00-index.md` — Fusion manual, split one-file-per-class for easy searching
    - `references/animation.md`, `references/macro-authoring.md`, `references/fusion-templates.md` — general guides
    - `examples/` — runnable Resolve API examples

Blackmagic's documentation is limited and sometimes outdated. `subtitulos_davinci_core.lua` is the most reliable reference for working Resolve API usage.
