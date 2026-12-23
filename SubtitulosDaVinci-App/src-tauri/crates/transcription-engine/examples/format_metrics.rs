//! Measure how the formatter's subtitles compare with common subtitling
//! guidelines, on saved Subtítulos DaVinci transcripts.
//!
//! cargo run --example format_metrics -- <transcript.json>... [--examples] [--dump=<setup>]
//!
//! Each transcript's `originalSegments` (raw engine words), or a plain list of
//! segments, is formatted as the app did before caption styles (one line,
//! Standard length) and with every caption style of today, with the style's own
//! limits for the script of the text. For each, the tool counts subtitles that
//! break a guideline and, with `--examples`, prints a few of each kind;
//! `--dump=Standard` prints every subtitle of one of the setups.
//!
//! "phrase" and "word" judge every place a line or a subtitle ends in the middle
//! of speech. They use word lists of their own, so they don't just repeat what
//! the formatter believes.

use serde_json::Value;
use transcription_engine::formatting::process_segments_until;
use transcription_engine::{CueTiming, FormatStyle, PostProcessConfig, Segment, SegmentAsr, TextDensity, WordTimestamp, style_script};
use unicode_segmentation::UnicodeSegmentation;

/// A name, and the style it stands for; the oldest setup had none.
const SETUPS: [(&str, Option<FormatStyle>); 6] = [
    ("Legacy", None),
    ("Standard", Some(FormatStyle::Standard)),
    ("YouTube", Some(FormatStyle::Youtube)),
    ("Shorts", Some(FormatStyle::Social)),
    ("Broadcast", Some(FormatStyle::Broadcast)),
    ("Film & TV", Some(FormatStyle::Film)),
];

/// Reading speed the oldest setup is judged against: it had no limit of its own.
const LEGACY_CPS: f64 = 20.0;

fn load(path: &str) -> (String, Vec<Segment>) {
    let json: Value = serde_json::from_str(&std::fs::read_to_string(path).expect("read")).expect("json");
    let lang = json["language"].as_str().unwrap_or("auto").to_string();
    let segments = json["originalSegments"]
        .as_array()
        .or_else(|| json.as_array())
        .expect("a transcript or a list of segments")
        .iter()
        .map(|s| Segment {
            asr: serde_json::from_value::<SegmentAsr>(s["asr"].clone()).ok(),
            start: s["start"].as_f64().unwrap_or(0.0),
            end: s["end"].as_f64().unwrap_or(0.0),
            text: s["text"].as_str().unwrap_or("").to_string(),
            speaker_id: s["speaker_id"].as_str().map(str::to_string),
            words: s["words"].as_array().map(|ws| {
                ws.iter()
                    .map(|w| WordTimestamp {
                        text: w["word"].as_str().or(w["text"].as_str()).unwrap_or("").to_string(),
                        start: w["start"].as_f64().unwrap_or(0.0),
                        end: w["end"].as_f64().unwrap_or(0.0),
                        probability: w["probability"].as_f64().map(|p| p as f32),
                    })
                    .collect()
            }),
        })
        .collect();
    (lang, segments)
}

fn config(lang: &str, segments: &[Segment], style: Option<FormatStyle>) -> PostProcessConfig {
    let text: Vec<&str> = segments.iter().map(|s| s.text.as_str()).collect();
    let text = text.join(" ");
    let lang = if lang == "None" { "auto" } else { lang };
    let mut cfg = if lang == "auto" { PostProcessConfig::for_text(&text) } else { PostProcessConfig::for_language(lang) };
    match style {
        Some(style) => cfg.apply_style(style, style_script(lang, &text)).expect("a style's own values are valid"),
        None => {
            cfg.apply_density(TextDensity::Standard);
            cfg.max_lines = 1;
            cfg.apply_timing(&CueTiming::default()).expect("the default timing is valid");
        }
    }
    cfg
}

fn chars(text: &str) -> usize {
    text.replace('\n', "").graphemes(true).count()
}

fn ends_sentence(text: &str) -> bool {
    text.trim_end().ends_with(['.', '!', '?', '。', '！', '？', '…'])
}

/// Articles, prepositions and conjunctions no line should end on.
fn leaning_words(lang: &str) -> &'static str {
    match lang.split('-').next().unwrap_or(lang) {
        "es" => "el la los las un una unos unas de del al a en con por para sin sobre entre y e o u que mi su sus nuestro este esta muy no se",
        "en" => "the a an of to in on at for with by from and or but that my your his its their this very not into",
        "pt" => "o a os as um uma de do da dos das em no na nos nas com por para ao à e ou que seu sua não se muito",
        "fr" => "le la les un une des de du au aux en dans à par pour sur avec et ou que qui son sa ses ce cette ne se très",
        "de" => "der die das den dem des ein eine einen einem einer in im am an auf zu zum zur von vom mit für und oder dass bei aus nicht",
        "it" => "il lo la i gli le un una di del della dei in nel nella a al alla con per da dal e o che suo sua non si molto",
        "nl" => "de het een van in op te met voor aan bij en of dat die niet zijn haar",
        "ru" => "в во на с со к по о об от до из за у под для и или но что не",
        "uk" => "в у на з із до по від за під для і й та або що не",
        "pl" => "w we z ze na do od za po dla i oraz lub że nie",
        _ => "",
    }
}

