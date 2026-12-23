# Arch Linux

AutoSubs has `.deb` and `.rpm` packages and an AppImage, but no Arch package. The
AppImage runs on Arch as it is. To build the app yourself you only need the
dependency list below. One setting inside Resolve matters in both cases.

This page covers what differs on Arch. Everything else (the Lua bridge, the
Resolve integration, the models) is the same code the other Linux builds run,
and is documented in [`Resolve-Integration/README.md`](../Resolve-Integration/README.md).

- [System dependencies](#system-dependencies)
- [Running under Wayland](#running-under-wayland)
- [DaVinci Resolve integration paths](#davinci-resolve-integration-paths)
- [Media Storage: the export that never starts](#media-storage-the-export-that-never-starts)
- [Fonts](#fonts)
- [Troubleshooting](#troubleshooting)

## System dependencies

```bash
sudo pacman -S webkit2gtk-4.1 gtk3 librsvg vulkan-icd-loader
```

FFmpeg isn't one of them: the app reads audio and video files by itself.

### GPU acceleration

The app uses the processor unless you turn the graphics card on in the
transcription settings, or pass `--gpu`. On Linux it goes through Vulkan and
speeds up the **Whisper** models and nothing else. Install the driver of your
card:

```bash
sudo pacman -S vulkan-radeon    # AMD
sudo pacman -S vulkan-intel     # Intel
sudo pacman -S nvidia-utils     # NVIDIA (proprietary driver)
```

`vulkaninfo | head` should list at least one device. Without a working ICD,
Whisper falls back to CPU and is considerably slower on long files.

The other models (Parakeet, Moonshine, SenseVoice, Canary, Cohere, GigaAM,
Omni-ASR) and the speaker models use ONNX Runtime, which has no Vulkan: **they
run on the processor whatever the card is**. The default model, Automatic, is one
of them, and it is fast enough there: about 25 times real time on an Apple M1 Pro.

### Building from source

```bash
sudo pacman -S base-devel clang cmake nodejs npm rustup vulkan-headers shaderc

cd SubtitulosDaVinci-App
npm install
node scripts/runtime-libraries.mjs   # ONNX Runtime, once
npm run dev
```

## Running under Wayland

WebKitGTK shares its drawing with the desktop through DMA-BUF. On some Wayland
sessions, most often with NVIDIA's own driver, the window comes up blank, tears,
or the process dies on the first paint. The app turns that path off when it
starts (`WEBKIT_DISABLE_DMABUF_RENDERER=1`), so nothing has to be set. To try it
with DMA-BUF, start it with `WEBKIT_DISABLE_DMABUF_RENDERER=0`: a value of your
own is respected.

If the window is still blank, make GTK use XWayland:

```bash
GDK_BACKEND=x11 autosubs
```

To set it for good, put it in the `Exec=` line of a copy of the `.desktop` file,
not in a shell profile that affects everything else.

## DaVinci Resolve integration paths

Resolve reads per-user scripts and macros from `~/.local/share/DaVinciResolve`
on Linux. This is the same directory `fusion_support_dir()` resolves to in
[`resolve_bridge.rs`](../SubtitulosDaVinci-App/src-tauri/src/resolve_bridge.rs), so the
app and Resolve agree without any configuration.

| What | Path |
|---|---|
| Launcher (Workspace ▸ Scripts) | `~/.local/share/DaVinciResolve/Fusion/Scripts/Utility/SubtitulosDaVinci.lua` |
| Mailbox (app and script) | `~/.local/share/com.subtitulosdavinci/resolve-bridge/`: `request.json`, `ack.json`, `response.json` |
| The same messages when the script can't write there | `Global.SubtitulosDaVinciBridge` in `~/.local/share/DaVinciResolve/Fusion/Profiles/Default/Fusion.prefs` |

The launcher is a template file with
`[[__SDV_RESOURCES_FOLDER__]]` placeholders that get substituted at
install time. In a release build the app writes it itself; in a dev build
`npm run setup-resolve` does. Start the bridge once per Resolve session with
**Workspace ▸ Scripts ▸ AutoSubs**.

`npm run setup-resolve` resolves all three of these for you and needs no root,
because the per-user tree is always writable.

The caption template is not copied into `Fusion/Templates`. It ships as
`caption-bin.drb` and is imported into the project's media pool on demand, which
is why first use creates an **AutoSubs** bin.

### Verifying the bridge

With Resolve open and the bridge started from the Scripts menu, the app shows
the open timeline. If it doesn't:

1. **Workspace ▸ Console**, switch to the **Lua** tab, and look for `[AutoSubs]`
   lines. A path error prints here.
2. `ls -l ~/.local/share/com.subtitulosdavinci/resolve-bridge` while the app is open: it
   writes `request.json`, and the script answers with `response.json`.

If the Scripts menu has no AutoSubs entry, look for the file above. Resolve lists
a new script by itself within seconds, but only shows the menu with a project
open. Two entries mean that there is another copy in
`/opt/resolve/Fusion/Scripts/Utility/`, where versions before 4.0.0 had it. Delete
that one.

## Media Storage: the export that never starts

**This is the one that bites on Linux.** Before transcribing a timeline,
AutoSubs asks Resolve to render an audio-only WAV, then transcribes that file.
On Linux, Resolve refuses to render into a directory that is not registered as a
Media Storage location, and says nothing: the render job is accepted and never
starts.

The app notices. When an export doesn't move for three minutes (or for 2 % of
the length of the audio, if that is longer), it stops it, puts everything back
as it was and says *"Resolve did not start the export"*.

AutoSubs exports to `~/Videos/AutoSubs`
([`file-utils.ts`](../SubtitulosDaVinci-App/src/lib/file-utils.ts)), on the assumption
that `~/Videos` is registered by default. On a fresh Arch install it is often
not, because the home directory Resolve registers on its own depends on XDG user
dirs being present.

Fix:

1. **DaVinci Resolve ▸ Preferences ▸ System ▸ Media Storage** (`Ctrl+,`).
2. **Add** → select `~/Videos` (or `~`).
3. **Save**, restart Resolve.

While you are in the Deliver page, also clear the **Render Queue**: a job left
stalled by an earlier failure can keep later ones from starting. The **⋯** menu
in the Render Queue panel has **Clear All**.

To debug the export, read
[`modules/audio_export.lua`](../SubtitulosDaVinci-App/src-tauri/resources/modules/audio_export.lua):
the progress comes from `GetRenderJobStatus`, and `IsRenderingInProgress()`
turning false doesn't mean that the job went well.

## Fonts

The caption styles use fonts that come with macOS and Windows: the bundled
template uses *Arial Rounded MT Bold*, and the presets use Futura, Chalkboard,
Menlo and others. Arch has none of them, so Resolve draws the captions with
another font. For scripts that Latin fonts don't have (Cyrillic, Greek, Arabic,
Chinese, Japanese and others) the app looks for an installed font that does, and
tells you when there is none.

Install a broad set before trying to match a style:

```bash
sudo pacman -S noto-fonts noto-fonts-cjk noto-fonts-emoji \
               ttf-liberation ttf-dejavu

# Microsoft core fonts (Arial, Trebuchet MS, …) from the AUR:
yay -S ttf-ms-fonts
```

Restart Resolve afterwards so it reads the fonts again. `fc-list | grep -i arial`
lists what is installed.

## Troubleshooting

| Symptom | Cause | Fix |
|---|---|---|
| *"Resolve did not start the export"* | `~/Videos` is not a Media Storage location | Add it in Preferences ▸ System ▸ Media Storage |
| *"Resolve did not start the export"* | A stalled job in the Render Queue | Deliver page → Render Queue → ⋯ → Clear All |
| Blank window on Wayland | WebKitGTK and the graphics driver | `GDK_BACKEND=x11 autosubs` |
| Captions in another font, or as empty boxes | The font of the style is not installed | Install `noto-fonts` and `ttf-ms-fonts` |
| No **AutoSubs** entry under Workspace ▸ Scripts | The launcher is in neither Scripts tree | Open the app once (`npm run setup-resolve` in a dev build) and restart Resolve |

None of this was tried on a real Arch system with DaVinci Resolve for version
4.0.0: the AppImage is tested in an Arch container, without Resolve.
