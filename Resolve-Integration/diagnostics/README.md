# Resolve diagnostics

Scripts that measure what the running Resolve version allows, so the bridge relies on results instead of assumptions. They are not part of the app.

| Script | Question it answers |
|---|---|
| [`sandbox_probe.lua`](sandbox_probe.lua) | Which Lua calls and which channels to the app are left in the sandbox? Setup: `sandbox_probe_setup.sh`, see [Debugging](../README.md#debugging) |
| [`timeline_probe.lua`](timeline_probe.lua) | How does this version export audio, place Text+ captions and import SRT files, at every frame rate? |

## Timeline probe

Works in Resolve Free and Studio on macOS, Windows and Linux. You need the repository and Node.js, not a build of the app.

### Run it

1. In `SubtitulosDaVinci-App/`: `npm run timeline-probe -- install`
2. In Resolve, create a new, empty project named `AUTOSUBS PROBE` and open it.
3. Run **Workspace > Scripts > SubtitulosDaVinci Timeline Probe**. Leave Resolve alone until the Console (**Workspace > Console**) prints the `report` line, after one or two minutes. The page changes and renders start by themselves.
4. Do the manual step at the end of the report: open the named timeline on the Edit page, go to the `Probe media` bin, right-click the named SRT and choose **Insert Selected Subtitles to… > Timeline Using Timecode**. Older versions have it as one entry.
5. Run the script again. It only reads the inserted captions back.
6. For the fractional rates, repeat steps 2 to 5 with an empty project for each one, named `AUTOSUBS PROBE 23.976`, `AUTOSUBS PROBE 29.97 DF`, `AUTOSUBS PROBE 29.97 NDF` and `AUTOSUBS PROBE 59.94 DF`. A timeline only takes a fractional rate from its project, and the probe sets the project's rate from its name.
7. In `SubtitulosDaVinci-App/`: `npm run timeline-probe -- report`
8. When you no longer need it: `npm run timeline-probe -- clean`, and delete the projects in the Project Manager.

### Pasos en español

1. En `SubtitulosDaVinci-App/`: `npm run timeline-probe -- install`
2. En Resolve, crea un proyecto nuevo y vacío llamado `AUTOSUBS PROBE` y ábrelo.
3. Ejecuta **Área de trabajo > Secuencias de comandos > AutoSubs Timeline Probe**. No toques Resolve hasta que la consola (**Área de trabajo > Consola de comandos**) muestre la línea `report`, al cabo de uno o dos minutos: cambia de página y renderiza por su cuenta.
4. Haz el paso manual que aparece al final del informe: abre el timeline indicado en la página Edición, ve a la bandeja `Probe media`, haz clic derecho en el SRT indicado y elige **Insertar subtítulos seleccionados en… > Línea de tiempo con código de tiempo**.
5. Ejecuta el script otra vez. Solo lee los subtítulos que insertaste.
6. Para las velocidades fraccionarias, repite los pasos 2 a 5 con un proyecto vacío para cada una, llamado `AUTOSUBS PROBE 23.976`, `AUTOSUBS PROBE 29.97 DF`, `AUTOSUBS PROBE 29.97 NDF` y `AUTOSUBS PROBE 59.94 DF`. Un timeline solo admite una velocidad fraccionaria si es la de su proyecto, y la sonda la toma del nombre.
7. En `SubtitulosDaVinci-App/`: `npm run timeline-probe -- report`
8. Cuando ya no la necesites: `npm run timeline-probe -- clean`, y borra los proyectos en el gestor de proyectos.

### What it measures

| Section | Measured |
|---|---|
| Environment, sandbox, file I/O | Version, edition, Lua functions left, `fu:OpenFile` round trips, line limits, paths with spaces, accents and non-Latin names |
| Audio export | Which call selects WAV, whether `MarkOut` is inclusive, sample offset of the file, whether disabled tracks stay silent, and whether page, marks, tracks, render settings, presets and queue are back as before |
| Text+ | Start and length of every caption at the rates the project can have (24, 25, 30, 50 and 60 fps, or its own fractional rate; starts at 00:00:00:00 and 01:00:00:00), an occupied slot, the macro caption, fonts per script, and the time 100 captions take |
| SRT | Whether SRT times count from zero or from the timeline timecode, how they round to frames, and which subtitle track receives them |

The report and the raw numbers are in `<data folder>/com.subtitulosdavinci/timeline-probe/out`. `report` also reads the rendered WAV files: the test tone starts at known samples, so offsets show up to the sample.

### What it touches

- In any other project it only reads. It changes a project only if its name starts with `AUTOSUBS PROBE`.
- It writes files only in its work folder.
- It never looks up `fu.UIManager`, never uses `fusion:Execute`, and never passes a subtitle clip to `AppendToTimeline`.

### Tests

`npm test` runs the probe against a simulated Resolve when LuaJIT is installed (not on Windows). To run only that part: `luajit tests/timeline_probe_test.lua` in `SubtitulosDaVinci-App/`. A simulated pass proves the script, not Resolve.
