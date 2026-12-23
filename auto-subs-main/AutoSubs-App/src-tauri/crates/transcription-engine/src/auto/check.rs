//! Does this text look like what was said?
//!
//! Parakeet neither takes nor returns a language, so on short or unclear speech
//! it can write in another language or alphabet. These checks compare its text
//! with the language heard in the audio. They only judge; nothing here edits
//! or invents text.

use std::ops::Range;

use unicode_normalization::char::is_combining_mark;

use super::sections::same_word;
use crate::types::WordTimestamp;

/// The formatter marks each subtitle by the same limit as whole sections.
pub use crate::formatting::review_confidence;

/// Mean word confidence under which a section is worth a second opinion. Clean
/// speech never gets there; with loud music behind it, asking again fixes some.
pub const RETRY_CONFIDENCE: f32 = 0.8;
/// Speech without any text shorter than this is not reported: a breath, a
/// cough or a click can pass for speech that long.
const MIN_EMPTY_SECS: f64 = 0.8;
/// Letters needed before the text says anything about its language.
const MIN_LETTERS: usize = 60;
/// Confidence under which a word is more likely made up than said, and how much
/// doubt a run of words needs: the letters of each one times what it lacks. In
/// 25,000 words of whole speech in 14 languages, two went under it.
const MADE_UP_CONFIDENCE: f32 = 0.5;
const MADE_UP_DOUBT: f32 = 0.5;
/// Silence after the last word that means that the voice stopped there.
const STOP_SECS: f64 = 0.25;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// There is a voice and no text.
    NoText,
    WrongScript,
    WrongLanguage,
    LowConfidence,
    TooFast,
    TooSlow,
    Repeated,
}