/// Whether a break separates words that are read together: it leaves an article,
/// a preposition or a conjunction hanging, splits a name or parts a number from
/// what it counts.
fn splits_phrase(before: &str, after: &str, lang: &str) -> bool {
    let words: Vec<&str> = before.split_whitespace().collect();
    let (Some(last), Some(next)) = (words.last(), after.split_whitespace().next()) else { return false };
    let capital = |word: &str| word.chars().next().is_some_and(char::is_uppercase);
    let starts_sentence = words.len() < 2 || ends_sentence(words[words.len() - 2]);
    let name = !lang.starts_with("de") && capital(last) && capital(next) && !starts_sentence;
    let number = last.chars().all(|c| c.is_ascii_digit()) && next.chars().next().is_some_and(char::is_lowercase);
    leaning_words(lang).split(' ').any(|word| word == last.to_lowercase()) || (name && last.ends_with(char::is_alphanumeric)) || number
}

/// Whether a sentence ends inside a subtitle that doesn't hold whole sentences:
/// it starts or ends in the middle of another one.
fn mixes_sentences(text: &str, starts_sentence: bool) -> bool {
    let words: Vec<&str> = text.split_whitespace().collect();
    let Some((_, before_last)) = words.split_last() else { return false };
    before_last.iter().any(|word| ends_sentence(word)) && !(starts_sentence && ends_sentence(text))
}

/// Whether a break falls inside a number or a word written in letters.
fn cuts_word(before: &str, after: &str, spaced: bool) -> bool {
    let part = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
    !spaced && part(before.chars().last()) && part(after.chars().next())
}

#[derive(Default)]
struct Tally {
    cues: usize,
    /// Faster than the reading speed even after holding the subtitle.
    too_fast: usize,
    /// Faster than the reading speed as spoken, before any hold.
    too_fast_spoken: usize,
    too_short: usize,
    /// A one-line scrap under a third of the line limit that finishes the
    /// previous subtitle's sentence.
    leftovers: usize,
    /// A whole short sentence (under a third of the line) on its own, right
    /// after another subtitle: a candidate to share a subtitle.
    lone_short_sentences: usize,
    /// Subtitles with the end of one sentence and the start of the next, where
    /// at least one of the two goes on in another subtitle.
    mixed: usize,
    /// Two-line subtitles whose shorter line is under half the longer.
    unbalanced: usize,
    two_line: usize,
    /// Gaps above the minimum but under half a second: the screen blinks.
    blink_gaps: usize,
    gaps: usize,
    /// Line and subtitle ends in the middle of speech.
    breaks: usize,
    split_phrases: usize,
    cut_words: usize,
    durations: Vec<f64>,
    examples: Vec<(&'static str, String)>,
}

fn measure(cues: &[Segment], spoken: &[Segment], cfg: &PostProcessConfig, lang: &str) -> Tally {
    let mut t = Tally { cues: cues.len(), ..Default::default() };
    let limit = cfg.max_chars_per_sec.unwrap_or(LEGACY_CPS);
    let cpl = cfg.max_chars_per_line.min(200) as f64;
    let min_dur = cfg.min_sub_dur;
    let gap = cfg.min_gap_sec;
    let fmt = |c: &Segment| format!("{:>8.2}  {:.2}s  {}", c.start, c.end - c.start, c.text.replace('\n', " / "));
    let add = |t: &mut Tally, kind: &'static str, text: String| {
        if t.examples.iter().filter(|(k, _)| *k == kind).count() < 4 {
            t.examples.push((kind, text));
        }
    };

