//! Writing without spaces between words: Chinese, Japanese, Thai, Lao, Khmer
//! and Burmese.
//!
//! Engines cut these texts anywhere, so every character becomes a token, which
//! gives the same pieces whichever engine wrote them. Words in other scripts
//! ("YouTube", "2024") stay whole. A phrase model then says where one phrase
//! ends and the next starts; Lao, Khmer and Burmese have none, so they go by
//! the engine's own pieces and the spaces they put between clauses.

use super::languages::{Language, Role};
use super::phrases::{PhraseModel, chinese_model, phrase_scores};
use super::sense_units::{BEFORE_CONJUNCTION, BEFORE_PREPOSITION, CLAUSE, Mark, NEVER, PAUSE, PLAIN, SENTENCE, plain_mark};
use super::{StyleScript, Tok, is_trailing_punct, round3};
use unicode_segmentation::UnicodeSegmentation;

/// Added inside a phrase: this much, and up to [`INSIDE_PHRASE_RANGE`] more
/// the surer the model is that nothing starts there.
const INSIDE_PHRASE: f64 = 2.0;
const INSIDE_PHRASE_RANGE: f64 = 3.0;
/// A score this far below zero is as sure as it gets.
const SURE_SCORE: f64 = 2_000.0;
/// Between a number and the word that counts it: "3" + "人".
const HOLDS_COUNTER: f64 = 4.0;

/// Characters of the scripts that don't put spaces between words.
pub(super) fn is_unspaced(c: char) -> bool {
    matches!(c as u32,
        0x0E00..=0x0EFF                                     // Thai, Lao
        | 0x1000..=0x109F | 0xAA60..=0xAA7F                 // Burmese
        | 0x1780..=0x17FF                                   // Khmer
        | 0x3005..=0x3007 | 0x3040..=0x30FF | 0x31F0..=0x31FF | 0xFF66..=0xFF9F // Kana
        | 0x3100..=0x312F                                   // Bopomofo
        | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x3FFFF) // Han
}

/// A letter or digit of a script that does: it is part of a longer word.
fn is_spaced_letter(c: char) -> bool {
    c.is_alphanumeric() && !is_unspaced(c)
}

fn ends_spaced(tok: &Tok) -> bool {
    tok.word.chars().last().is_some_and(is_spaced_letter)
}

fn starts_spaced(tok: &Tok) -> bool {
    tok.word.chars().next().is_some_and(is_spaced_letter)
}

/// Cut a token's text into characters and whole words of other scripts. Marks
/// that close a phrase join the piece before them.
fn pieces(text: &str) -> Vec<(String, String, usize)> {
    let graphemes: Vec<&str> = text.graphemes(true).collect();
    let first = |index: usize| graphemes.get(index).and_then(|g| g.chars().next());
    let mut pieces: Vec<(String, String, usize)> = Vec::new();
    for (index, grapheme) in graphemes.iter().enumerate() {
        let c = grapheme.chars().next().unwrap_or(' ');
        if c.is_whitespace() {
            continue;
        }
        if let Some((word, punc, count)) = pieces.last_mut() {
            let in_word = punc.is_empty() && index > 0 && first(index - 1).is_some_and(|c| !c.is_whitespace());
            let after_letter = in_word && word.chars().last().is_some_and(is_spaced_letter);
            // "3.5", "10:30", "don't" and "Wi-Fi" are one word each.
            let connects = matches!(c, '.' | ',' | ':' | '\'' | '’' | '-' | '/' | '&' | '+' | '@' | '_')
                && first(index + 1).is_some_and(is_spaced_letter);
            let connected = in_word && word.chars().rev().nth(1).is_some_and(is_spaced_letter)
                && word.ends_with(['.', ',', ':', '\'', '’', '-', '/', '&', '+', '@', '_']);
            if (after_letter && (is_spaced_letter(c) || connects)) || (connected && is_spaced_letter(c)) {
                word.push_str(grapheme);
                *count += 1;
                continue;
            }
            if grapheme.chars().all(is_trailing_punct) {
                punc.push_str(grapheme);
                *count += 1;
                continue;
            }
        }
        pieces.push((grapheme.to_string(), String::new(), 1));
    }
    pieces
}