impl Problem {
    /// Stable code, listed in docs/local-subtitles-design.md.
    pub fn code(self) -> &'static str {
        match self {
            Self::NoText => "no_text",
            Self::WrongScript => "wrong_script",
            Self::WrongLanguage => "wrong_language",
            Self::LowConfidence => "low_confidence",
            Self::TooFast => "too_fast",
            Self::TooSlow => "too_slow",
            Self::Repeated => "repeated",
        }
    }

    /// How much it counts against a result when two have to be compared.
    fn cost(self) -> f32 {
        match self {
            Self::NoText | Self::WrongScript => 2.0,
            Self::WrongLanguage | Self::Repeated => 1.0,
            Self::TooFast | Self::TooSlow => 0.5,
            Self::LowConfidence => 0.25,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Verdict {
    pub problems: Vec<Problem>,
    pub confidence: Option<f32>,
}

impl Verdict {
    pub fn is_fine(&self) -> bool {
        self.problems.is_empty()
    }
    /// Higher is better.
    pub fn score(&self) -> f32 {
        self.confidence.unwrap_or(0.0) - self.problems.iter().map(|p| p.cost()).sum::<f32>()
    }
}

/// Judge the words recognised in `speech_secs` of speech in `language`.
pub fn judge(words: &[WordTimestamp], speech_secs: f64, language: &str) -> Verdict {
    let text: String = words.iter().map(|w| w.text.trim()).collect::<Vec<_>>().join(" ");
    let letters = text.chars().filter(|c| c.is_alphabetic()).count();
    let confidence = mean_confidence(words);
    let mut problems = Vec::new();

    if !text.chars().any(char::is_alphanumeric) {
        if speech_secs >= MIN_EMPTY_SECS {
            problems.push(Problem::NoText);
        }
        return Verdict { problems, confidence };
    }
    if !script_fits(&text, language) {
        problems.push(Problem::WrongScript);
    } else if letters >= MIN_LETTERS && !language_fits(&text, language) {
        problems.push(Problem::WrongLanguage);
    }
    if confidence.is_some_and(|c| c < RETRY_CONFIDENCE) {
        problems.push(Problem::LowConfidence);
    }
    match pace(&text, speech_secs, language) {
        Pace::Fast => problems.push(Problem::TooFast),
        Pace::Slow => problems.push(Problem::TooSlow),
        Pace::Fine => {}
    }
    if is_repetitive(&text, language) {
        problems.push(Problem::Repeated);
    }
    Verdict { problems, confidence }
}

/// Mean probability of the words, each counting by its length.
pub fn mean_confidence(words: &[WordTimestamp]) -> Option<f32> {
    let (mut total, mut weight) = (0.0f32, 0.0f32);
    for w in words {
        let letters = w.text.chars().filter(|c| c.is_alphanumeric()).count() as f32;
        if let (Some(p), true) = (w.probability, letters > 0.0) {
            total += p * letters;
            weight += letters;
        }
    }
    (weight > 0.0).then(|| total / weight)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Script {
    Latin,
    Cyrillic,
    Greek,
    Arabic,
    Hebrew,
    Han,
    Kana,
    Hangul,
    Thai,
    Devanagari,
    Other,
}

fn script_of(c: char) -> Option<Script> {
    if !c.is_alphabetic() {
        return None;
    }
    Some(match c as u32 {
        0x41..=0x24F | 0x1E00..=0x1EFF | 0x2C60..=0x2C7F | 0xA720..=0xA7FF | 0xFF21..=0xFF5A => Script::Latin,
        0x370..=0x3FF | 0x1F00..=0x1FFF => Script::Greek,
        0x400..=0x52F | 0x1C80..=0x1C8F | 0x2DE0..=0x2DFF | 0xA640..=0xA69F => Script::Cyrillic,
        0x590..=0x5FF | 0xFB1D..=0xFB4F => Script::Hebrew,
        0x600..=0x6FF | 0x750..=0x77F | 0x8A0..=0x8FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF => Script::Arabic,
        0x900..=0x97F | 0xA8E0..=0xA8FF => Script::Devanagari,
        0xE00..=0xE7F => Script::Thai,
        0x1100..=0x11FF | 0x3130..=0x318F | 0xAC00..=0xD7FF => Script::Hangul,
        0x3040..=0x30FF | 0x31F0..=0x31FF | 0xFF66..=0xFF9F => Script::Kana,
        0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x323AF | 0x3005 | 0x3007 => Script::Han,
        _ => Script::Other,
    })
}

/// Scripts a language is written in, or `None` when this module does not know.
fn scripts(language: &str) -> Option<&'static [Script]> {
    use Script::*;
    Some(match language {
        "ru" | "uk" | "bg" | "be" | "mk" | "kk" | "tg" | "tt" | "ba" => &[Cyrillic],
        "sr" | "mn" | "uz" | "az" => &[Cyrillic, Latin],
        "el" => &[Greek],
        "ar" | "fa" | "ur" | "ps" | "sd" => &[Arabic],
        "he" | "yi" => &[Hebrew],
        "ja" => &[Kana, Han],
        "zh" | "yue" => &[Han],
        "ko" => &[Hangul, Han],
        "th" => &[Thai],
        "hi" | "mr" | "ne" | "sa" => &[Devanagari],
        "bn" | "as" | "gu" | "pa" | "ta" | "te" | "kn" | "ml" | "si" | "km" | "lo" | "my" | "bo" | "ka" | "hy" | "am" => {
            &[Other]
        }
        _ if language.len() == 2 || language == "haw" => &[Latin],
        _ => return None,
    })
}

/// Languages whose alphabet Whisper spells almost byte by byte. It writes at
/// most 220 pieces in one go: some 15 s of Hindi, over half a minute of Arabic.
pub fn is_spelled_out(language: &str) -> bool {
    matches!(scripts(language), Some([Script::Devanagari | Script::Thai | Script::Other]))
}

/// Names and brands keep their own alphabet, so part of the text may differ:
/// up to half in Latin letters inside another alphabet, one letter in eight the
/// other way round.
fn script_fits(text: &str, language: &str) -> bool {
    let Some(expected) = scripts(language) else { return true };
    let (mut fits, mut latin, mut foreign) = (0usize, 0usize, 0usize);
    for script in text.chars().filter_map(script_of) {
        if expected.contains(&script) {
            fits += 1;
        } else if script == Script::Latin {
            latin += 1;
        } else {
            foreign += 1;
        }
    }
    let total = fits + latin + foreign;
    total == 0 || (foreign * 8 <= total && latin * 2 <= total)
}

/// Languages whose written form is too close to tell apart from a sentence.
const CLOSE: &[&[&str]] = &[
    &["es", "gl", "pt", "ca", "it", "oc"],
    &["da", "no", "nn", "sv"],
    &["cs", "sk", "pl", "sl"],
    &["hr", "bs", "sr", "sl", "mk"],
    &["ru", "uk", "be", "bg", "mk", "sr"],
    &["nl", "af", "de"],
    &["et", "fi"],
    &["lt", "lv"],
    &["id", "ms", "jw", "su"],
    &["tr", "az"],
];

/// False only when the text is clearly in another language.
fn language_fits(text: &str, language: &str) -> bool {
    let Some(found) = whatlang::detect(text) else { return true };
    let Some(code) = whisper_code(found.lang()) else { return true };
    !found.is_reliable()
        || code == language
        || CLOSE.iter().any(|group| group.contains(&code) && group.contains(&language))
}

/// The language a text is written in, when there is no doubt about it.
pub fn written_language(text: &str) -> Option<&'static str> {
    whatlang::detect(text).filter(|found| found.is_reliable()).and_then(|found| whisper_code(found.lang()))
}

fn whisper_code(lang: whatlang::Lang) -> Option<&'static str> {
    use whatlang::Lang::*;
    Some(match lang {
        Spa => "es", Eng => "en", Por => "pt", Fra => "fr", Deu => "de", Ita => "it", Nld => "nl", Cat => "ca",
        Pol => "pl", Ces => "cs", Slk => "sk", Slv => "sl", Hrv => "hr", Srp => "sr", Ron => "ro", Hun => "hu",
        Swe => "sv", Dan => "da", Nob => "no", Fin => "fi", Est => "et", Lav => "lv", Lit => "lt", Tur => "tr",
        Rus => "ru", Ukr => "uk", Bul => "bg", Bel => "be", Mkd => "mk", Ell => "el", Ind => "id", Vie => "vi",
        _ => return None,
    })
}

