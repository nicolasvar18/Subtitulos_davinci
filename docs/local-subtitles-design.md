# Local subtitles: design and contracts

What this fork adds to AutoSubs 3.11.0, and the interfaces between its parts. Resolve facts below were measured on DaVinci Resolve Free 21.0.4.5 (macOS); the numbers are in [`RESULTS-21.0.4.5.md`](../Resolve-Integration/diagnostics/RESULTS-21.0.4.5.md).

## Rules

- Everything runs locally. The network is used only to download models, after the user agrees.
- Existing models, options and flows keep working. "Automatic" is a new model entry and the default.
- Nothing in the user's timeline is deleted, moved or overwritten. Captions always go on a new track.
- No silent failures: every skipped stretch of speech, failed insert or fallback is reported.

## Time

- Transcript times are seconds from the start of the timeline, as before.
- Frame rates are rational: 23.976 = 24000/1001, 29.97 = 30000/1001, 47.952 = 48000/1001, 59.94 = 60000/1001, 119.88 = 120000/1001, otherwise n/1.
- `frame = timelineStartFrame + floor(seconds * num / den + 0.5)`. A cue's end is converted the same way; its duration is the difference. Never add rounded durations together.
- SRT for Resolve's "using timecode" import: `ms = floor((frame + 0.3) * 1000 * den / num + 0.5)` with the absolute timeline frame. Resolve reads SRT time as real time: 120 of 120 cues spread over two hours landed on their exact frame at each of 23.976, 24, 25, 29.97 DF, 29.97 NDF, 30, 50, 59.94 DF and 60 fps.
- Exported SRT/VTT files start at zero and use the cue times rounded (not floored) to milliseconds.
- `frameRate: { num, den }` in the options of `transcribe_audio` and `reformat_subtitles` is the timeline's rate. With it, the gap a style leaves between captions is a whole number of frames (2 in Standard); without it, a time.

## Automatic model (`model: "auto"`)

Parakeet TDT 0.6B v3 plus Whisper base, chosen per section. Needs the `parakeet`, `base` and Silero VAD models.

Options, camelCase in the Tauri command:

| Field | Values |
|---|---|
| `lang` | `"auto"` or a Whisper language code (fixed language) |
| `languageMode` | `"single"` (default, one language for the whole audio) or `"multi"` (decided per section) |
| `allowedLanguages` | list of codes; empty means all |
| `vad` | optional `{ startPadMs, endPadMs, minSilenceMs, threshold }` |

### What it decides, in order

1. **Voice or not.** Silero VAD finds the speech. A stretch counts as a voice when its probability reaches 0.95 for 128 ms in a row: people always get there, even with music as loud as they are, and instruments and noises stay below. A stretch of 1.5 s or more that never does is left out. A shorter one, such as a "no" in a pause, is transcribed, but its text only stays when the recogniser is sure of it. That takes a confidence of 0.6 from Parakeet, or 0.75 for one or two words: over a sound effect it may write "Mmm." with 0.63.
2. **Language**, from the audio, with the probabilities Whisper base gives to every language. One language takes a vote weighted by duration; several languages are decided in windows of about 10 s and smoothed with a cost for each change (Viterbi). Less than 3 s of speech never decides: it takes the language around it.
3. **Recogniser**: Parakeet for its 25 languages, Whisper base with the language forced for the rest. Chinese comes out in simplified characters: Whisper mixes both kinds within one video. Key terms in traditional characters leave it as Whisper writes it.
4. **Second chance** for a phrase whose text does not fit (alphabet, language, confidence, speed, repetition, voice without text): Parakeet again with up to 8 s more on each side, then Whisper; or, in Whisper's languages, Whisper again with the phrase alone, and once more with more chance in it when it is still stuck repeating itself. The best one stays, without what is still a loop: the same few letters or words over and over. Where Parakeet heard no words, Whisper needs a confidence of 0.75: it tends to fill silence with sentences such as "Thank you for watching!".
   When a stretch was taken for another language but Parakeet's text is clearly in the one spoken before or after it, the text decides.
   What Parakeet made up goes away before that. When a voice breaks off in the middle of a sentence, as in a quick cut, it finishes the sentence on its own, with words it hardly believes in: "...the storms of the bed of the bed". A run of words goes when its mean confidence is under one half, and a single word only when the voice stops after it, since elsewhere it may be a name. A key term is never taken for a guess.