/// Turn the engine's tokens into one token per character, each with its share
/// of the time, and join the pieces of words from other scripts.
pub(super) fn split_tokens(toks: Vec<Tok>, joins: impl Fn(&Tok, &Tok) -> bool) -> Vec<Tok> {
    let mut out: Vec<Tok> = Vec::with_capacity(toks.len());
    for token in toks {
        let pieces = pieces(&token.word);
        let total: usize = pieces.iter().map(|(_, _, count)| count).sum();
        if total <= 1 {
            push(&mut out, token, &joins);
            continue;
        }
        let duration = (token.end - token.start).max(0.0);
        let time_at = |done: usize| round3(token.start + duration * done as f64 / total as f64);
        let last = pieces.len() - 1;
        let mut done = 0;
        for (index, (word, mut punc, count)) in pieces.into_iter().enumerate() {
            let start = time_at(done);
            done += count;
            if index == last {
                punc.push_str(&token.punc);
            }
            let piece = Tok {
                start,
                end: time_at(done),
                leading_space: index == 0 && token.leading_space,
                space_in_source: index == 0 && token.space_in_source,
                segment_break: index == 0 && token.segment_break,
                language_break: index == 0 && token.language_break,
                // A word of another script is a word, wherever the engine cut.
                word_start: index == 0 || word.chars().next().is_some_and(is_spaced_letter) || out.last().is_some_and(ends_spaced),
                word,
                punc,
                ..token.clone()
            };
            push(&mut out, piece, &joins);
        }
    }

    // Chinese and Japanese put no space between their own words, only between
    // the words of other scripts inside them. The rest do between clauses.
    for index in 1..out.len() {
        let (left, right) = (&out[index - 1], &out[index]);
        let shown = is_clause_spaced(right) || is_clause_spaced(left) || (ends_spaced(left) && starts_spaced(right));
        out[index].leading_space = out[index].space_in_source && shown;
    }
    out
}

fn push(out: &mut Vec<Tok>, tok: Tok, joins: &impl Fn(&Tok, &Tok) -> bool) {
    if let Some(previous) = out.last_mut()
        && ends_spaced(previous)
        && starts_spaced(&tok)
        && joins(previous, &tok)
    {
        previous.absorb(tok);
        return;
    }
    out.push(tok);
}

/// Thai, Lao, Khmer and Burmese, which separate clauses with a space.
fn is_clause_spaced(tok: &Tok) -> bool {
    tok.word.chars().next().is_some_and(|c| matches!(c as u32, 0x0E00..=0x0EFF | 0x1000..=0x109F | 0x1780..=0x17FF | 0xAA60..=0xAA7F))
}