/// Languages written without spaces between words.
pub fn is_unspaced(language: &str) -> bool {
    matches!(language, "zh" | "yue" | "ja" | "th" | "lo" | "km" | "my" | "bo")
}

enum Pace {
    Fine,
    Fast,
    Slow,
}

/// Fast speakers reach about six words a second. More than that is made up;
/// far fewer than one, over a few seconds, means part of it is missing.
fn pace(text: &str, speech_secs: f64, language: &str) -> Pace {
    let (count, fast, slow) = if is_unspaced(language) {
        (text.chars().filter(|c| c.is_alphanumeric()).count(), 16.0, 0.8)
    } else {
        (text.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).count(), 7.5, 0.35)
    };
    let secs = speech_secs.max(0.4);
    // One or two words say nothing about the pace.
    if count > 3 && count as f64 / secs > fast {
        Pace::Fast
    } else if speech_secs >= 4.0 && (count as f64) / secs < slow {
        Pace::Slow
    } else {
        Pace::Fine
    }
}

/// The same phrase over and over, which is how a recogniser gets stuck.
/// People repeat a word three or four times; hardly ever a sentence.
fn is_repetitive(text: &str, language: &str) -> bool {
    let units: Vec<String> = if is_unspaced(language) {
        text.chars().filter(|c| c.is_alphanumeric()).map(String::from).collect()
    } else {
        text.split_whitespace()
            .map(|w| w.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>())
            .filter(|w| !w.is_empty())
            .collect()
    };
    (1..=12).any(|size| {
        let limit = match (size, is_unspaced(language)) {
            (1, _) | (2, true) => 6,
            (2..=3, _) => 4,
            _ => 3,
        };
        (0..units.len()).any(|at| {
            units.len() >= at + size * limit
                && (1..limit).all(|k| units[at..at + size] == units[at + size * k..at + size * (k + 1)])
        })
    }) || text.split_whitespace().any(is_loop)
}

