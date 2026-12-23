# Manual checklist for DaVinci Resolve

`npm run test:lua` runs the script against a model of Resolve. This list is what only a
real Resolve can tell. Go through it:

- after changing the Lua or the bridge: the parts that changed, on one computer;
- before a release: the whole list on Resolve Free, and [the short one](#the-short-list)
  on Studio, on a version with the sandbox (21.1 or later) and on every system at hand;
- when Blackmagic releases a version: first the
  [timeline probe](../diagnostics/README.md#timeline-probe), then the whole list.

Write down what happened in [Results](#results). An empty cell means that nobody has
tried it, so please don't fill it in from memory.

## Prepare

Never use a real project the first time. Create one named `AUTOSUBS PROBE` with a
timeline at 29.97 DF or 23.976 fps that starts at 01:00:00:00, and in it:

- a video with somebody speaking on audio track 1, music on track 2, track 3 switched off;
- a subtitle track of your own with two or three subtitles;
- a locked video track with something on it;
- In and Out around half a minute of speech.

Then on the Deliver page choose a format, a folder and a file name, and leave a job in the
queue without starting it. Take a picture of the Edit page and one of the Deliver page:
they are what "as before" means below.

Menu names in Spanish: **Workspace > Scripts** is **Área de trabajo > Secuencias de
comandos**, **Workspace > Console** is **Área de trabajo > Consola de comandos**, and
**Insert Selected Subtitles to… > Timeline Using Timecode** is **Insertar subtítulos
seleccionados en… > Línea de tiempo con código de tiempo**.

## The short list

1. Start AutoSubs from **Workspace > Scripts**. The app shows the timeline within a few
   seconds, and Resolve opens no window.
2. Transcribe the In/Out range with track 1 only. The Edit and Deliver pages are as before.
3. Send the captions as **Text+ titles**. They are on a new track and each one shows up when
   its words are said, also at the end.
4. Send them again as a **Subtitle track** and do the two clicks. The app says that all of
   them are in place, and your own subtitles are as before.
5. Quit Resolve with the app open. It closes without a crash report.

## The whole list

### A. Connection

| | Do | Expect |
| --- | --- | --- |
| A1 | Open the app and Resolve, without running the script | The app says how to start it, with the menu names of Resolve |
| A2 | **Workspace > Scripts > SubtitulosDaVinci** | Connected in a few seconds. Resolve shows no "You have reached a limitation" |
| A3 | Close the app and open it again | It connects by itself |
| A4 | Run the script a second time | It still works, and answers once |
| A5 | Open another timeline and another project | The app shows the one that is open |
| A6 | Close every timeline | "Open a timeline", and it goes on when you open one |
| A7 | Quit Resolve with the app open | It closes within seconds without a crash report. The app says it is not connected. No `fuscript` process stays |
| A8 | Open the app while the timeline plays, and stop it | "Resolve is not answering", and it connects by itself once stopped |

### B. Audio

| | Do | Expect |
| --- | --- | --- |
| B1 | On the Edit page, transcribe **In/Out Points** with track 1 | Only that part. No words from the music on track 2 |
| B2 | Compare with the pictures | Page, In and Out, tracks, playhead, render settings and queue as before. Your job was not started |
| B3 | From the Deliver page, transcribe **Entire Timeline** with tracks 1 and 3 | The same as B2, and track 3 is off again |
| B4 | Cancel an export of the whole timeline halfway | Within some 10 seconds everything is as before |
| B5 | Start a render of your own and transcribe | The app says that Resolve is rendering. Your render goes on |
| B6 | Look at the folder `Audio` of the app’s data (on Linux, `~/Videos/AutoSubs`) while it transcribes and after closing it | The file `subtitulos-davinci-exported-audio-…` goes when the transcription starts, and nothing is left after closing |
| B7 | Cancel within a second of pressing **Generate** | No export goes on in Resolve, and everything is as before |
| B8 | With the app open, open another timeline in Resolve and press **Generate** at once | The app says that another timeline is open. Nothing is exported |
| B9 | On the Deliver page choose a preset of your own that has a file name, go to the Edit page and transcribe | The Deliver page has the same preset and the same name |
| B10 | Write another file name there by hand and transcribe, from the Deliver page and from the Edit page | The name is still there, or the app says which one to write again |

### C. Text+ titles

| | Do | Expect |
| --- | --- | --- |
| C1 | Send captions of a video longer than an hour | A new track at the top. Play the first, one in the middle and the last: each appears with its first word |
| C2 | Compare the tracks with the picture | Nothing moved, cut or switched. The locked track is still locked |
| C3 | Use a style with a highlight and one that brings the words in one by one | Every word when it is said |
| C4 | One, two and three lines, in a 1920x1080 and in a 1080x1920 timeline | The text keeps about 5 % to every edge. In the vertical one it is over the last 35 % of the frame, and 11 % or more from the sides |
| C5 | Captions in Spanish, Russian, Arabic, Japanese and with an emoji | No empty boxes. The app says when it changed the font |
| C6 | Choose a Fusion title of your own from the media pool | It keeps its look and has the text |
| C7 | Cancel halfway | The new track is gone, the rest is as before |
| C8 | Open another timeline while they are being added | The app says so. Nothing stays on either timeline |
| C9 | Send them twice | Two new tracks. The first one is not touched |
| C10 | Two speakers with a colour and a track each | Each on a new track of its own, in its colour |
| C11 | Change the style and choose **Update timeline styles** | Only AutoSubs captions change |
| C12 | Open another timeline and send the captions of the first one | The app asks before it adds them there |
| C13 | Edit a caption, quit the app at once (Cmd+Q, or close the window) and open it again | The edit is there |

### D. Subtitle track

| | Do | Expect |
| --- | --- | --- |
| D1 | Send the captions as a **Subtitle track** | A new, empty subtitle track, and a clip in the `AutoSubs` bin |
| D2 | Right click on the clip, **Insert Selected Subtitles to… > Timeline Using Timecode** | The app says that all of them are in place |
| D3 | Look at your own subtitle track | As before |
| D4 | Send them again and cancel before the two clicks | The track and the clip are gone |
| D5 | Send them, do the two clicks, move a subtitle, check again | The app tells which one is not in its place |
| D6 | Repeat D1 and D2 at 23.976, 29.97 DF and 59.94 DF, starting at 00:00:00:00 and at 01:00:00:00 | All of them in place, each time |

### E. Styles

| | Do | Expect |
| --- | --- | --- |
| E1 | Generate a preview from the Edit, Color, Fusion and Deliver pages | An image of the caption, and the page you were on |
| E2 | The same after clicking a video in the media pool | The caption, not the video |
| E3 | Edit a style, change its colour in the inspector, save | The new colour in the app. The track `AutoSubs Preview` is gone |
| E4 | Edit a style and cancel | The timeline as before |
| E5 | Edit a style and quit the app with it open | The track `AutoSubs Preview` is gone |

### F. The system

| | Do | Expect |
| --- | --- | --- |
| F1 | A user whose name has accents, or letters that are not Latin | A to D work |
| F2 | Windows: a user name the system's language has no letters for | The same. This is where the short 8.3 names come in |
| F3 | Uninstall | The script is gone from **Workspace > Scripts** |

## Results

What was tested, and how:

| Run | Resolve | System | How |
| --- | --- | --- | --- |
| 1 | Free 21.0.4.5, in Spanish | macOS 27, Apple Silicon | 22 and 23 December 2026. The script, driven with the requests that the app sends, without the window of the app. The restrictions of 21.1.2 were simulated |
| 2 | The same | The same | 23 December 2026. The installed app and its window, with a timeline as in [Prepare](#prepare) at 30 fps |

Result of each run. The numbers are in
[RESULTS-21.0.4.5.md](../diagnostics/RESULTS-21.0.4.5.md).

| | Run 1 | Run 2 |
| --- | --- | --- |
| A1, A3 | | A1 yes |
| A2, A4, A5, A6, A7 | Yes. Resolve closed in 4.3 s, and the script half a second later | A2 yes, connected in 4.9 s |
| A8 | | |
| B1, B2, B3, B4 | Yes, from the Edit, Color, Fusion and Deliver pages | B1, B2 yes. 30 s exported in 3.6 s |
| B5 | Yes. The other render went on | |
| B6 | | Yes |
| B7 | | Yes, after a fix: it left a file of 11 KB |
| B8 | | |
| B9 | Yes, after a fix: the name was lost. Also cancelled, and from the Deliver page | |
| B10 | With a name set by a script | |
| C1, C2 | Yes. 2,280 of 2,280 captions on their frame at ten frame rates | Yes, after a fix: the In and Out points were lost. 10 of 10 on their frame, over a locked track |
| C3 | Yes, in the four built-in styles | |
| C4 | Yes, 5 % or more to every edge with the default style, also in Japanese and Chinese | |
| C5 | Yes, 35 languages in 20 scripts with the fonts of macOS | |
| C6 | With the basic template of the app only | |
| C7, C8 | Yes, answered in 0.8 to 2.9 s | |
| C9, C10, C11 | Yes | |
| C12 | | Yes |
| C13 | | |
| D1, D2, D3, D4 | Yes | |
| D5 | With a subtitle that was deleted instead of moved | |
| D6 | Yes, 1,110 of 1,110 subtitles on their frame, also at 24, 25, 29.97 NDF, 30, 50 and 60 | |
| E1, E2, E3, E4 | Yes, from the seven pages | |
| E5 | | |
| F1 | Folders with accents and Japanese names, with the usual user name | |
| F2, F3 | | |

Nobody has run any of it yet on:

- DaVinci Resolve Studio;
- a real 21.1 or 21.1.2, where the sandbox is;
- Windows, Linux, or a Mac with Intel;
- Resolve in English.

The version of Resolve from the Mac App Store is not supported.