5. **What was skipped.** When people interrupt each other a recogniser may write one of them only. A voice of a second or more without a word is heard again alone, up to the words around it, first by Parakeet and then by Whisper. What comes back is only written with a confidence of 0.75, and never when it repeats the words next to it.
6. **Times**: the start and end of each word come from the recogniser and are then moved to where the sound starts and ends.

Whisper runs on four threads at most and the ONNX models on six, without spinning, so a busy computer (Resolve rendering) does not stop them. On a Mac the ONNX models always run on the processor: with CoreML, Parakeet was five times slower and took 5.5 GB instead of 1.7.

### Key terms

`customPrompt` is a list of names and terms separated by commas. Whisper takes it as its initial prompt. Parakeet cannot be prompted, so its transcription is corrected (`engines/parakeet/terms.rs`): a term takes the place of the words that sound like it, spelled the way it was typed, with their times and punctuation, and with their confidence when it is above one half. Sounding like it is not enough, since many names are a letter away from a common word: a second pass that favours the terms (a beam search with NeMo's phrase boosting) has to have heard it at that moment too. Only a term that sounds the same, or one of several words that is 80 % the same, does without it.

That second pass was the whole transcription in 3.11.0. Over 80 sentences with 153 names it corrected none of the 31 that were wrong, and with other voices in the background it skipped sentences. Now 8 of the 31 are left.

### Per segment metadata

Every segment and cue may carry `asr` (absent for transcripts made by other models or older versions):

```json
{
  "engine": "parakeet",
  "language": "es",
  "language_confidence": 0.98,
  "confidence": 0.93,
  "reason": "supported",
  "review": ["low_confidence"]
}
```

- `engine`: `parakeet` or `whisper-base`.
- `confidence`: mean word confidence, 0 to 1.
- `reason`: why that engine was used. `supported` (Parakeet knows the language), `unsupported` (language outside Parakeet's list), `parakeet_failed` (its text did not pass validation, Whisper won), `parakeet_kept` (validation failed twice and Whisper was not better), `parakeet_unavailable` (could not load), `manual` (engine or language forced for a section).
- `review`: absent or empty when nothing looks wrong. Codes: `low_confidence` (mean word confidence under 0.85 for Parakeet and 0.75 for Whisper base, where one word in three starts to be wrong; and always for Whisper base in the languages where it gets more than that wrong on average, like Arabic or Hindi, because it is just as sure of the wrong words there), `wrong_script`, `wrong_language`, `too_fast`, `too_slow`, `repeated`, `language_uncertain`.

A caption takes these from the segment most of it comes from, except what its own words can tell: `confidence` is theirs and decides `low_confidence`, and `too_fast` is added when the caption still reads at more than 1.35 times the limit of its style after all the time it could be given.

### Other options

- `translate` with `targetLanguage` only works when the model can do it itself: Whisper (not `large-v3-turbo` nor the `.en` ones) into English, Canary between its languages. Otherwise the text stays in the language spoken and `translationError` is `unsupported_pair`. The automatic model never translates.
- `enableGpu` missing means the processor.
- With `enableDiarize`, segments are cut where the speaker changes. `speaker_id` counts from 1 in the order in which the speakers first say something, without gaps, and `speakers` has one entry for each.

### Transcript fields

- `detectedLanguages`: `[{ "language": "es", "confidence": 0.98, "seconds": 61.2 }]`, most speech first.
- `reviewSpans`: `[{ "start": 12.1, "end": 13.4, "reason": "no_text" }]`, speech that no engine could write. The app never invents text for them; it shows them under the Review filter.
- `warnings`: codes such as `parakeet_unavailable`.
- `audioPath`: 16 kHz mono WAV kept for playback and for transcribing a section again. Every model returns it. It is removed when the app closes, and at the next start if the app was killed. The timeline audio exported from Resolve is removed as soon as it has been converted; files the user chose are never touched.
- `segments: []` is a valid result: nobody speaks, and nothing is made up.

Progress labels, in order: `progressSteps.prepare.normalize`, `progressSteps.analyze.diarize` (if asked for), `progressSteps.analyze.vad`, `progressSteps.analyze.language`, `progressSteps.analyze.loading`, `progressSteps.transcribe`, `progressSteps.finish`.

### Commands

Failures are `code: sentence`. The codes for models are `models_missing`, `no_network`, `download_stalled`, `http_error`, `disk_full`, `bad_hash`, `cancelled`, `unknown_model`, `not_a_folder` and `io_error`; for sections, `audio_missing` and `bad_range`.

The models are in `models`, inside the app's local data folder. On macOS and Linux version 3 kept them in the folder for caches, which cleaning programs empty; those are moved the first time.

- `missing_models({ options })` returns `[{ id, sizeBytes, source, license, licenseUrl, attribution, commercialUse }]`: what a run would have to download. The app asks before downloading.
- `ensure_models({ request })` downloads only with `request.allowDownload`. Without it, and in `transcribe_audio` always, a missing model is `models_missing`.
- `download_model({ model, progress })` downloads: pressing the button is the permission.
- `import_models_folder({ path, progress })` returns `{ imported, alreadyInstalled, skipped: [{ file, reason }] }`.
- `retranscribe_range({ audioPath, start, end, offset, options })` returns `{ segments, originalSegments, detectedLanguages, reviewSpans, warnings }`. Times are the transcript's, both ways, and `offset` is what they are ahead of the audio's. `options.lang` forces the language. With the models `parakeet` and `base` that engine writes the section whatever its language; `auto` chooses again. The 10 s around the section are heard with it but not written. A section with less than 3 s of speech and no fixed language takes the language of what is around it. It sends no progress events; `cancel_transcription` stops it.
- `delete_session_audio()` removes the audio of every transcript.

## Resolve bridge

`resolve_bridge.rs` and `modules/mailbox.lua` leave each other files in `<data folder>/com.subtitulosdavinci/resolve-bridge`, one request at a time:

| File | Written by | Content |
|---|---|---|
| `request.json` | app | header, then the body `{ func, ... }` |
| `ack.json` | script | `{ protocol, id, seq }` when it takes the request, then the same with `stage`, `done` and `total` while it works |
| `response.json` | script | header, then the result |
| `cancel-<id>` | app | empty; the script stops that request |

- The header is one line of JSON: `{ protocol: 2, id, bytes, created, timeoutSecs }` in a request and `{ protocol: 2, id, bytes, ok }` in an answer. `bytes` is the length of the body and tells a finished file from one that is being written. The body is cut into lines of 32 KB, because `ReadLine` returns at most 65535 bytes. Everything is ASCII.
- Nothing in the folder is trusted or run as code. A request with another protocol gets `bridge_protocol`. An id that was handled before, a request whose timeout passed and a file that can't be read five times in a row are dropped. The app removes what older sessions left.
- The script has 2 seconds to take a request. If it is still busy with another one the app waits up to a minute. If it takes nothing but its process (`fuscript`) is there, Resolve is keeping it waiting, as it does while a timeline plays: a question fails at once with `bridge_timeout`, and anything else gets 10 seconds. Without the process the answer is `script_not_running`, also in the middle of a request. `timeoutSecs` (180 by default) counts from the last sign of life, so progress keeps a long job going.
- When the app gives up on a request that changes something, it leaves `cancel-<id>`, so the script doesn't do later what the app already called a failure.
- Without `io` (21.1 and later) the script reads and writes with `fu:OpenFile`. If it can't write there, the same messages go to `Fusion.prefs` in base64.

The command `resolve_bridge` returns the result as JSON text. When a request gets no result it fails with `{ code, message, detail? }`. A handler that could not do its work does answer: `{ error, code, detail }`.

The event `resolve-progress` carries `{ id, func, stage, done, total }`. For `AddSubtitles` the stage is `place` and then `text`; for `BatchApplyStyle`, `find` and then `style`.

Three functions are answered by Rust, without Resolve: `CancelRequest { target? }` stops the request that is running, if it is of the function `target`, and returns `{ cancelled }`, `DeleteExportedAudio { path }` returns `{ deleted }`, and `CleanExportedAudio { dir, olderThanHours, keep? }` returns `{ deleted }`, the number of files.

`GetTimelineInfo` also returns `frameRate { num, den, dropFrame }`, `startFrame`, `endFrame`, `startTimecode`, `markIn`, `markOut` (timeline frames, both included), `subtitleTracks`, `resolveVersion`, `isStudio` and `isEditingStyle`.

`ExportAudio` and `AddSubtitles` take the `timelineId` the app means. When another timeline is open they do nothing and answer `timeline_changed`.

### Audio export

`ExportAudio { timelineId, inputTracks, outputDir, exportRange: "entire" | "inout", defaultRenderDir }` starts the render, `GetExportProgress` tells how it goes and how it ended, and `CancelExport` stops it. While it is still starting, `CancelRequest` stops it with `render_cancelled`.

- `SetTrackEnable` returns true but does nothing on the Deliver page. Tracks are changed on the Edit page, checked with `GetIsTrackEnabled`, and then the export starts. Locked tracks work and stay locked.
- WAV can only be chosen by loading the "Audio Only" preset. Both ends of the range are rendered.
- What the user had is saved before the first render call, because even `GetRenderPresetList` opens the Deliver page, and also to `export-state.json`, one entry for each project, so it comes back after a crash when the script starts again and that project is open. The export itself is lost then, and `GetExportProgress` answers `export_interrupted`.
- The order for putting things back is: the backup of the render settings, the user's own preset that was chosen on the Deliver page, format, location; then on the Edit page the marks, tracks and playhead; the user's page last. It is the same after success, failure and cancellation. `restored: false` and `notRestored` tell what would not come back.
- Resolve doesn't tell which preset is chosen. It is the one whose exported file says the same as the settings of the moment. It is loaded after the backup is deleted, because deleting a preset leaves none chosen, and then the file name of the next delivery is lost when the page closes.
- A file name written by hand on the Deliver page belongs to no preset. It comes back when the export starts from that page. From another one Resolve can't keep it, so the answer has it in `lostFileName` and the app asks the user to write it again.
- Resolve can't go back to having no render location, and adding a job without one opens a message that blocks the script. A project without a location is left with `defaultRenderDir`.
- An export whose percentage stands still for 3 minutes is stopped with `render_stalled`.
- `audioInfo.offset` is the exact distance in seconds from the start of the timeline to the start of the file.

### Insert as Text+ (`AddSubtitles`, `mode: "textplus"`)

- Always on a new video track. Speakers with a track of their own get one new track each.
- Two captions of one track never overlap. The earlier one ends where the next one starts (`shortened`). If that leaves less than half a second to read it, as with two people who speak at once, both texts are shown together (`together`).
- `duration = floor(endFrame * timelineFps / templateFps)`, exclusive end, exact rationals, `startFrame = 0`. The largest `endFrame` for a wanted duration is `ceil((want + 1) * tpl / tl) - 1`. A template slower than the timeline can't make every duration, so the bundled ones run at 60 fps. With a slower one captions end up to a frame early (`adjusted`), never late.
- A clip over an occupied slot is dropped without an error, so captions never overlap and the track is read again afterwards, and once more after writing the text.
- Returns `{ ok, trackIndex, trackName, tracks, requested, placed, mismatches: [{ index, wantStart, gotStart, wantDuration, gotDuration }], rolledBack, skippedCaptions: [{ index, reason }], shortened, together, adjusted, untimed, fontSwap?, textFit? }`. On a mismatch, an error or a cancellation the app's own tracks are removed and `rolledBack` tells whether that worked. A track on which somebody put something else meanwhile stays, without our clips.
- `AppendToTimeline` clears the In and Out points, so they are read before and put back after every call. The playhead ends on the first caption. When the captions are taken away again, it goes back to where it was.
- Tracks and clips can only be changed on the timeline that is open. When the user opens another one the insert stops with `timeline_changed`, and the first timeline is opened for a moment to undo it.
- **Words**: every word gets the exact frame at which it is said. The macro finds the curve it writes that to by its English name, which fails in a translated Resolve, so the script gives it the real name. `untimed` counts captions whose words could not be timed.
- **Inside the frame**: Text+ neither breaks nor shrinks a line that is too long. 42 characters in the default style need 1.05 frame widths. Resolve draws the widest captions first, and all of them get the size that leaves 5 % free on each side. A caption far wider than the others gets a size of its own. `textFit` is `{ from, to, own }`. When the tallest caption comes closer than 5 % to the top or bottom edge, all of them move away from it by the same amount. In a vertical video the sides are 11 % and the built-in styles go from 12 to 40 % of the height, clear of the description and buttons of TikTok, Reels and Shorts ([why](../Resolve-Integration/docs/caption-styles.md#vertical-videos)).
- **Memory**: Fusion keeps the composition of every Text+ clip whose text was written open until another project is opened: 8 to 9 MB and a thread for an animated caption, 3.4 MB for a basic one. For long videos the native track is the better choice.

### Insert as native subtitles (`AddSubtitles`, `mode: "native"`)

- Writes the SRT to `srtDir` (by default `<data folder>/com.subtitulosdavinci/Subtitles`), imports it into the `AutoSubs` bin, adds a new subtitle track, turns it on, selects the clip and returns `{ ok, awaitingUser: true, timelineId, clipName, binName, srtPath, trackIndex, trackName, requested, cues: [{ index, start, duration }], skippedCaptions, shortened, together }`.
- The user then right-clicks the clip and picks **Insert Selected Subtitles to... > Timeline Using Timecode** (Spanish: **Insertar subtítulos seleccionados en… > Línea de tiempo con código de tiempo**). Only the menu of the media pool has it.
- Without a subtitle track Resolve inserts nothing and says nothing. With several, it writes to the highest enabled track and overwrites what is there. That is why the app adds and enables a new top track first.
- `CheckNativeSubtitles` takes that answer back, reads the track and returns the same shape as Text+ (`placed`, `mismatches`, `extra`), or `{ ok: false, waiting: true }` while it is empty. `CancelNativeSubtitles` takes out the track and the clip, before or after the user inserted them. Both work when the script was started again meanwhile. A track that can't be told from one of the user stays, with `rolledBack: false`.
- `MediaPool:AppendToTimeline` is never called with subtitle clips on 21.x: it can report success without inserting and, with clipInfo on 21.1.2, it can close Resolve.

### Styles and previews

`OpenPresetEdit { initialSettings }` puts a caption on a track of its own for the user to change in Resolve's inspector. `SavePresetEdit { exportDir }` reads it, takes it out and returns `{ settings, previewPath?, previewError?, previewCode? }`; without an open caption it answers `style_not_open`. `CancelPresetEdit` only takes it out. A caption that the app or the script left open when it ended is found by its marker and taken out at the next look at the timeline (`isEditingStyle`).

`BatchApplyStyle` gives another style to captions that are on the timeline, one after the other, and can be stopped with `restyle_cancelled`.

`GeneratePreview` puts an example caption on a new track, hides the other video and subtitle tracks, exports the frame and takes it all away again. The still is taken on the Color page: on the Edit page Resolve exports whatever the viewer shows, which is the clip of the media pool the user clicked last. `tracks_left_off` means that a track it had hidden could not be shown again.

### Error codes

`no_project`, `no_timeline`, `no_audio_track`, `track_toggle_failed`, `render_busy`, `render_failed`, `render_stalled`, `render_cancelled`, `locked_timeline`, `template_missing`, `insert_mismatch`, `insert_failed`, `insert_cancelled`, `timeline_changed`, `native_waiting`, `export_interrupted`, `style_not_open`, `restyle_cancelled`, `tracks_left_off`, `request_cancelled`, `unknown_function`, `handler_failed`, `script_not_running`, `bridge_timeout`, `bridge_protocol`, `bridge_failed`.

## Fonts

Text+ draws an empty box for every character the font lacks; it never looks for another font. The bundled captions use Arial Rounded MT Bold, which only has Western European letters.

- The text itself decides, character by character, not the language. Polish, Czech, Turkish, Romanian or Vietnamese letters need another font as much as Cyrillic or Japanese.
- The decision is for the whole transcript, so the font doesn't change from one caption to the next. Only a caption in a script of its own gets another one.
- Each script has an ordered list of families for macOS, Windows and Linux, and the first one installed is used. A font that has the letters but no digits or punctuation is skipped when the transcript has them.
- This happens only while the caption uses one of the bundled fonts, or a font that isn't installed. Any other font is the user's choice and stays.
- `fontSwap` is `{ from, to, language, script, captions, missing }`. `to` is missing when no installed font has the script.
