# Measured on DaVinci Resolve 21.0.4.5

Free edition, Spanish interface, macOS on Apple Silicon with 8 cores and 16 GB of
memory, on 22 and 23 December 2026. Everything was measured in scratch projects,
sending the script the same requests the app sends. The [last section](#not-measured)
lists what nobody has measured yet.

Two things to know when reading the numbers:

- The script ran inside a copy of the restrictions of 21.1.2: `io`, `require`,
  `package`, `ffi`, `loadfile`, `dofile`, `os.execute`, `os.remove`, `os.rename`,
  `bmd.readfile`, `bmd.readdir`, `fu:SavePrefs`, `fu:LoadPrefs` and `fu:Execute` were
  hidden from it. That shows the script doesn't need them. It is not a test of 21.1.2.
- The computer was often busy with other work, so times are what a user would see on a
  loaded machine, not a benchmark.

## Summary

| | Result |
| --- | --- |
| Text+ captions on their frame | 2,280 of 2,280 start and end exactly, at ten frame rates, up to 2 hours into the timeline |
| Native subtitles on their frame | 1,110 of 1,110 start and end exactly, at nine frame rates, up to 2 hours into the timeline |
| Start of the exported audio | At most 0.021 ms away from the timeline |
| Project after an export, a cancelled one or a failed one | As before |
| Timeline after cancelling or failing to add captions | As before |

## Text+ captions

60 captions for each template and timeline: 15 near the start, 15 near 30 minutes, 15
near one hour and 15 from 2.00 to 2.01 hours. Some touch each other, some last under a
second. Afterwards the timeline is read again and compared with the exact times.

| Frame rate | Starts at 00:00:00:00 | Starts at 01:00:00:00 |
| --- | --- | --- |
| 23.976 | 120 of 120 | 120 of 120 |
| 24 | 120 of 120 | 120 of 120 |
| 25 | 120 of 120 | 120 of 120 |
| 29.97 DF | 120 of 120 | 120 of 120 |
| 29.97 NDF | 120 of 120 | 120 of 120 |
| 30 | 120 of 120 | 120 of 120 |
| 50 | 120 of 120 | 120 of 120 |
| 59.94 DF | 120 of 120 | 120 of 120 |
| 59.94 NDF | not measured | 120 of 120 |
| 60 | 120 of 120 | 120 of 120 |

- "Exact" means that the start and the end are the calculated frame, with no overlap
  and with the end of the timeline where it was. A calculated frame is at most half a
  frame away from the time of the voice.
- Adding, writing and checking 60 captions took 2.3 to 3.7 s with the animated template
  and 1.5 to 2.4 s with the basic one. With the moment of every word it is about 0.09 s
  per caption in the default style and 0.14 s with a highlight.
- 2,000 captions in one go all landed on their frame.
- Projects that still have the basic template of an older AutoSubs, at 30 fps, get
  captions that end one frame early at 50 and 60 fps (24 to 28 of 60). They never
  overlap.
- It works from every page: 4 of 4 captions from each one in 1.3 to 2.8 s. Resolve ends
  on the Edit page with the playhead on the first caption.
- `AppendToTimeline` clears the In and Out points and leaves the playhead after the clip.
  Adding a track, reading a composition, moving the playhead and deleting a track don't.
  The script puts the points back after every call, and the playhead too when the captions
  are taken away again.

### How long a title gets

`AppendToTimeline` places a title of `floor(endFrame * timelineRate / titleRate)`
frames. That matched 7 of 7 lengths at every rate, with the real rates (24000/1001,
not 23.976).

### The rate of the templates

Both templates of AutoSubs 3.11.0 were changed to 60 fps, which reaches every length on
every timeline. Stills of both, before and after, at 24 and 30 fps: 32 of 32 identical,
byte for byte.

### Cancelling and failing

| Case | Answer after | Timeline |
| --- | --- | --- |
| Cancel 120 animated captions after 2.5 s | 2.8 s | As before |
| Cancel 300 basic captions | 0.76 s | As before |
| Another timeline is opened halfway | 2.9 s, `timeline_changed` | As before |

"As before" compares the names, the state and the contents of every track.

### Words that follow the voice

- In the four built-in styles each word appears or lights up when it is said. Checked
  by looking at stills around the words.
- The macro gives the words their moment 30 to 330 ms after the text is written (48 of
  48 trials), so the script waits for it.
- In a translated Resolve the macro of 3.11.0 doesn't find its own curve, and every
  caption kept the rhythm of the sample. The script now tells it the name.

### Width of the text

A line of 42 characters in the default font (Arial Rounded MT Bold, with outline):

| Size | Share of the frame's width |
| --- | --- |
| 0.04 | 0.62 |
| 0.05 | 0.76 |
| 0.06 | 0.91 |
| 0.07, the default | 1.05, out of the frame |

With the size the script calculates, 0.0595 to 0.06, about 6.5 % stays free on each
side at 1920x1080 and at 1080x1920, with both templates. Other styles get 0.050 (Menlo)
to 0.066 (Chalkboard). Two lines at the height of the built-in styles end about 3 %
above the bottom edge.

### Fonts

The animated template was drawn with text in 35 languages and 20 scripts, digits and
punctuation included, and the basic one in 10 scripts. All of it showed real characters
and no boxes, checked by looking at stills. The fonts are the ones macOS has.

## Memory with many Text+ captions

Writing the text of a title means opening its Fusion composition with
`GetFusionCompByIndex`. Resolve then keeps that composition open.

| In the timeline | Memory | Threads | Open compositions |
| --- | --- | --- | --- |
| Nothing | 1.9 GB | 151 | 0 |
| 100 animated captions | 2.8 GB | 263 | 100 |
| 200, half of them with a highlight | 3.5 GB | 363 | 200 |
| 300, the last 100 with the basic template | 3.9 GB | 458 | 300 |
| About 900 | 9.5 GB | 1,069 | about 900 |

- One animated caption costs 8 to 9 MB and one thread, a basic one 3.4 MB. The memory
  is the footprint of the process, compressed pages included.
- 3,400 captions took 18 GB and 2,900 threads. The swap filled up and the computer
  hardly answered.
- Opening another project closes them: from 9.5 GB to 3.3 GB, and Resolve uses that
  memory again.
- Deleting the captions does not. Their compositions stay open until another project is
  opened or Resolve quits.
- `comp:Close()` is not a way out. Resolve closed 1,513 idle compositions with it and
  crashed soon after, while a test closed each one right after writing its caption
  (signal 11 in `FusionDoc::InitScripting`).

Native subtitles have none of this. They suit long videos better.

## Native subtitles

The script writes an SRT, imports it and adds a subtitle track. The clip was then
inserted by hand with **Insert Selected Subtitles to… > Timeline Using Timecode**, and
the script read the track.

| Cues | Timelines | Result |
| --- | --- | --- |
| 120 over 2 hours, the last at 2.02 h | 23.976 at 01h, 24 at 01h, 25 at 00h, 29.97 DF at 01h, 29.97 NDF at 00h, 30 at 01h, 50 at 00h, 59.94 DF at 01h, 60 at 01h | 120 of 120 in each |
| 5, one of them after an hour | 23.976 at 01h and 00h, 29.97 DF at 01h, 29.97 NDF at 01h, 59.94 DF at 01h and 00h | 5 of 5 in each |

- Resolve reads the times of the SRT as timecode in real time: a cue at 01:00:01,000
  lands one second into a timeline that starts at one hour, also in drop frame and at
  the fractional rates.
- The script aims a third into the frame, `(frame + 0.3) * den / num` seconds, so that
  rounding to milliseconds never reaches the next one.
- Preparing takes 0.35 to 0.5 s, 1 s the first time in a project. Checking takes 0.2 to
  0.5 s, cancelling 0.25 to 0.45 s.
- A subtitle track the user already had stayed as it was.
- Before the insertion the answer is `waiting`. A subtitle that somebody deleted is
  reported with its number and its frame.
- Cancelling took out the track and the clip, and the timeline was as before.
- The subtitles go to the highest subtitle track that is on and unlocked, whatever is
  on it. That is why the script adds one on top.
- A second subtitle track starts switched off. The script switches on the one it adds.

## Audio export

WAV, linear PCM, 24 bits, 48 kHz, stereo.

| | Measured |
| --- | --- |
| Start of a sound, 24 fps | 0.000 ms away |
| Start of a sound, 29.97 DF | -0.008 to 0.004 ms away |
| Start of a sound at 1 h 58 min, 29.97 DF and 59.94 DF | At most 0.021 ms away |
| Length of the file | Within 0.4 samples of the range |
| Level of a track that isn't chosen | 0.00001, against 0.25 when it is |
| `MarkOut` | That frame is included |
| In/Out range of a few seconds | 2.2 to 3.1 s |
| Whole timeline of 1 h 58 min, two tracks | 79 to 91 s |
| Cancel at 6 to 7 % of that one | Answers after 8.4 s |

The project was compared before and after: page, marks, tracks, render format, render
settings, presets and queue. It was the same after a complete export, after a cancelled
one, after a folder that can't be written, and after stopping the script in the middle
and starting it again. It started from the Edit, Color, Fusion and Deliver pages. Locked
tracks can be chosen or left out, and stay locked. One thing doesn't come back: the mark that
says which of Resolve's presets the render settings came from (`PresetType`). The
settings themselves, 168 lines of an exported preset, are the same.

### The preset that is chosen and the file name

The API doesn't tell either of them. The name was read from jobs added to the queue
(`OutputFilename`), and the settings from exported presets.

| After | The next delivery has |
| --- | --- |
| Closing the Deliver page, with a preset of the user chosen | Everything that preset says, its name too. What was changed by hand is gone |
| Closing it with none chosen | The same settings, with the name of the timeline |
| `SaveAsNewRenderPreset` | No change, but now the new preset is the chosen one |
| `DeleteRenderPreset`, of any preset | No change until the page closes. Then the name of the timeline, because none is chosen |
| `LoadRenderPreset` of a preset of the user | What it says, on every page |
| `LoadRenderPreset("Audio Only")` | The name it had. The other presets of Resolve bring back the one of the timeline |

So a script that deletes its own preset last takes the user's file name away. With the
order that the script follows now:

| Export with | From | Name and settings afterwards |
| --- | --- | --- |
| No preset and no name | Edit, Deliver | As before |
| A preset of the user that has a name | Edit, Deliver, and cancelled from Color | As before, on every page |
| The same, with the quality changed by hand | Deliver | As before, 167 of 167 lines |
| A name written on Deliver, no preset | Deliver | As before. Resolve forgets it when the page closes, as it does without AutoSubs |

Whether a name typed in the window lasts longer than one set by a script has not been
measured.

## Previews and styles

- A preview takes 1.1 to 1.4 s from any of the seven pages. The page, the tracks and
  the playhead go back.
- It shows the caption also when a video or a subtitle file is selected in the media
  pool.
- Opening a style in Fusion takes 0.5 s, saving it 1.5 s with its thumbnail. Cancelling
  leaves the timeline as before.
- Restyling 4 captions takes 0.4 s for colours and 3.8 s for another style.

## Frame rates

- A timeline takes 24, 25, 30, 50 and 60 fps in any project, through `SetSetting`.
- It takes a fractional rate only when that is the rate of its project, and a project
  can't change its rate once it has a timeline.
- `timelineFrameRate` says "29.97" with and without drop frame.
  `timelineDropFrameTimecode` tells which.
- `SetSetting("timelineFrameRate", "29.97 DF")` works on a project.

First frame of a timeline that starts at 01:00:00:00:

| Frame rate | Frame |
| --- | --- |
| 23.976 and 24 | 86400 |
| 29.97 DF | 107892 |
| 29.97 NDF and 30 | 108000 |
| 59.94 DF | 215784 |
| 59.94 NDF and 60 | 216000 |

## The script

- It takes a request after 21 to 67 ms and answers the simple ones in 0.2 to 0.3 s.
- Resolve closed 4.3 s after being told to quit with the script running, and the script
  ended by itself half a second later.
- While a timeline plays, on the Edit page or on Deliver, Resolve keeps every call of a
  script waiting and answers it when the timeline stops. It was so with playbacks of 45
  and 67 s. The script can't even say that it is there, so the app looks for its process,
  `fuscript`, before it says that the script is not running.
- What Resolve answers without doing it is in
  [What Resolve does not tell](../README.md#what-resolve-does-not-tell).

The [timeline probe](README.md#timeline-probe) gave 73 passes at the whole rates, 44 at
29.97 DF and 39 at 59.94 NDF, and no failure.

## Not measured

- DaVinci Resolve Studio, and any other version. In particular a real 21.1 or 21.1.2.
- Windows, Linux and Macs with Intel.
- The interface in English. The clip types, the state of a render and the names of the
  curves are translated, so a check in English is worth it.
- A native insertion by hand at 59.94 NDF. The preparation and the cancelling were.
- An export that stops making progress (`render_stalled`), and a full disk.
- Fonts on Windows and Linux.