/// Characters that must not start a line: closing marks, small kana, marks of
/// repetition and length (Japanese kinsoku shori), units after a number, and
/// the vowels and marks written after their consonant in Thai, Lao, Khmer and
/// Burmese (those that Unicode counts as characters of their own).
pub(super) fn violates_kinsoku_start(c: char) -> bool {
    matches!(c,
        '。' | '、' | '，' | '．' | '.' | ',' | '!' | '?' | '！' | '？' | '…' | '‥' | '：' | '；' | ':' | ';' | '・' | '･' | '｡' | '､'
        | '）' | ')' | '」' | '』' | '】' | '〉' | '》' | '〕' | '］' | '｝' | ']' | '}' | '｣' | '〟' | '”' | '’' | '»'
        | 'ぁ' | 'ぃ' | 'ぅ' | 'ぇ' | 'ぉ' | 'っ' | 'ゃ' | 'ゅ' | 'ょ' | 'ゎ' | 'ゕ' | 'ゖ'
        | 'ァ' | 'ィ' | 'ゥ' | 'ェ' | 'ォ' | 'ッ' | 'ャ' | 'ュ' | 'ョ' | 'ヮ' | 'ヵ' | 'ヶ' | 'ー'
        | 'ｧ' | 'ｨ' | 'ｩ' | 'ｪ' | 'ｫ' | 'ｬ' | 'ｭ' | 'ｮ' | 'ｯ' | 'ｰ'
        | '々' | '〻' | 'ゝ' | 'ゞ' | 'ヽ' | 'ヾ' | '〜' | '～' | '゠' | '–' | '—'
        | '%' | '％' | '‰' | '°' | '℃' | '℉' | '℧' | '㎞' | '㎏' | '㎝' | '㎡'
        | 'ะ' | 'า' | 'ำ' | 'ๅ' | 'ๆ' | 'ฯ' | 'ະ' | 'າ' | 'ຳ' | 'ໆ' | 'ຯ' | 'ៗ' | '။' | '၊' | '។' | '៕'
        | '\u{102B}' | '\u{102C}' | '\u{1038}' | '\u{1062}'..='\u{1064}' | '\u{1067}'..='\u{106D}' | '\u{1083}'
        | '\u{1087}'..='\u{108C}' | '\u{108F}' | '\u{109A}'..='\u{109C}' | '\u{AA7B}' | '\u{AA7D}')
}

/// Characters that must not end a line: opening marks, currency signs before
/// an amount, and the Thai and Lao vowels written before their consonant.
pub(super) fn violates_kinsoku_end(c: char) -> bool {
    matches!(c,
        '（' | '(' | '「' | '『' | '【' | '〈' | '《' | '〔' | '［' | '｛' | '[' | '{' | '｢' | '〝' | '“' | '‘' | '«'
        | '$' | '＄' | '€' | '£' | '￡' | '¥' | '￥' | '₩' | '№' | '＃' | '#'
        | 'เ' | 'แ' | 'โ' | 'ใ' | 'ไ' | 'ເ' | 'ແ' | 'ໂ' | 'ໃ' | 'ໄ')
}

/// Whether the characters on both sides allow a line to break between them.
pub(super) fn is_kinsoku_break(tokens: &[Tok], index: usize) -> bool {
    let (left, right) = (&tokens[index - 1], &tokens[index]);
    let last = left.punc.chars().last().or_else(|| left.word.chars().last());
    let next = right.word.chars().next().or_else(|| right.punc.chars().next());
    // The Khmer and Burmese signs that stack the next consonant, and a
    // consonant that closes the syllable before it.
    let stacked = matches!(last, Some('\u{17D2}' | '\u{1039}')) || right.word.contains('\u{103A}');
    !last.is_some_and(violates_kinsoku_end) && !next.is_some_and(violates_kinsoku_start) && !stacked
}

/// A phrase or a word: where it starts among the tokens, and its text.
struct Phrase {
    start: usize,
    text: String,
}