/// A word with the same one to four letters over and over, longer than any laugh, or the
/// same digits, longer than any number. Whisper gets stuck like that in Hindi.
fn is_loop(word: &str) -> bool {
    let stuck = |signs: Vec<char>, limit: usize| {
        (1..=4).any(|size| {
            let same: Vec<bool> = signs.iter().zip(signs.iter().skip(size)).map(|(a, b)| a == b).collect();
            same.split(|s| !s).any(|run| run.len() + size >= limit)
        })
    };
    stuck(word.chars().filter(|c| c.is_alphabetic() || is_combining_mark(*c)).collect(), 16)
        || stuck(word.chars().filter(|c| c.is_numeric()).collect(), 30)
}

/// The words without those that are a loop, or that come in the same group of one to four
/// more times in a row than anybody would say them.
pub fn without_loops(words: Vec<WordTimestamp>) -> Vec<WordTimestamp> {
    const TIMES: usize = 12;
    let mut stuck: Vec<bool> = words.iter().map(|w| is_loop(&w.text)).collect();
    for size in 1..=4 {
        let mut same = 0;
        for i in size..words.len() {
            same = if same_word(&words[i].text, &words[i - size].text) { same + 1 } else { 0 };
            if same + size >= size * TIMES {
                stuck[i + 1 - same - size..=i].fill(true);
            }
        }
    }
    words.into_iter().zip(stuck).filter(|(_, stuck)| !stuck).map(|(word, _)| word).collect()
}

/// The words without those that Parakeet made up, going by how little it believed in
/// them. When a voice breaks off in the middle of a sentence, as in a quick cut, it
/// finishes the sentence on its own: "the storms of the bed of the bed". A single
/// unsure word can be a name, so it only goes when the voice stops after it.
pub fn without_made_up(words: &[WordTimestamp]) -> Vec<WordTimestamp> {
    let doubt: Vec<f32> = words
        .iter()
        .map(|w| {
            let letters = w.text.chars().filter(|c| c.is_alphanumeric()).count().max(1);
            (MADE_UP_CONFIDENCE - w.probability.unwrap_or(1.0)) * letters as f32
        })
        .collect();
    let mut made_up = vec![false; words.len()];
    let mut left = vec![0..words.len()];
    while let Some(range) = left.pop() {
        let (run, sum) = most_doubtful(&doubt, range.clone());
        if sum < MADE_UP_DOUBT {
            continue;
        }
        let stops = words.get(run.end).is_none_or(|next| next.start - words[run.end - 1].end >= STOP_SECS);
        if run.len() > 1 || stops {
            made_up[run.clone()].fill(true);
        }
        left.push(range.start..run.start);
        left.push(run.end..range.end);
    }
    words.iter().zip(made_up).filter(|(_, made_up)| !made_up).map(|(word, _)| word.clone()).collect()
}

