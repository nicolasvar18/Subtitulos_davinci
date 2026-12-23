# Contributing to Subtítulos DaVinci

## Documentation

- [CLI guide](CLI.md): the command line
- [SubtitulosDaVinci-App README](SubtitulosDaVinci-App/README.md): how the app is made and where things are
- [Local subtitles: design and contracts](docs/local-subtitles-design.md): the automatic model, times, segmentation and the messages with Resolve
- [Measurements](docs/measurements.md) and [how they are made](evaluation/README.md)
- [Resolve integration](Resolve-Integration/README.md) and [Adobe extension](Adobe-Extension/README.md)
- [AGENTS.md](AGENTS.md): the same, shorter, for AI agents
- [Arch Linux](docs/arch-linux.md)

## What you need

Everywhere: [Node.js](https://nodejs.org) 22 or later, [Rust](https://rustup.rs) 1.100 or
later and [CMake](https://cmake.org).

- **macOS**: the command line tools of Xcode (`xcode-select --install`).
- **Windows**: Visual Studio 2022 with *Desktop development with C++*,
  [LLVM](https://github.com/llvm/llvm-project/releases) with
  `LIBCLANG_PATH=C:\Program Files\LLVM\bin`, and the
  [Vulkan SDK](https://vulkan.lunarg.com/sdk/home#windows). Set a short folder for the build
  once, because the paths of the Vulkan shaders are too long for Windows otherwise:
  `[Environment]::SetEnvironmentVariable("CARGO_TARGET_DIR", "C:\t", "User")`.
- **Linux**: what
  [the workflow installs](.github/actions/build-tools/action.yml): GTK 3, WebKitGTK 4.1,
  libclang, the Vulkan headers and `glslc`.

You don't need FFmpeg or Python.

## Running it

```bash
cd SubtitulosDaVinci-App
npm install
npm run dev            # the app, for this computer
npm run dev:frontend   # only the interface, in a browser
```

The first time, `npm run dev` leaves in `src-tauri/runtime` what the installed app has next
to it, after checking its SHA-256: Microsoft's ONNX Runtime on Linux and on Intel Macs, and
DirectML on Windows.

Each system has its Cargo features, which these scripts choose: `mac-aarch` (Metal),
`mac-x86_64` (Metal, ONNX Runtime from a file), `windows` (Vulkan and DirectML) and `linux`
(Vulkan, ONNX Runtime from a file). The processor does the work unless the user turns the
graphics card on.

**DaVinci Resolve.** `npm run setup-resolve` puts `SubtitulosDaVinci (Dev).lua` in Resolve's scripts
folder. It loads the Lua of your copy, so a change is there the next time you run it from
**Workspace > Scripts > SubtitulosDaVinci (Dev)**. Resolve 21.1.2 and later can't load files from a
script: there, build the app and use the script it installs.

**Premiere Pro and After Effects.** In `Adobe-Extension`: `npm install`, `npm run symlink`
and `npm run dev`. `npm run delsymlink` removes it.

## Tests

```bash
cd SubtitulosDaVinci-App
npm run build:web                      # types, and that the interface builds
npm test                               # the interface's logic
npm run test:lua                       # the script for Resolve, against a model of Resolve
cd src-tauri && cargo test --workspace # engine, audio reader, bridge and app
```

The engine's tests need the files of `src-tauri/runtime` too, except on Apple Silicon:
`node scripts/runtime-libraries.mjs` brings them. Point `ORT_DYLIB_PATH` to
`libonnxruntime.so` or `.dylib`, or on Windows add the folder to `PATH`.

`npm run test:lua` needs [LuaJIT](https://luajit.org), the Lua that Resolve has inside. What
only a real Resolve can tell is in the
[manual checklist](Resolve-Integration/docs/manual-checklist.md): run it after changing the
Lua or the bridge.

After changing the engine, measure: [`evaluation/`](evaluation/README.md) takes about 25
minutes on a Mac with an M1 Pro and prints the tables of [docs/measurements.md](docs/measurements.md).

GitHub runs the tests on Linux, Windows and macOS for every pull request
([tests.yml](.github/workflows/tests.yml)). While the repository is private, macOS is left
for `main`, since each of its minutes counts as ten.

## Installers

```bash
cd SubtitulosDaVinci-App && npm install && npm install --prefix ../Adobe-Extension
npm run installers                                    # for this computer
npm run installers -- --target x86_64-apple-darwin    # for Intel Macs, on any Mac
```

They end up in `SubtitulosDaVinci-App/installers` with their SHA-256. A Linux package only works on
systems as new as the one that made it, so the ones that are published come from
[installers.yml](.github/workflows/installers.yml), which also installs each one on a
clean system, transcribes without internet, opens the window and uninstalls it. Start it with
**Actions > Installers > Run workflow**. A tag such as `v4.0.1` does the same and leaves a
draft of the release.

## Changes

- Work in a branch and open a pull request against `main`.
- Code, comments, identifiers and commits in English. Messages follow
  [Conventional Commits](https://www.conventionalcommits.org): `fix(resolve): …`.
- Texts of the interface go in the eight languages at once:
  [translation guide](SubtitulosDaVinci-App/src/i18n/README.md).
- If a dependency is added, `npm run build:tauri-prep` collects its licence, and stops if it
  can't. A new model also needs its row in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

This is a modified version of [AutoSubs](https://github.com/tmoroney/auto-subs) by [Tom Moroney (@tmoroney)](https://github.com/tmoroney) (MIT).
Changes that are useful there too are worth offering to it.
