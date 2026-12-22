# Measured on DaVinci Resolve 21.0.4.5

Free edition, Spanish interface, macOS on Apple Silicon with 8 cores and 16 GB of
memory. Everything here was measured in scratch projects. What was not measured is
listed as such.

## Memory and speed with many Text+ captions

Writing the text of a Text+ clip means opening its Fusion composition with
`GetFusionCompByIndex`, and Fusion never closes it again. Each one keeps a thread
and its memory.

| Captions written in the session | Resolve's memory | Time per caption |
| --- | --- | --- |
| 0 | 1.9 GB resident | |
| 800 | 3.6 GB resident | 29 to 37 ms, the same from the first to the last |
| 2,800 | 6.7 GB resident | 145 ms on average for the last 2,000 (290 s) |

- That is about 2 MB for every caption.
- The first 800 were written with bare API calls. The last 2,000 went through the
  whole script, on a computer that was also busy with other work, so the two times
  are not a clean comparison.
- All 2,000 captions of that run were on their exact frame.
- A third run, for a total of up to 3,400 captions, was stopped. Resolve then had
  about 2,900 threads and 18 GB, the swap was full, and the computer hardly
  answered.
- It does not recover by itself. With every caption deleted from the timeline,
  1,509 compositions were still open. Quitting Resolve gave the memory back: used
  swap went from 21.5 GB to 6.5 GB.
- `comp:Close()` is not a way out. Resolve closed 1,513 idle compositions with it
  in 52 s, and crashed shortly after, while a test closed each composition right
  after writing its caption (signal 11 in `FusionDoc::InitScripting`).

Not measured: whether closing only the project gives the memory back.