/// Grade the breaks of text without spaces between words.
pub(super) fn grade(toks: &mut [Tok], script: StyleScript, split_gap: f64) {
    if toks.is_empty() {
        return;
    }
    let spaces = toks.iter().skip(1).filter(|tok| tok.space_in_source).count();
    // An engine that spaces out every piece says nothing by it.
    let spaces_mean_something = spaces * 3 < toks.len();
    let inside = inside_phrases(toks, script, split_gap, spaces_mean_something);

    let mut phrases: Vec<Phrase> = Vec::new();
    for (index, tok) in toks.iter().enumerate() {
        if index == 0 || inside[index] == 0.0 {
            phrases.push(Phrase { start: index, text: String::new() });
        }
        if let Some(phrase) = phrases.last_mut() {
            phrase.text.push_str(&tok.word);
        }
    }

    let mut phrase = 0;
    toks[0].starts_unit = true;
    for index in 1..toks.len() {
        let starts_phrase = phrases.get(phrase + 1).is_some_and(|next| next.start == index);
        if starts_phrase {
            phrase += 1;
        }
        let (left, right) = (&toks[index - 1], &toks[index]);
        let apart = right.is_apart_from(left);
        let mark = plain_mark(&left.punc);
        let gap = right.start - left.end;
        let clause_space = right.space_in_source && spaces_mean_something && !starts_spaced(right) && !ends_spaced(left);

        let mut cost = match mark {
            Mark::Sentence => SENTENCE,
            Mark::Clause => CLAUSE,
            Mark::None if clause_space => CLAUSE,
            Mark::None => PLAIN,
        };
        let mut hold = 0.0;
        if mark == Mark::None {
            hold = inside[index];
            if starts_phrase && !clause_space {
                let (base, bond) = between_phrases(&phrases[phrase - 1].text, &phrases[phrase].text, script);
                cost = cost.min(base);
                hold = bond;
            }
            let counted = left.word.chars().last().is_some_and(char::is_numeric) && ends_spaced(left);
            let ordinal = starts_spaced(right) && right.word.starts_with(char::is_numeric) && left.word.ends_with(['第', '约', '約', '每']);
            if ordinal || (counted && !starts_spaced(right)) {
                hold = f64::max(hold, HOLDS_COUNTER);
            }
        }
        if gap >= split_gap * 0.5 {
            cost = cost.min(PAUSE);
        }
        cost += hold;
        // A word of another script, a mark that can't be here, or an opening mark on its own.
        let same_word = !right.space_in_source && left.punc.is_empty() && ends_spaced(left) && starts_spaced(right);
        let never = !is_kinsoku_break(toks, index) || same_word || left.word.is_empty();

        let tok = &mut toks[index];
        tok.break_before = if never { NEVER } else { cost };
        tok.tied = hold >= HOLDS_COUNTER && !apart;
        tok.starts_unit = apart || (!never && (starts_phrase || mark != Mark::None));
        toks[index - 1].ends_sentence = mark == Mark::Sentence;
    }
    if let Some(last) = toks.last_mut() {
        last.ends_sentence = plain_mark(&last.punc) == Mark::Sentence;
    }
}

/// For each token, what breaking before it adds for being inside a phrase: zero where one starts.
fn inside_phrases(toks: &[Tok], script: StyleScript, split_gap: f64, spaces_mean_something: bool) -> Vec<f64> {
    let mut inside = vec![0.0; toks.len()];
    let text = |toks: &[Tok]| toks.iter().map(|tok| tok.word.as_str()).collect::<String>();
    let text_model = match script {
        StyleScript::Japanese => Some(PhraseModel::Japanese),
        StyleScript::Chinese => Some(chinese_model(&text(toks)).unwrap_or(PhraseModel::SimplifiedChinese)),
        _ if text(toks).contains(|c| matches!(c, '\u{0E01}'..='\u{0E5B}')) => Some(PhraseModel::Thai),
        _ => None,
    };
    let mut start = 0;
    for end in 1..=toks.len() {
        let ends = end == toks.len()
            || toks[end].start - toks[end - 1].end >= split_gap
            || toks[end].is_apart_from(&toks[end - 1])
            || (toks[end].space_in_source && spaces_mean_something);
        if !ends {
            continue;
        }
        // Whisper can go from one Chinese standard to the other between sentences.
        let model = match script {
            StyleScript::Chinese => chinese_model(&text(&toks[start..end])).or(text_model),
            _ => text_model,
        };
        match model {
            Some(model) => {
                let mut chars: Vec<char> = Vec::new();
                let mut offsets = Vec::with_capacity(end - start);
                for tok in &toks[start..end] {
                    offsets.push(chars.len());
                    chars.extend(tok.word.chars().chain(tok.punc.chars()));
                }
                let scores = phrase_scores(model, &chars);
                for (index, offset) in (start..end).zip(offsets) {
                    let score = f64::from(scores.get(offset).copied().unwrap_or(1));
                    if index > start && score <= 0.0 {
                        inside[index] = INSIDE_PHRASE + INSIDE_PHRASE_RANGE * (-score / SURE_SCORE).min(1.0);
                    }
                }
            }
            None => {
                for index in start + 1..end {
                    // An engine's piece often ends inside a word, but its
                    // characters are surely no place to break.
                    inside[index] = INSIDE_PHRASE + if toks[index].word_start { 0.0 } else { INSIDE_PHRASE_RANGE };
                }
            }
        }
        start = end;
    }
    inside
}

