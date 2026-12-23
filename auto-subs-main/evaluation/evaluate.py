#!/usr/bin/env python3
"""Measures AutoSubs with public recordings: language, text, times and silence.

    python3 evaluate.py fetch  data                    FLEURS and OpenSLR clips, about 630 MB
    python3 evaluate.py make   data work [music]       the recordings to transcribe
    python3 evaluate.py run    work program [set...]   transcribes them with the app
    python3 evaluate.py report work                    the tables, in Markdown

`program` is the installed app, such as
/Applications/AutoSubs.app/Contents/MacOS/autosubs, with the models of "Automatic"
downloaded. `music` is a folder with recordings without voices (WAV, 16 kHz, mono,
16 bits). Needs Python 3.9 and nothing else. README.md explains every set.
"""
import array, csv, io, itertools, json, math, multiprocessing, operator, os, random, re, subprocess, sys, tarfile, time
import unicodedata, urllib.request, wave, zipfile
from collections import Counter
from concurrent.futures import ThreadPoolExecutor

RATE = 16000
HERE = os.path.dirname(os.path.abspath(__file__))
CLIPS = json.load(open(f"{HERE}/clips.json"))
ACCENTS = json.load(open(f"{HERE}/accents.json"))
FLEURS = "https://huggingface.co/datasets/google/fleurs/resolve/main/data"
OPENSLR = "https://openslr.trmal.net/resources"
COUNTRIES = {"ar": "Argentina", "cl": "Chile", "co": "Colombia", "pe": "Peru", "pr": "Puerto Rico", "ve": "Venezuela"}
CODES = {"cmn_hans_cn": "zh"}
# Written without spaces: counted by character.
BY_CHARACTER = {"cmn_hans_cn", "ja_jp"}
# Names of six languages, all of them for every recording: most are not said in it.
TERMS = sorted({term for clips in CLIPS.values() for term in clips.get("terms", [])})
SETS = {"clean": [], "terms": ["--prompt", ", ".join(TERMS)], "accents": [], "mixed": ["--multi-language"], "talk": [],
        "short": [], "noise": [], "silent": [], "long": []}


def code(language):
    return CODES.get(language, language.split("_")[0])


# --- Sound -----------------------------------------------------------------------

def read_wav(path):
    """16 kHz mono samples of a WAV file, as 16-bit numbers. FLEURS has 32-bit floats and
    OpenSLR has 48 kHz."""
    data = open(path, "rb").read()
    at, kind = 12, None
    while at + 8 <= len(data):
        name, size = data[at:at + 4], int.from_bytes(data[at + 4:at + 8], "little")
        body = data[at + 8:at + 8 + size]
        if name == b"fmt ":
            kind = tuple(int.from_bytes(body[a:b], "little") for a, b in ((0, 2), (2, 4), (4, 8), (14, 16)))
        elif name == b"data":
            if kind == (3, 1, RATE, 32):
                return array.array("h", (max(-32768, min(32767, round(v * 32767))) for v in array.array("f", body)))
            if kind == (1, 1, RATE, 16):
                return array.array("h", body)
            if kind == (1, 1, 3 * RATE, 16):
                return one_in_three(array.array("h", body))
            raise SystemExit(f"{path}: not 16 kHz mono with 16 bits or 32-bit floats: {kind}")
        at += 8 + size + size % 2
    raise SystemExit(f"{path}: no sound in it")


def one_in_three(samples):
    """48 kHz to 16 kHz, without what is over 7.5 kHz (a filter of 97 points)."""
    middle, cut = 48, 7500 / (3 * RATE)
    taps = [2 * cut * (math.sin(2 * math.pi * cut * n) / (2 * math.pi * cut * n) if n else 1)
            * (.54 + .46 * math.cos(math.pi * n / middle)) for n in range(-middle, middle + 1)]
    padded = array.array("h", bytes(2 * middle)) + samples + array.array("h", bytes(2 * middle))
    return array.array("h", (max(-32768, min(32767, round(sum(map(operator.mul, padded[i:i + len(taps)], taps)))))
                             for i in range(0, len(samples), 3)))