    for (i, cue) in cues.iter().enumerate() {
        let dur = cue.end - cue.start;
        let n = chars(&cue.text) as f64;
        t.durations.push(dur);
        if dur > 0.0 && n / dur > limit + 1e-6 {
            t.too_fast += 1;
            add(&mut t, "too fast", fmt(cue));
        }
        let spoken_dur = spoken[i].end - spoken[i].start;
        if spoken_dur <= 0.0 || n / spoken_dur > limit + 1e-6 {
            t.too_fast_spoken += 1;
        }
        if dur + 1e-3 < min_dur {
            t.too_short += 1;
            add(&mut t, "too short", fmt(cue));
        }
        let lines: Vec<&str> = cue.text.split('\n').collect();
        // Where each line ends: before the next one, or before the next subtitle unless a pause comes first.
        let next = cues.get(i + 1).filter(|next| next.speaker_id == cue.speaker_id && next.start - spoken[i].end < 0.5);
        let after = lines.iter().skip(1).copied().map(Some).chain([next.map(|next| next.text.as_str())]);
        let spoken_in = cue.asr.as_ref().map_or(lang, |asr| asr.language.as_str());
        for (line, after) in lines.iter().zip(after) {
            let Some(after) = after else { continue };
            t.breaks += 1;
            if splits_phrase(line, after, spoken_in) {
                t.split_phrases += 1;
                add(&mut t, "split phrase", format!("{line} | {}", after.split('\n').next().unwrap_or("")));
            }
            if cuts_word(line, after, cfg.insert_interword_space) {
                t.cut_words += 1;
                add(&mut t, "cut word", format!("{line} | {}", after.split('\n').next().unwrap_or("")));
            }
        }
        let goes_on = i > 0 && !ends_sentence(&cues[i - 1].text) && cues[i - 1].speaker_id == cue.speaker_id && cue.start - spoken[i - 1].end < 0.5;
        if mixes_sentences(&cue.text, !goes_on) {
            t.mixed += 1;
            add(&mut t, "mixed", fmt(cue));
        }
        if lines.len() == 2 {
            t.two_line += 1;
            let (a, b) = (chars(lines[0]) as f64, chars(lines[1]) as f64);
            if a.min(b) < a.max(b) * 0.5 {
                t.unbalanced += 1;
                add(&mut t, "unbalanced", fmt(cue));
            }
        }
        if i > 0 {
            let prev = &cues[i - 1];
            let space = cue.start - prev.end;
            let same_speaker = prev.speaker_id == cue.speaker_id;
            t.gaps += 1;
            if space > gap + 2e-3 && space < 0.5 {
                t.blink_gaps += 1;
            }
            let short = lines.len() == 1 && n < cpl / 3.0;
            if short && same_speaker && space < 0.3 && !ends_sentence(&prev.text) {
                t.leftovers += 1;
                add(&mut t, "leftover", format!("{}\n          after: {}", fmt(cue), fmt(prev)));
            } else if short && same_speaker && space < 0.5 && ends_sentence(&prev.text) && ends_sentence(&cue.text) {
                t.lone_short_sentences += 1;
                add(&mut t, "lone short sentence", fmt(cue));
            }
        }
    }
    t
}

fn pct(n: usize, of: usize) -> String {
    if of == 0 { "-".into() } else { format!("{:>5.1}%", 100.0 * n as f64 / of as f64) }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let show_examples = args.iter().any(|a| a == "--examples");
    let dump = args.iter().find_map(|a| a.strip_prefix("--dump="));
    for path in args.iter().filter(|a| !a.starts_with("--")) {
        let (lang, segments) = load(path);
        if segments.is_empty() {
            println!("\n## {path}: no speech, skipped");
            continue;
        }
        let name = std::path::Path::new(path).file_name().unwrap().to_string_lossy();
        let words: usize = segments.iter().map(|s| s.words.as_ref().map_or(0, Vec::len)).sum();
        let media_end = segments.last().map_or(0.0, |s| s.end) + 2.0;
        println!("\n## {name}  ({lang}, {words} words, {:.0} min)", (media_end - segments[0].start) / 60.0);
        println!(
            "{:<10} {:>5} {:>7} {:>7} {:>7} {:>7} {:>7} {:>7} {:>7} {:>7} {:>7} {:>7} {:>6}",
            "setup", "cues", "phrase", "word", "mixed", "fast", "spoken", "short", "leftov", "lone", "unbal", "blink", "median"
        );
        for (setup, style) in SETUPS {
            let cfg = config(&lang, &segments, style);
            let cues = process_segments_until(&segments, &cfg, media_end);
            // Each subtitle as spoken: from its first word to its last.
            let spoken: Vec<Segment> = cues
                .iter()
                .map(|c| {
                    let words = c.words.as_deref().unwrap_or(&[]);
                    let mut s = c.clone();
                    if let (Some(first), Some(last)) = (words.first(), words.last()) {
                        s.start = first.start;
                        s.end = last.end;
                    }
                    s
                })
                .collect();
            let mut t = measure(&cues, &spoken, &cfg, &lang);
            t.durations.sort_by(f64::total_cmp);
            let median = t.durations.get(t.durations.len() / 2).copied().unwrap_or(0.0);
            println!(
                "{:<10} {:>5} {:>7} {:>7} {:>7} {:>7} {:>7} {:>7} {:>7} {:>7} {:>7} {:>7} {:>5.2}s",
                setup,
                t.cues,
                pct(t.split_phrases, t.breaks),
                pct(t.cut_words, t.breaks),
                pct(t.mixed, t.cues),
                pct(t.too_fast, t.cues),
                pct(t.too_fast_spoken, t.cues),
                pct(t.too_short, t.cues),
                pct(t.leftovers, t.cues),
                pct(t.lone_short_sentences, t.cues),
                pct(t.unbalanced, t.two_line),
                pct(t.blink_gaps, t.gaps),
                median,
            );
            if dump == Some(setup) {
                for c in &cues {
                    println!("    {:>7.2}-{:>7.2} [{}] {}", c.start, c.end, c.speaker_id.as_deref().unwrap_or("-"), c.text.replace('\n', " / "));
                }
            }
            if show_examples {
                for (kind, text) in &t.examples {
                    println!("    [{kind}] {text}");
                }
            }
        }
    }
}
