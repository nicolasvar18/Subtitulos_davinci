# Local subtitles: design and contracts

What this fork adds to AutoSubs 3.11.0, and the interfaces between its parts. Resolve facts below were measured on DaVinci Resolve Free 21.0.4.5 (macOS) with `Resolve-Integration/diagnostics/timeline_probe.lua` and manual runs.

## Rules

- Everything runs locally. The network is used only to download models, after the user agrees.
- Existing models, options and flows keep working. "Automatic" is a new model entry and the default.
- Nothing in the user's timeline is deleted, moved or overwritten. Captions always go on a new track.
- No silent failures: every skipped stretch of speech, failed insert or fallback is reported.

## Time

- Transcript times are seconds from the start of the timeline, as before.
- Frame rates are rational: 23.976 = 24000/1001, 29.97 = 30000/1001, 47.952 = 48000/1001, 59.94 = 60000/1001, 119.88 = 120000/1001, otherwise n/1.
- `frame = timelineStartFrame + floor(seconds * num / den + 0.5)`. A cue's end is converted the same way; its duration is the difference. Never add rounded durations together.
- SRT for Resolve's "using timecode" import: `ms = floor((frame + 0.3) * 1000 * den / num + 0.5)` with the absolute timeline frame. Resolve reads SRT time as real time; 28 of 28 cues landed on the exact frame at 23.976, 25, 29.97 DF and 30 fps, from 00:00:00:00 and 01:00:00:00.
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

1. **Voice or not.** Silero VAD finds the speech. A stretch counts as a voice when its probability reaches 0.95 for 128 ms in a row: people always get there, even with music as loud as they are, and instruments and noises stay below. A stretch of 1.5 s or more that never does is left out. A shorter one, such as a "no" in a pause, is transcribed, but its text only stays when the recogniser is sure of it.
2. **Language**, from the audio, with the probabilities Whisper base gives to every language. One language takes a vote weighted by duration; several languages are decided in windows of about 10 s and smoothed with a cost for each change (Viterbi). Less than 3 s of speech never decides: it takes the language around it.
3. **Recogniser**: Parakeet for its 25 languages, Whisper base with the language forced for the rest.
4. **Second chance** for a phrase whose text does not fit (alphabet, language, confidence, speed, repetition, voice without text): Parakeet again with up to 8 s more on each side, then Whisper; or, in Whisper's languages, Whisper again with the phrase alone. The best one stays. Where Parakeet heard no words, Whisper needs a confidence of 0.75: it tends to fill silence with sentences such as "Thank you for watching!".
   When a stretch was taken for another language but Parakeet's text is clearly in the one spoken before or after it, the text decides.
5. **Times**: the start and end of each word come from the recogniser and are then moved to where the sound starts and ends.

Whisper runs on four threads at most and the ONNX models on six, without spinning, so a busy computer (Resolve rendering) does not stop them. On a Mac the ONNX models always run on the processor: with CoreML, Parakeet was five times slower and took 5.5 GB instead of 1.7.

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
- `review`: absent or empty when nothing looks wrong. Codes: `low_confidence` (mean word confidence under 0.85 for Parakeet and 0.75 for Whisper base, where one word in three starts to be wrong), `wrong_script`, `wrong_language`, `too_fast`, `too_slow`, `repeated`, `language_uncertain`.

A caption takes these from the segment most of it comes from, except what its own words can tell: `confidence` is theirs and decides `low_confidence`, and `too_fast` is added when the caption still reads at more than 1.35 times the limit of its style after all the time it could be given.

### Other options

- `translate` with `targetLanguage` only works when the model can do it itself: Whisper (not `large-v3-turbo` nor the `.en` ones) into English, Canary between its languages. Otherwise the text stays in the language spoken and `translationError` is `unsupported_pair`. The automatic model never translates.
- `enableGpu` missing means the processor.
- With `enableDiarize`, segments are cut where the speaker changes.

### Transcript fields

- `detectedLanguages`: `[{ "language": "es", "confidence": 0.98, "seconds": 61.2 }]`, most speech first.
- `reviewSpans`: `[{ "start": 12.1, "end": 13.4, "reason": "no_text" }]`, speech that no engine could write. The app never invents text for them; it shows them under the Review filter.
- `warnings`: codes such as `parakeet_unavailable`.
- `audioPath`: 16 kHz mono WAV kept for playback and for transcribing a section again. Every model returns it. It is removed when the app closes, and at the next start if the app was killed. The timeline audio exported from Resolve is removed as soon as it has been converted; files the user chose are never touched.
- `segments: []` is a valid result: nobody speaks, and nothing is made up.