def write_recording(folder, name, samples, clips):
    os.makedirs(folder, exist_ok=True)
    with wave.open(f"{folder}/{name}.wav", "wb") as f:
        f.setnchannels(1), f.setsampwidth(2), f.setframerate(RATE), f.writeframes(samples.tobytes())
    json.dump(clips, open(f"{folder}/{name}.json", "w"), ensure_ascii=False, indent=1)
    print(f"{os.path.basename(folder)}/{name}: {len(clips)} clips, {len(samples) / RATE:.0f} s", flush=True)


def level(samples):
    return math.sqrt(sum(v * v for v in samples) / max(1, len(samples)))


def speech_bounds(samples):
    """Where the voice starts and ends in a clip, by its energy over 150 Hz."""
    hop, alpha = RATE // 100, 1 / (1 + 2 * math.pi * 150 / RATE)
    energy, total, before, y = [], 0.0, 0, 0.0
    for i, x in enumerate(samples):
        y = alpha * (y + x - before)
        before, total = x, total + y * y
        if i % hop == hop - 1:
            energy.append(math.sqrt(total / hop))
            total = 0.0
    ranked = sorted(energy)
    threshold = max(ranked[len(ranked) // 10] * 3, ranked[int(len(ranked) * 0.95)] * 0.05)

    def first(values):
        run = 0
        for i, value in enumerate(values):
            run = run + 1 if value > threshold else 0
            if run == 3:
                return i - 2
        return 0
    return first(energy) * hop / RATE, (len(energy) - first(energy[::-1])) * hop / RATE


def load_clip(args):
    data, language, name = args
    samples = read_wav(f"{data}/{language}/{name}.wav")
    onset, offset = speech_bounds(samples)
    return dict(language=language, file=name, samples=samples, onset=onset, offset=offset)


def join(clips, pause):
    """One after another, each with its whole length, `pause` seconds apart."""
    samples, marks = array.array("h", bytes(RATE)), []
    for clip in clips:
        at = len(samples) / RATE
        marks.append(dict(language=clip["language"], file=clip["file"], text=clip["text"],
                          start=round(at, 3), onset=round(at + clip["onset"], 3), offset=round(at + clip["offset"], 3)))
        samples.extend(clip["samples"])
        samples.extend(array.array("h", bytes(2 * int(pause() * RATE))))
    return samples, marks


def only_speech(clip):
    """The clip cut to its voice and brought to -23 dBFS, so that nothing but the
    voice says where another one starts."""
    a, b = max(0, int((clip["onset"] - .05) * RATE)), int((clip["offset"] + .12) * RATE)
    x = clip["samples"][a:b]
    gain, fade = min(2320 / max(level(x), 1), 32000 / max(1, max(map(abs, x)))), int(.02 * RATE)
    x = array.array("h", (int(v * gain * min(1, i / fade, (len(x) - i) / fade)) for i, v in enumerate(x)))
    return dict(clip, samples=x, onset=clip["onset"] - a / RATE, offset=clip["offset"] - a / RATE)


def pink(count, wanted, rnd):
    """Noise like that of a room: as strong in every octave."""
    rows, out = [0.0] * 12, []
    for i in range(count):
        rows[min(11, (i & -i).bit_length() - 1 if i else 11)] = rnd.gauss(0, 1)
        out.append(sum(rows) + rnd.gauss(0, 1))
    gain = wanted / level(out)
    return array.array("h", (int(max(-32768, min(32767, v * gain))) for v in out))


def over(samples, marks, background, ratio):
    """The voice of every clip, `ratio` dB louder than the background."""
    out, noise = [0.0] * len(samples), level(background)
    edges = [0] + [int((a["offset"] + b["onset"]) / 2 * RATE) for a, b in zip(marks, marks[1:])] + [len(samples)]
    for mark, a, b in zip(marks, edges, edges[1:]):
        gain = 3000 / level(samples[int(mark["onset"] * RATE):int(mark["offset"] * RATE)])
        for i in range(a, b):
            out[i] = samples[i] * gain
    gain = 3000 / 10 ** (ratio / 20) / noise
    for i in range(len(out)):
        out[i] += background[i % len(background)] * gain
    loudest = min(1, 32000 / max(map(abs, out)))
    return array.array("h", (int(v * loudest) for v in out))


# --- The recordings --------------------------------------------------------------

class Remote(io.RawIOBase):
    """A file on a web server, of which only the parts that are read are downloaded."""
    def __init__(self, url):
        self.url, self.at = url, 0
        with urllib.request.urlopen(urllib.request.Request(url, method="HEAD")) as answer:
            self.size = int(answer.headers["Content-Length"])

    def readable(self): return True
    def seekable(self): return True
    def tell(self): return self.at

    def seek(self, to, whence=0):
        self.at = to + (0, self.at, self.size)[whence]
        return self.at

    def readinto(self, into):
        last = min(self.at + len(into), self.size) - 1
        if last < self.at:
            return 0
        request = urllib.request.Request(self.url, headers={"Range": f"bytes={self.at}-{last}"})
        with urllib.request.urlopen(request) as answer:
            if answer.status != 206:
                raise OSError(f"{self.url} can only be downloaded whole")
            body = answer.read()
        into[:len(body)] = body
        self.at += len(body)
        return len(body)


def fetch_accent(args):
    """The sentences of one country and gender, out of an archive of a gigabyte."""
    folder, country, gender = args
    wanted = [n for n in ACCENTS[country][gender] if not os.path.exists(f"{folder}/{n}.wav")]
    source = f"{OPENSLR}/{ACCENTS[country]['resource']}"
    with urllib.request.urlopen(f"{source}/line_index_{gender}.tsv") as answer:
        open(f"{folder}/{country}_{gender}.tsv", "wb").write(answer.read())
    if wanted:
        with zipfile.ZipFile(io.BufferedReader(Remote(f"{source}/es_{country}_{gender}.zip"), 1 << 20)) as archive:
            places = {os.path.basename(n)[:-4]: n for n in archive.namelist()}
            for name in wanted:
                open(f"{folder}/{name}.wav", "wb").write(archive.read(places[name]))
    print(f"es_{country} {gender}", "ready", flush=True)


def fetch(data):
    os.makedirs(f"{data}/accents", exist_ok=True)
    with ThreadPoolExecutor(4) as pool:
        list(pool.map(fetch_accent, [(f"{data}/accents", c, g) for c in ACCENTS for g in ACCENTS[c] if g != "resource"]))
    for language, clips in CLIPS.items():
        folder = f"{data}/{language}"
        os.makedirs(folder, exist_ok=True)
        with urllib.request.urlopen(f"{FLEURS}/{language}/test.tsv") as answer:
            open(f"{folder}/test.tsv", "wb").write(answer.read())
        missing = {n for n in clips["tuned"] + clips["unseen"] if not os.path.exists(f"{folder}/{n}.wav")}
        if missing:
            # The archive has all of them near its start: the rest isn't downloaded.
            with urllib.request.urlopen(f"{FLEURS}/{language}/audio/test.tar.gz") as answer, \
                    tarfile.open(fileobj=answer, mode="r|gz") as archive:
                for entry in archive:
                    name = os.path.basename(entry.name)[:-4]
                    if entry.isfile() and name in missing:
                        open(f"{folder}/{name}.wav", "wb").write(archive.extractfile(entry).read())
                        missing.remove(name)
                        if not missing:
                            break
        print(language, "ready" if not missing else f"{len(missing)} clips not found", flush=True)


def make_accents(data, out):
    for country, names in ACCENTS.items():
        said, order = {}, []
        for gender in ("female", "male"):
            if gender in names:
                rows = (line.rstrip("\n").split("\t") for line in open(f"{data}/accents/{country}_{gender}.tsv", encoding="utf-8"))
                said.update((row[0].strip(), row[-1].strip()) for row in rows)
                order += names[gender]
        with multiprocessing.Pool(max(1, (os.cpu_count() or 2) // 2)) as pool:
            spoken = pool.map(load_clip, [(data, "accents", name) for name in order], chunksize=4)
        spoken = [dict(clip, language="es_419", text=said[clip["file"]]) for clip in spoken]
        write_recording(f"{out}/accents", country, *join(spoken, lambda: 1.0))


def make(data, work, music=None):
    texts = {}
    for language in CLIPS:
        for row in csv.reader(open(f"{data}/{language}/test.tsv", encoding="utf-8"), delimiter="\t", quoting=csv.QUOTE_NONE):
            texts[language, row[1][:-4]] = row[2]
    with multiprocessing.Pool(max(1, (os.cpu_count() or 2) // 2)) as pool:
        jobs = [(data, language, name) for language, c in CLIPS.items() for name in c["unseen"]]
        clips = pool.map(load_clip, jobs, chunksize=8)
    for clip in clips:
        clip["text"] = texts[clip["language"], clip["file"]]
    of = lambda language: [c for c in clips if c["language"] == language]
    out, second = f"{work}/recordings", lambda: 1.0

    for language in CLIPS:
        recording = join(of(language)[:16], second)
        write_recording(f"{out}/clean", language, *recording)
        if "terms" in CLIPS[language]:
            write_recording(f"{out}/terms", language, *recording)

    make_accents(data, out)

    rnd = random.Random(1)
    left = [only_speech(c) for c in clips if c["offset"] - c["onset"] >= 10]
    rnd.shuffle(left)
    for part in range(math.ceil(len(left) / 64)):
        order = []
        for clip in left[part * 64:part * 64 + 64]:
            # Two neighbours never speak the same language.
            fits = [i for i in range(len(order) + 1) if all(
                n["language"] != clip["language"] for n in order[max(0, i - 1):i + 1])]
            order.insert(fits[-1], clip) if fits else None
        write_recording(f"{out}/mixed", f"part{part + 1}", *join(order, lambda: rnd.uniform(.4, 1.2)))

    apart = random.Random(2)
    for language in CLIPS:
        turns, sentences = [], [only_speech(c) for c in of(language)[:8]]
        for pair in zip(sentences[::2], sentences[1::2]):
            turns += filter(None, itertools.chain(*itertools.zip_longest(*map(pieces, pair))))
        write_recording(f"{out}/talk", language, *join(turns, lambda: apart.uniform(.2, .4)))

    for language in ("es_419", "en_us"):
        write_recording(f"{out}/short", language, *join(phrases(of(language), 40), lambda: 1.2))
        samples, marks = join(of(language)[:8], second)
        others = [only_speech(c)["samples"] for c in clips if c["language"] in ("de_de", "it_it", "pl_pl")][:6]
        length = min(map(len, others))
        backgrounds = {"voices": array.array("h", (sum(o[i] for o in others) // 6 for i in range(length))),
                       "room": pink(30 * RATE, 1000, rnd)}
        backgrounds.update((n, s[:len(samples)]) for n, s in sounds(music))
        for name, background in backgrounds.items():
            for ratio in (10, 5):
                write_recording(f"{out}/noise", f"{language}-{name}-{ratio}dB", over(samples, marks, background, ratio), marks)

    minute = 60 * RATE
    write_recording(f"{out}/silent", "silence", array.array("h", bytes(2 * minute)), [])
    write_recording(f"{out}/silent", "room", pink(minute, 60, rnd), [])
    write_recording(f"{out}/silent", "hum", array.array("h", (
        int(300 * sum(math.sin(2 * math.pi * 50 * k * i / RATE) / k for k in (1, 2, 3, 5)) + rnd.gauss(0, 20))
        for i in range(minute))), [])
    for name, samples in sounds(music):
        write_recording(f"{out}/silent", name, samples, [])

    samples, marks = join(of("es_419"), second)
    once, count = len(samples) / RATE, math.ceil(125 * 60 * RATE / len(samples))
    write_recording(f"{out}/long", "es_419", samples * count, [
        dict(m, **{k: round(m[k] + n * once, 3) for k in ("start", "onset", "offset")}) for n in range(count) for m in marks])


def sounds(folder):
    names = sorted(n for n in os.listdir(folder) if n.endswith(".wav")) if folder else []
    return [(name[:-4], read_wav(f"{folder}/{name}")) for name in names]


def pieces(clip):
    """A sentence cut in the middle of its pauses of 0.2 s, into pieces of 1.5 s or more."""
    x, hop = clip["samples"], RATE // 100
    energy = [level(x[i:i + hop]) for i in range(0, len(x) - hop, hop)]
    quiet, edges, run = at(energy, .95) * .05, [0], 0
    for i, value in enumerate(energy):
        if value < quiet:
            run += 1
            continue
        middle = (i - run // 2) * hop
        if run >= 20 and min(middle - edges[-1], len(x) - middle) >= 1.5 * RATE:
            edges.append(middle)
        run = 0
    return [dict(clip, samples=x[a:b], onset=0, offset=(b - a) / RATE) for a, b in zip(edges, edges[1:] + [len(x)])]


def is_voice(samples):
    """Whether a tenth of it repeats like a voice does, 70 to 400 times a second. Some
    clips have a breath or a knock between two sentences."""
    # The differences leave out the hum of a room.
    x, size, periodic, frames = [b - a for a, b in zip(samples[::2], samples[2::2])], 240, 0, 0
    for at in range(0, len(x) - 2 * size, size):
        a = x[at:at + size]
        strength = sum(v * v for v in a) or 1
        frames += 1
        periodic += any(
            sum(map(operator.mul, a, b)) > .4 * math.sqrt(strength * (sum(v * v for v in b) or 1))
            for b in (x[at + lag:at + lag + size] for lag in range(20, 115)))
    return periodic >= frames / 10


def phrases(clips, wanted):
    """Phrases of 0.5 to 2 s between the pauses of longer sentences."""
    hop, found = RATE // 100, []
    for clip in clips:
        x = clip["samples"]
        energy = [level(x[i:i + hop]) for i in range(0, len(x) - hop, hop)]
        quiet = [v < sorted(energy)[int(len(energy) * .95)] * .06 for v in energy] + [True] * 15
        run = start = taken = 0
        for i, q in enumerate(quiet):
            run = run + 1 if q else 0
            if run != 15:
                continue
            end = i - 14
            while start < end and quiet[start]:
                start += 1
            if 50 <= end - start <= 200 and taken < 3 and len(found) < wanted and is_voice(x[start * hop:end * hop]):
                a, b = max(0, (start - 5) * hop), min(len(x), (end + 5) * hop)
                gain = 23000 / max(1, max(map(abs, x)))
                found.append(dict(clip, samples=array.array("h", (int(v * gain) for v in x[a:b])),
                                  onset=start * hop / RATE - a / RATE, offset=end * hop / RATE - a / RATE))
                taken += 1
            start = end
    return found


def run(work, program, wanted):
    for name in wanted or SETS:
        folder, results = f"{work}/recordings/{name}", f"{work}/results/{name}"
        os.makedirs(results, exist_ok=True)
        for file in sorted(f for f in os.listdir(folder) if f.endswith(".wav")):
            target = f"{results}/{file[:-4]}.json"
            started = time.monotonic()
            subprocess.run([program, f"{folder}/{file}", "--format", "json", "--output", target, *SETS[name]],
                           check=True, stderr=subprocess.PIPE if name == "silent" else None)
            answer = json.load(open(target))
            answer["took"] = round(time.monotonic() - started, 1)
            json.dump(answer, open(target, "w"), ensure_ascii=False)


# --- The tables ------------------------------------------------------------------

def tokens(text, language):
    text = unicodedata.normalize("NFKC", text).lower()
    text = "".join(c if unicodedata.category(c)[0] in "LNM" else " " for c in text)
    return list(re.sub(r"\s+", "", text)) if language in BY_CHARACTER else text.split()


def edits(a, b):
    row = list(range(len(b) + 1))
    for i, x in enumerate(a, 1):
        before, row[0] = row[0], i
        for j, y in enumerate(b, 1):
            before, row[j] = row[j], min(row[j] + 1, row[j - 1] + 1, before + (x != y))
    return row[-1]


def at(values, share):
    values = sorted(values)
    return values[round(share * (len(values) - 1))] if values else float("nan")


def words_of(answer):
    """Every word with the subtitle it is in."""
    return [dict(w, subtitle=s, first=i == 0) for s in answer["segments"] for i, w in enumerate(s.get("words") or [])]


def inside(words, mark, room=.6):
    return [w for w in words if mark["onset"] - room <= (w["start"] + w["end"]) / 2 <= mark["offset"] + room]


def text_errors(words, marks):
    wrong = total = 0
    for mark in marks:
        said = tokens(mark["text"], mark["language"])
        wrong += edits(said, tokens("".join(w["word"] for w in inside(words, mark)), mark["language"]))
        total += len(said)
    return wrong, total


def results(work, name):
    folder = f"{work}/results/{name}"
    for file in sorted(os.listdir(folder)) if os.path.isdir(folder) else []:
        marks = json.load(open(f"{work}/recordings/{name}/{file}"))
        with wave.open(f"{work}/recordings/{name}/{file[:-5]}.wav") as f:
            seconds = f.getnframes() / RATE
        yield file[:-5], json.load(open(f"{folder}/{file}")), marks, seconds


def language_share(words, language):
    """The part of the spoken time that is in the right language."""
    time_in = Counter()
    for w in words:
        time_in[(w["subtitle"].get("asr") or {}).get("language")] += w["end"] - w["start"]
    return time_in[code(language)] / (sum(time_in.values()) or 1)


def report(work):
    percent = lambda part, whole: f"{100 * part / whole:.1f} %" if whole else "-"
    print("## One language in each recording\n")
    print("| Language | Engine | Wrong words | Right language | Start of the subtitle: median / 90 % / worst | Speed |")
    print("| --- | --- | --- | --- | --- | --- |")
    starts = []
    for language, answer, marks, seconds in results(work, "clean"):
        words = words_of(answer)
        engines = Counter(w["subtitle"]["asr"]["engine"] for w in words)
        mine = []
        for mark in marks:
            heard = inside(words, mark)
            if mark["file"] in CLIPS[language]["onsets"] and heard:
                truth = mark["start"] + CLIPS[language]["onsets"][mark["file"]]
                word = heard[0]
                mine.append(abs((word["subtitle"] if word["first"] else word)["start"] - truth) * 1000)
        starts += mine
        unit = "characters" if language in BY_CHARACTER else "words"
        times = f"{at(mine, .5):.0f} / {at(mine, .9):.0f} / {max(mine):.0f} ms ({len(mine)})" if mine else "-"
        print(f"| {code(language)} | {', '.join(e for e, _ in engines.most_common())} | "
              f"{percent(*text_errors(words, marks))} ({unit}) | {100 * language_share(words, language):.1f} % | {times} | "
              f"{seconds / answer['took']:.0f}x |")
    if starts:
        print(f"\nStart of the subtitle in all of them: median {at(starts, .5):.0f} ms, 90 % within {at(starts, .9):.0f} ms, "
              f"worst {max(starts):.0f} ms ({len(starts)} starts read on spectrograms).")

    print("\n## With names as key terms\n\n| Language | Wrong words without them | With them |\n| --- | --- | --- |")
    before, both = {name: text_errors(words_of(answer), marks) for name, answer, marks, _ in results(work, "clean")}, []
    for language, answer, marks, _ in results(work, "terms"):
        both.append((before[language], text_errors(words_of(answer), marks)))
        print(f"| {code(language)} | {percent(*both[-1][0])} | {percent(*both[-1][1])} |")
    if both:
        print("| all | " + " | ".join(percent(sum(b[i][0] for b in both), sum(b[i][1] for b in both)) for i in (0, 1)) + " |")

    print("\n## Spanish of several countries\n\n| Country | Sentences | Speakers | Wrong words | Right language |\n| --- | --- | --- | --- | --- |")
    for country, answer, marks, _ in results(work, "accents"):
        words, speakers = words_of(answer), {m["file"].rsplit("_", 1)[0] for m in marks}
        print(f"| {COUNTRIES[country]} | {len(marks)} | {len(speakers)} | {percent(*text_errors(words, marks))} | "
              f"{100 * language_share(words, 'es_419'):.1f} % |")

    print("\n## Languages one after another, 10 s or more of each\n\n| Language | Right | Wrong words |\n| --- | --- | --- |")
    right, count, wrong, total, missed = Counter(), Counter(), Counter(), Counter(), []
    for name, answer, marks, _ in results(work, "mixed"):
        words = words_of(answer)
        for mark in marks:
            language, heard = mark["language"], inside(words, mark, .3)
            ok = language_share(heard, language) > .5
            right[language] += ok
            count[language] += 1
            if not ok:
                missed.append(f"{name} {mark['onset']:.0f} s ({code(language)})")
            w, t = text_errors(words, [mark])
            wrong[language], total[language] = wrong[language] + w, total[language] + t
    for language in sorted(count):
        print(f"| {code(language)} | {right[language]} of {count[language]} | {percent(wrong[language], total[language])} |")
    print(f"| all | {sum(right.values())} of {sum(count.values())} ({percent(sum(right.values()), sum(count.values()))}) | |")
    if missed:
        print("\nWrong language: " + ", ".join(missed))

    print("\n## Two people who interrupt each other\n\n| Language | Turns | Without text | Wrong words |\n| --- | --- | --- | --- |")
    for language, answer, marks, _ in results(work, "talk"):
        words, empty, sentences = words_of(answer), 0, {}
        for mark in marks:
            heard = "".join(w["word"] for w in inside(words, mark, .1))
            empty += not tokens(heard, language)
            sentences.setdefault(mark["file"], [mark["text"], ""])[1] += heard + " "
        both = [(tokens(said, language), tokens(heard, language)) for said, heard in sentences.values()]
        print(f"| {code(language)} | {len(marks)} | {empty} | {percent(sum(edits(*b) for b in both), sum(len(b[0]) for b in both))} |")

    print("\n## Phrases of 0.5 to 2 s\n\n| Language | Phrases | Without text | In another alphabet | Words that are in the sentence |\n| --- | --- | --- | --- | --- |")
    for language, answer, marks, _ in results(work, "short"):
        words, empty, strange, good, all_words = words_of(answer), 0, 0, 0, 0
        for mark in marks:
            said = tokens("".join(w["word"] for w in inside(words, mark, .3)), language)
            empty += not said
            strange += any("LATIN" not in unicodedata.name(c, "LATIN") for w in said for c in w if c.isalpha())
            good, all_words = good + sum(w in tokens(mark["text"], language) for w in said), all_words + len(said)
        print(f"| {code(language)} | {len(marks)} | {empty} | {strange} | {percent(good, all_words)} |")

    print("\n## With something under the voice\n\n| Recording | Wrong words | Median start | Marked for review |\n| --- | --- | --- | --- |")
    for name, answer, marks, _ in results(work, "noise"):
        words = words_of(answer)
        early = [abs(h[0]["start"] - m["onset"]) * 1000 for m in marks if (h := inside(words, m))]
        marked = sum(bool((s.get("asr") or {}).get("review")) for s in answer["segments"])
        print(f"| {name} | {percent(*text_errors(words, marks))} | {at(early, .5):.0f} ms | {marked} of {len(answer['segments'])} |")

    print("\n## Without voices\n\n| Recording | Length | Subtitles |\n| --- | --- | --- |")
    for name, answer, _, seconds in results(work, "silent"):
        said = " / ".join(s["text"] for s in answer["segments"])[:80]
        print(f"| {name} | {seconds:.0f} s | {len(answer['segments'])} {said} |")

    for name, answer, marks, seconds in results(work, "long"):
        words, seen = words_of(answer), {}
        for mark in marks:
            heard = inside(words, mark)
            if heard:
                seen.setdefault(mark["file"], []).append((heard[0]["start"] - mark["onset"]) * 1000)
        drift = [abs(v[-1] - v[0]) for v in seen.values() if len(v) > 1]
        crossed = sum(b["start"] < a["end"] - 1e-6 for a, b in zip(answer["segments"], answer["segments"][1:]))
        print(f"\n## A long recording\n\n{seconds / 3600:.2f} hours of {code(name)} in {answer['took'] / 60:.1f} minutes "
              f"({seconds / answer['took']:.0f}x): {len(answer['segments'])} subtitles, {crossed} over the next one, "
              f"{percent(*text_errors(words, marks))} wrong words. The same sentences start the recording and end it: "
              f"their starts differ by {at(drift, .5):.0f} ms (median) and {max(drift):.0f} ms (worst).")


if __name__ == "__main__":
    command, *args = sys.argv[1:] or ["help"]
    if command == "fetch" and len(args) == 1:
        fetch(*args)
    elif command == "make" and len(args) in (2, 3):
        make(*args)
    elif command == "run" and len(args) >= 2 and set(args[2:]) <= set(SETS):
        run(args[0], args[1], args[2:])
    elif command == "report" and len(args) == 1:
        report(*args)
    else:
        raise SystemExit(__doc__)