/// The cost of a break between two phrases, and what it adds for separating
/// phrases that are read together.
fn between_phrases(left: &str, right: &str, script: StyleScript) -> (f64, f64) {
    if script == StyleScript::Japanese {
        return (PLAIN, between_japanese(left, right));
    }
    let language = if script == StyleScript::Chinese { Language::chinese() } else { Language::thai() };
    let (before, after) = (language.roles(left), language.roles(right));
    let base = if after.any(&[Role::Conjunction, Role::Relative]) {
        BEFORE_CONJUNCTION
    } else if after.has(Role::Preposition) {
        BEFORE_PREPOSITION
    } else {
        PLAIN
    };
    let mut bond: f64 = 0.0;
    if after.has(Role::Follower) {
        bond = 3.5;
    }
    if !after.has(Role::Conjunction) {
        if before.has(Role::Preposition) {
            bond = bond.max(4.0);
        }
        if before.any(&[Role::Conjunction, Role::Relative, Role::Negation, Role::Determiner]) {
            bond = bond.max(3.0);
        }
        if before.any(&[Role::Degree, Role::Auxiliary]) {
            bond = bond.max(2.0);
        }
    }
    (base, bond)
}

/// Japanese phrases already carry their particle, so a break between any two
/// reads well unless the first describes the second or the second only
/// completes the first. After the topic it reads best.
fn between_japanese(left: &str, right: &str) -> f64 {
    const POINTING: [&str; 13] = ["この", "その", "あの", "どの", "こんな", "そんな", "あんな", "どんな", "ある", "各", "約", "同じ", "いわゆる"];
    /// The second half of a particle: "に" + "ついて", "と" + "いう".
    const PARTICLES: [&str; 14] = [
        "ついて", "とって", "よって", "よる", "より", "おいて", "おける", "対し", "関し", "関する", "基づ", "わたって", "いう", "して",
    ];
    /// Verbs that complete one in the て form: "覚えて" + "おいてください".
    const AUXILIARIES: [&str; 24] = [
        "いる", "いた", "いて", "いな", "いま", "いら", "おい", "おく", "おき", "おか", "みる", "みて", "みた", "みま",
        "しま", "くだ", "くれ", "もら", "ほし", "あげ", "くる", "きた", "ある", "あり",
    ];
    const COMPLETING: [&str; 30] = [
        "こと", "もの", "ため", "とき", "時", "よう", "ところ", "わけ", "はず", "つもり", "ほう", "方", "まま", "あと", "後",
        "いる", "いた", "いて", "いない", "あった", "ない", "なる", "なった", "くる", "きた", "いく", "しまう", "しまった", "ください", "です",
    ];
    let starts = |words: &[&str]| words.iter().any(|word| right.starts_with(word));
    if POINTING.contains(&left)
        || (left.ends_with(['に', 'と']) && starts(&PARTICLES))
        || (left.ends_with(['て', 'で']) && starts(&AUXILIARIES))
    {
        3.0
    } else if starts(&COMPLETING) {
        2.0
    } else if left.ends_with(['の', 'な']) || (left.ends_with('い') && !right.starts_with(|c| matches!(c, '\u{3040}'..='\u{309F}'))) {
        1.5
    } else if left.ends_with('を') {
        1.0
    } else if left.ends_with('は') {
        -0.5
    } else {
        0.0
    }
}