/// The run of words in `range` with the highest sum of doubts.
fn most_doubtful(doubt: &[f32], range: Range<usize>) -> (Range<usize>, f32) {
    let mut best = (range.start..range.start, 0.0);
    let (mut start, mut sum) = (range.start, 0.0);
    for i in range {
        if sum <= 0.0 {
            (start, sum) = (i, 0.0);
        }
        sum += doubt[i];
        if sum > best.1 {
            best = (start..i + 1, sum);
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str, probability: f32) -> Vec<WordTimestamp> {
        text.split(' ')
            .enumerate()
            .map(|(i, w)| WordTimestamp {
                text: w.into(),
                start: i as f64 * 0.4,
                end: i as f64 * 0.4 + 0.3,
                probability: Some(probability),
            })
            .collect()
    }
    fn problems(text: &str, secs: f64, language: &str) -> Vec<Problem> {
        judge(&words(text, 0.9), secs, language).problems
    }

    /// Words with the confidence of each: "las:0.99 tormentas:0.76", and "|" for a pause.
    fn said(text: &str) -> Vec<WordTimestamp> {
        let mut at = 0.0;
        let mut out = Vec::new();
        for item in text.split(' ') {
            let Some((word, probability)) = item.split_once(':') else {
                at += 0.4;
                continue;
            };
            out.push(WordTimestamp { text: word.into(), start: at, end: at + 0.1, probability: probability.parse().ok() });
            at += 0.1;
        }
        out
    }
    fn believed(text: &str) -> String {
        without_made_up(&said(text)).iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn an_ending_nobody_said_is_not_written() {
        // As Parakeet wrote them, with the voice stopped in the middle of the sentence.
        assert_eq!(
            believed("ventarrones,:0.80 las:0.99 tormentas:0.76 de:0.45 la:0.20 cama:0.12 de:0.65 la:0.27 cama:0.13 de:0.65 la:0.29 cama.:0.10"),
            "ventarrones, las tormentas"
        );
        assert_eq!(believed("suivre:1.0 une:0.92 autre:0.19 chose.:0.18"), "suivre une");
        // The same in the middle: the next sentence comes at once.
        assert_eq!(believed("contra:1.0 la:0.9 ciudad:0.36 de:0.47 la:0.46 ciudad.:0.38 Se:0.99 recomienda:1.0"), "contra la Se recomienda");
        // One word at the end, when the voice stops.
        assert_eq!(believed("en:1.0 los:1.0 parques:0.99 Cape:0.28"), "en los parques");
        assert_eq!(believed("en:1.0 los:1.0 parques:0.99 Cape:0.28 | Mañana:1.0 más:1.0"), "en los parques Mañana más");
    }

    #[test]
    fn words_that_are_only_unclear_stay() {
        // Names, a word between sure ones, and a short one there is little to say about.
        for text in ["en:1.0 Poutukawa:0.67 Biutaguas:0.56", "de:1.0 Dunlap:0.30 y:1.0 más:1.0", "voy:1.0 a:0.2"] {
            let all: Vec<&str> = text.split(' ').map(|item| item.split(':').next().unwrap()).collect();
            assert_eq!(believed(text), all.join(" "));
        }
        assert!(without_made_up(&[]).is_empty());
        // Without a confidence there is nothing to go by.
        let plain: Vec<WordTimestamp> = said("hola:0.1 a:0.1 todos:0.1").into_iter().map(|w| WordTimestamp { probability: None, ..w }).collect();
        assert_eq!(without_made_up(&plain).len(), 3);
    }

    #[test]
    fn some_alphabets_take_whisper_more_room() {
        assert!(["hi", "th", "ta", "ka"].iter().all(|l| is_spelled_out(l)));
        assert!(["es", "ar", "ja", "zh", "ko", "he", "tr"].iter().all(|l| !is_spelled_out(l)));
    }

    #[test]
    fn good_text_passes() {
        assert_eq!(problems("Hola, ¿qué tal estás hoy?", 1.8, "es"), vec![]);
        assert_eq!(problems("Привет, как у тебя дела сегодня", 2.0, "ru"), vec![]);
        assert_eq!(problems("今日は天気がいいですね", 2.0, "ja"), vec![]);
        assert_eq!(problems("مرحبا بالعالم كيف حالك", 2.0, "ar"), vec![]);
    }

    #[test]
    fn spanish_in_cyrillic_is_caught() {
        // Real output of Parakeet for a one second Spanish phrase.
        assert_eq!(problems("Єльо о Польво", 1.0, "es"), vec![Problem::WrongScript]);
        assert_eq!(problems("Поуту Кава", 0.9, "es"), vec![Problem::WrongScript]);
        assert_eq!(problems("Hello there my friend", 1.5, "ru"), vec![Problem::WrongScript]);
    }

    #[test]
    fn foreign_names_do_not_fail_the_alphabet() {
        assert_eq!(problems("Я купил новый iPhone в магазине", 2.5, "ru"), vec![]);
        assert_eq!(problems("新しい YouTube の動画です", 2.0, "ja"), vec![]);
        assert_eq!(problems("El libro se titula Война y me gustó mucho leerlo durante las vacaciones", 5.0, "es"), vec![]);
    }

    #[test]
    fn long_text_in_another_language_is_caught() {
        let english = "This is a completely different sentence that nobody would ever mistake for Spanish text";
        assert_eq!(problems(english, 5.0, "es"), vec![Problem::WrongLanguage]);
        // Too short to be sure, and close languages are never told apart.
        assert_eq!(problems("This is fine", 1.0, "es"), vec![]);
        let portuguese = "Hoje vamos falar sobre as coisas mais importantes que aconteceram durante esta semana";
        assert_eq!(problems(portuguese, 5.0, "es"), vec![]);
    }

    #[test]
    fn voice_without_text_is_reported_unless_it_is_a_breath() {
        assert_eq!(judge(&[], 2.0, "es").problems, vec![Problem::NoText]);
        assert_eq!(judge(&words("...", 0.9), 2.0, "es").problems, vec![Problem::NoText]);
        assert!(judge(&[], 0.4, "es").is_fine());
    }

    #[test]
    fn impossible_pace_is_caught() {
        assert_eq!(problems("uno dos tres cuatro cinco seis siete ocho nueve diez", 1.0, "es"), vec![Problem::TooFast]);
        assert_eq!(problems("hola a", 12.0, "es"), vec![Problem::TooSlow]);
        assert_eq!(problems("sí claro", 0.3, "es"), vec![]);
    }

    #[test]
    fn getting_stuck_is_caught_and_normal_repetition_is_not() {
        assert!(problems("y luego y luego y luego y luego y luego", 4.0, "es").contains(&Problem::Repeated));
        assert!(problems("gracias por ver el video gracias por ver el video gracias por ver el video", 6.0, "es").contains(&Problem::Repeated));
        assert!(!problems("no no no no lo sé", 2.5, "es").contains(&Problem::Repeated));
        assert!(problems("ありがとうありがとうありがとう", 3.0, "ja").contains(&Problem::Repeated));
        assert!(!problems("わくわくする", 1.0, "ja").contains(&Problem::Repeated));
    }

    #[test]
    fn getting_stuck_inside_a_word_is_caught() {
        // What Whisper wrote in Hindi, where the vowel is a letter of its own.
        for (start, piece) in [("पूर्ष्", "व"), ("अपे", "वि"), ("पर", "ाश"), ("", "व्"), ("मिद्", "्श"), ("वबश", "़"), ("1-1-1-", "5-5-")] {
            let word = format!("{start}{}", piece.repeat(24));
            assert!(is_loop(&word), "{word}");
            assert!(problems(&format!("और {word} है"), 3.0, "hi").contains(&Problem::Repeated));
        }
        for word in ["jajajajajaja", "Nooooooo", "Rindfleischetikettierungsüberwachung", "100000000000000000000", "3.14159265358979323846264338327950288", "—————————————————"] {
            assert!(!is_loop(word), "{word}");
        }
    }

    #[test]
    fn only_loops_are_taken_out() {
        let left = |text: &str| {
            without_loops(words(text, 0.9)).iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ")
        };
        assert_eq!(left(&format!("y entonces {}fue todo", "gol ".repeat(30))), "y entonces fue todo");
        assert_eq!(left(&format!("así {}termina", "y luego otra vez ".repeat(12))), "así termina");
        assert_eq!(left(&format!("एक {} दो", "वि".repeat(20))), "एक दो");
        let shouted = format!("y {}qué golazo", "gol, Gol ".repeat(5));
        assert_eq!(left(&shouted), shouted);
        assert_eq!(left("no no no no lo sé"), "no no no no lo sé");
        assert_eq!(left(""), "");
    }

    #[test]
    fn low_confidence_is_reported_and_short_words_weigh_less() {
        assert_eq!(judge(&words("algo que no se entiende bien", 0.3), 2.5, "es").problems, vec![Problem::LowConfidence]);
        let mut mixed = words("a extraordinariamente", 0.95);
        mixed[0].probability = Some(0.1);
        assert!(judge(&mixed, 1.5, "es").is_fine());
    }

    #[test]
    fn a_result_in_the_right_alphabet_wins() {
        let wrong = judge(&words("Поуту Кава", 0.95), 1.0, "es");
        let right = judge(&words("puerto cava", 0.45), 1.0, "es");
        assert!(right.score() > wrong.score());
        assert!(judge(&[], 2.0, "es").score() < right.score());
    }
}