Progress labels, in order: `progressSteps.prepare.normalize`, `progressSteps.analyze.diarize` (if asked for), `progressSteps.analyze.vad`, `progressSteps.analyze.language`, `progressSteps.analyze.loading`, `progressSteps.transcribe`, `progressSteps.finish`.

### Commands

Failures are `code: sentence`. The codes for models are `models_missing`, `no_network`, `download_stalled`, `http_error`, `disk_full`, `bad_hash`, `cancelled`, `unknown_model`, `not_a_folder` and `io_error`; for sections, `audio_missing` and `bad_range`.

- `missing_models({ options })` returns `[{ id, sizeBytes, source, license, licenseUrl, attribution, commercialUse }]`: what a run would have to download. The app asks before downloading.
- `ensure_models({ request })` downloads only with `request.allowDownload`. Without it, and in `transcribe_audio` always, a missing model is `models_missing`.
- `download_model({ model, progress })` downloads: pressing the button is the permission.
- `import_models_folder({ path, progress })` returns `{ imported, alreadyInstalled, skipped: [{ file, reason }] }`.
- `retranscribe_range({ audioPath, start, end, offset, options })` returns `{ segments, originalSegments, detectedLanguages, reviewSpans, warnings }`. Times are the transcript's, both ways, and `offset` is what they are ahead of the audio's. `options.lang` forces the language. With the models `parakeet` and `base` that engine writes the section whatever its language; `auto` chooses again. The 10 s around the section are heard with it but not written. A section with less than 3 s of speech and no fixed language takes the language of what is around it. It sends no progress events; `cancel_transcription` stops it.
- `delete_session_audio()` removes the audio of every transcript.

## Resolve bridge

Messages are JSON files in the user's data folder, written atomically: `{ protocol, id, func, timeoutSecs, ... }` and `{ protocol, id, ok, ... }`. Unknown protocol versions, other ids and expired messages are ignored and removed. Long messages are split below the 65535 byte `ReadLine` limit.

`GetTimelineInfo` also returns `frameRate { num, den, dropFrame }`, `startFrame`, `endFrame`, `startTimecode`, `markIn`, `markOut`, `subtitleTracks`, `resolveVersion`, `isStudio`.

### Audio export

- `SetTrackEnable` returns true but does nothing on the Deliver page. Tracks are changed on the Edit page, checked with `GetIsTrackEnabled`, and then the export starts.
- Any render setting call switches to the Deliver page, so the restore order is: preset and format, marks, tracks (on the Edit page), and the user's page last.
- The user's state is restored after success, failure and cancellation.

### Insert as Text+ (`AddSubtitles`, `mode: "textplus"`)

- Always on a new video track.
- `duration = floor(endFrame * timelineFps / templateFps)`, exclusive end, exact rationals, `startFrame = 0`. The largest `endFrame` for a wanted duration is `ceil((want + 1) * tpl / tl) - 1`. Templates at 60 fps reach every duration.
- A clip over an occupied slot is dropped without an error, so cues never overlap and the track is read again afterwards.
- Returns `{ ok, trackIndex, trackName, requested, placed, mismatches: [{ index, wantStart, gotStart, wantDuration, gotDuration }], rolledBack }`. On a mismatch or error only the clips and the track made by the app are removed.

### Insert as native subtitles (`AddSubtitles`, `mode: "native"`)

- Writes the SRT, imports it into the `AutoSubs` bin, adds a new subtitle track and turns it on, and returns `{ ok, awaitingUser: true, clipName, binName, trackIndex, cues }`.
- The user then right-clicks the clip and picks **Insert Selected Subtitles to... > Timeline Using Timecode** (Spanish: **Insertar subtítulos seleccionados en… > Línea de tiempo con código de tiempo**).
- Without a subtitle track Resolve inserts nothing and says nothing. With several, it writes to the highest enabled track and overwrites what is there. That is why the app adds and enables a new top track first.
- `CheckNativeSubtitles({ trackIndex, cues })` reads the track and returns the same shape as Text+ (`placed`, `mismatches`), or `{ ok: false, waiting: true }` while it is empty.
- `MediaPool:AppendToTimeline` is never called with subtitle clips on 21.x: it can report success without inserting and, with clipInfo on 21.1.2, it can close Resolve.

### Error codes

`no_project`, `no_timeline`, `no_audio_track`, `track_toggle_failed`, `render_failed`, `render_cancelled`, `locked_timeline`, `template_missing`, `insert_mismatch`, `insert_failed`, `native_waiting`, `bridge_timeout`, `bridge_protocol`, `script_not_running`.

## Fonts

The bundled template uses Arial Rounded MT Bold, which draws empty boxes for Cyrillic, Greek, Chinese, Japanese, Korean, Hebrew, Arabic and Thai. When the user keeps the default font, the app picks a family that covers the script of the text.
