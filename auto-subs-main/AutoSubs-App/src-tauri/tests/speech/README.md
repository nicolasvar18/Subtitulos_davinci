# Speech used to check the installers

One short sentence each, read by volunteers. `scripts/check-transcripts.mjs` knows which
words have to come out.

| File | Language | Text of the corpus |
| --- | --- | --- |
| `es.flac` | Spanish (Latin America) | No ha podido tomarse medicamentos para aliviar el dolor, porque está prohibido su uso en los Juegos. |
| `en.flac` | English (United States) | But there are a lot of things about birds that still look like a dinosaur. |
| `ja.flac` | Japanese | 群島や湖では、必ずしもヨットは必要ありません。 |

They come from the test part of [FLEURS](https://huggingface.co/datasets/google/fleurs)
by Google (Conneau et al., 2022), under
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). Changes: 16-bit FLAC instead
of 32-bit WAV. Original names: `es_419/10236991702517253859.wav`,
`en_us/10471564175308895403.wav` and `ja_jp/10203675650837159328.wav`.
