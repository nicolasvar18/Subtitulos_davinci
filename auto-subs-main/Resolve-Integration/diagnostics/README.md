# Resolve diagnostics

Scripts that measure what the running Resolve version allows, so the bridge relies on results instead of assumptions. They are not part of the app.

| Script | Question it answers |
|---|---|
| [`sandbox_probe.lua`](sandbox_probe.lua) | Which Lua calls and which channels to the app are left in the sandbox? Setup: `sandbox_probe_setup.sh`, see [Debugging](../README.md#debugging) |
| [`timeline_probe.lua`](timeline_probe.lua) | How does this version export audio, place Text+ captions and import SRT files, at every frame rate? |

## Timeline probe

Works in Resolve Free and Studio on macOS, Windows and Linux. You need the repository and Node.js, not a build of the app.

### Run it

1. In `AutoSubs-App/`: `npm run timeline-probe -- install`
2. In Resolve, create a new, empty project named `AUTOSUBS PROBE` and open it.
3. Run **Workspace > Scripts > AutoSubs Timeline Probe**. Leave Resolve alone until the Console (**Workspace > Console**) prints the `report` line. The page changes and renders start by themselves.
4. Do the manual steps listed at the end of the report. Three times: open the named timeline on the Edit page, go to the `Probe media` bin, right-click the named SRT and choose **Insert Selected Subtitles to Timeline Using Timecode** (some versions show it as a submenu).
5. Run the script again. It only reads the inserted captions back.
6. In `AutoSubs-App/`: `npm run timeline-probe -- report`
7. When you no longer need it: `npm run timeline-probe -- clean`, and delete the project in the Project Manager.

### Pasos en español

1. En `AutoSubs-App/`: `npm run timeline-probe -- install`
2. En Resolve, crea un proyecto nuevo y vacío llamado `AUTOSUBS PROBE` y ábrelo.
3. Ejecuta **Espacio de trabajo > Scripts > AutoSubs Timeline Probe**. No toques Resolve hasta que la consola muestre la línea `report`: cambia de página y renderiza por su cuenta.
4. Haz los pasos manuales que aparecen al final del informe. Son tres: abre el timeline indicado en la página Edición, ve a la bandeja `Probe media`, haz clic derecho en el SRT indicado y elige **Insert Selected Subtitles to Timeline Using Timecode** (puede salir traducido o como submenú).
5. Ejecuta el script otra vez. Solo lee los subtítulos que insertaste.
6. En `AutoSubs-App/`: `npm run timeline-probe -- report`
7. Cuando ya no la necesites: `npm run timeline-probe -- clean`, y borra el proyecto en el gestor de proyectos.

### What it measures

| Section | Measured |
|---|---|
| Environment, sandbox, file I/O | Version, edition, Lua functions left, `fu:OpenFile` round trips, line limits, paths with spaces, accents and non-Latin names |
| Audio export | Which call selects WAV, whether `MarkOut` is inclusive, sample offset of the file, whether disabled tracks stay silent, and whether page, marks, tracks, render settings, presets and queue are back as before |
| Text+ | Start and length of every caption in 10 timelines (23.976, 24, 25, 29.97 DF and NDF, 30, 50, 59.94 DF, 60 fps; starts at 00:00:00:00 and 01:00:00:00), an occupied slot, the macro caption, fonts per script, and the time 100 captions take |
| SRT | Whether SRT times count from zero or from the timeline timecode, how they round to frames, and which subtitle track receives them |

The report and the raw numbers are in `<data folder>/com.autosubs/timeline-probe/out`. `report` also reads the rendered WAV files: the test tone starts at known samples, so offsets show up to the sample.

### What it touches

- In any other project it only reads. It changes a project only if its name starts with `AUTOSUBS PROBE`.
- It writes files only in its work folder.
- It never looks up `fu.UIManager`, never uses `fusion:Execute`, and never passes a subtitle clip to `AppendToTimeline`.

### Tests

`npm test` runs the probe against a simulated Resolve when LuaJIT is installed (not on Windows). To run only that part: `luajit tests/timeline_probe_test.lua` in `AutoSubs-App/`. A simulated pass proves the script, not Resolve.
