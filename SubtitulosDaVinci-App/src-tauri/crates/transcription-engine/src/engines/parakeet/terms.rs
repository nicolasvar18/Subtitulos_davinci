//! Key terms, such as names, written where they were misheard.
//!
//! A beam search with a boost for them (NeMo's GPU-PB) is not good enough to be the
//! transcription: with other voices in the background it skips whole sentences, and with
//! enough boost to find a name it also finds names nobody said. So it is only a witness.
//! A term takes the place of words the normal decoder heard when it sounds like them and
//! the search heard it as well. Without the search it has to sound the same: many names
//! are one letter away from a common word.

use unicode_normalization::UnicodeNormalization;

use super::model::{is_spoken, word_groups, Token};

/// Part of the sounds that has to be the same where the search heard the term.
const ALIKE: f64 = 0.65;
/// The same in terms of few sounds, and without the search in those of several words,
/// which no other words are close to by chance.
const VERY_ALIKE: f64 = 0.8;
const FEW_SOUNDS: usize = 5;
/// How far apart both decoders may place a word.
const SAME_TIME_SECS: f32 = 0.16;
/// Words more than the term has that it may have been heard as.
const EXTRA_WORDS: usize = 2;

/// A word of the normal decoder.
struct Heard<'a> {
    tokens: &'a [Token],
    text: String,
    start: f32,
    end: f32,
}

/// The words `from..to` and the term that may take their place.
struct Swap<'a> {
    term: &'a str,
    from: usize,
    to: usize,
    /// How many more of its sounds were heard than not.
    worth: f64,
    /// Whether it is alike enough without asking the search.
    sure: bool,
    /// What was around the name and stays: quotes, punctuation, the `l'` of `l'Italia`.
    before: String,
    after: String,
}

/// `heard` with the terms that were misheard. The times stay as they were, and so does
/// every other word. `search` listens again for the terms, only when that decides
/// something.
pub fn apply<E>(
    heard: Vec<Token>,
    terms: &[String],
    search: impl FnOnce() -> Result<Vec<Token>, E>,
) -> Result<Vec<Token>, E> {
    let words = words_of(&heard);
    let mut swaps: Vec<Swap> = terms.iter().flat_map(|term| look_for(term, &words)).collect();
    // Of two terms for the same words, the one that explains more of them.
    swaps.sort_by(|a, b| b.worth.total_cmp(&a.worth));
    let mut found = None;
    let mut chosen: Vec<Swap> = Vec::new();
    let mut search = Some(search);
    for swap in swaps {
        if chosen.iter().any(|c| swap.from < c.to && c.from < swap.to) {
            continue;
        }
        if !swap.sure {
            if let Some(search) = search.take() {
                found = Some(search()?);
            }
            if !found.as_deref().is_some_and(|found| was_found(&swap, &words, &words_of(found))) {
                continue;
            }
        }
        chosen.push(swap);
    }
    chosen.sort_by_key(|swap| swap.from);

    let (mut out, mut next) = (Vec::with_capacity(heard.len()), 0);
    for swap in &chosen {
        out.extend(words[next..swap.from].iter().flat_map(|w| w.tokens.iter().cloned()));
        out.extend(written(swap, &words[swap.from..swap.to]));
        next = swap.to;
    }
    out.extend(words[next..].iter().flat_map(|w| w.tokens.iter().cloned()));
    Ok(out)
}

/// Where `term` sounds like what was heard.
fn look_for<'a>(term: &'a str, words: &[Heard]) -> Vec<Swap<'a>> {
    let (wanted, count) = (sound(term), term.split_whitespace().count());
    let few = wanted.chars().count() <= FEW_SOUNDS;
    let mut out = Vec::new();
    if wanted.is_empty() {
        return out;
    }
    for from in 0..words.len() {
        for to in from + 1..=(from + count + EXTRA_WORDS).min(words.len()) {
            let text: String = words[from..to].iter().map(|w| w.text.as_str()).collect();
            let best = parts(text.trim_start())
                .into_iter()
                .map(|(before, name, after)| (alike(&wanted, &sound(name)), before, name, after))
                .max_by(|a, b| a.0.total_cmp(&b.0));
            let Some((alike, before, name, after)) = best else { continue };
            if alike < if few { VERY_ALIKE } else { ALIKE } {
                continue;
            }
            out.push(Swap {
                term,
                from,
                to,
                worth: (2.0 * alike - 1.0) * wanted.chars().count() as f64,
                sure: name == term || (!few && alike >= if count > 1 { VERY_ALIKE } else { 1.0 }),
                before: before.to_string(),
                after: after.to_string(),
            });
        }
    }
    out
}

/// Whether the search heard the term at that moment.
fn was_found(swap: &Swap, words: &[Heard], found: &[Heard]) -> bool {
    let (start, end) = (words[swap.from].start - SAME_TIME_SECS, words[swap.to - 1].end + SAME_TIME_SECS);
    let term = letters(swap.term);
    found.windows(swap.term.split_whitespace().count()).any(|run| {
        run[0].start < end
            && run[run.len() - 1].end > start
            && letters(&run.iter().map(|w| w.text.as_str()).collect::<String>()).contains(&term)
    })
}

/// The ways to tell a name from what is around it: whole, without what an apostrophe
/// joins before it (`l'Italia`) and without what one joins after it (`Ana's`).
fn parts(text: &str) -> Vec<(&str, &str, &str)> {
    let is_mark = |c: char| !c.is_alphanumeric();
    let start = text.len() - text.trim_start_matches(is_mark).len();
    let end = text.trim_end_matches(is_mark).len();
    if start >= end {
        return Vec::new();
    }
    let cut = |a: usize, b: usize| (&text[..a], &text[a..b], &text[b..]);
    let mut out = vec![cut(start, end)];
    let name = &text[start..end];
    let first_word = name.find(' ').unwrap_or(name.len());
    if let Some((at, mark)) = name[..first_word].char_indices().find(|(_, c)| matches!(c, '\'' | '’')) {
        out.push(cut(start + at + mark.len_utf8(), end));
    }
    let last_word = name.rfind(' ').map_or(0, |at| at + 1);
    if let Some((at, _)) = name[last_word..].char_indices().rfind(|(_, c)| matches!(c, '\'' | '’')) {
        out.push(cut(start, start + last_word + at));
    }
    out
}

/// The term as the person wrote it, in the time and with the confidence of the words
/// that were there. At least one half: it sounds like something the person expects to
/// hear, so it is no guess, and what looks like a guess is not written.
fn written(swap: &Swap, run: &[Heard]) -> Vec<Token> {
    let spoken: Vec<f64> = run.iter().flat_map(|w| w.tokens).filter(|t| is_spoken(t)).map(|t| t.logp).collect();
    let logp = (spoken.iter().sum::<f64>() / spoken.len().max(1) as f64).max(0.5f64.ln());
    let (start, end) = (run[0].start, run[run.len() - 1].end);
    let names: Vec<&str> = swap.term.split_whitespace().collect();
    let total: usize = names.iter().map(|n| n.chars().count()).sum();
    let mut done = 0;
    names
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let share = |letters: usize| start + (end - start) * letters as f32 / total.max(1) as f32;
            let before = done;
            done += name.chars().count();
            let (t_start, t_end) =
                if names.len() == run.len() { (run[i].start, run[i].end) } else { (share(before), share(done)) };
            let text = format!(
                " {}{name}{}",
                if i == 0 { &swap.before } else { "" },
                if i + 1 == names.len() { &swap.after } else { "" }
            );
            Token { text, t_start, t_end, logp }
        })
        .collect()
}

fn words_of(tokens: &[Token]) -> Vec<Heard<'_>> {
    word_groups(tokens)
        .into_iter()
        .map(|tokens| Heard {
            tokens,
            text: tokens.iter().map(|t| t.text.replace('\u{2581}', " ")).collect(),
            start: tokens[0].t_start,
            end: tokens.iter().rfind(|t| is_spoken(t)).or(tokens.last()).map_or(0.0, |t| t.t_end),
        })
        .collect()
}

fn letters(text: &str) -> String {
    text.nfd().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// A text as it sounds, more or less: the same name is written in many ways.
fn sound(text: &str) -> String {
    let mut out = String::new();
    for c in letters(text).chars() {
        let c = match c {
            'h' => continue,
            'c' | 'q' => 'k',
            'z' => 's',
            'y' | 'j' => 'i',
            'w' => 'u',
            'v' => 'b',
            c => c,
        };
        if !out.ends_with(c) {
            out.push(c);
        }
    }
    out
}

/// 1 when two texts are the same, 0 when they have nothing in common.
fn alike(a: &str, b: &str) -> f64 {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut before = std::mem::replace(&mut row[0], i + 1);
        for (j, y) in b.iter().enumerate() {
            let change = before + usize::from(x != y);
            before = row[j + 1];
            row[j + 1] = change.min(row[j] + 1).min(before + 1);
        }
    }
    1.0 - row[b.len()] as f64 / a.len().max(b.len()).max(1) as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Words of 0.4 s, one every half second, heard with the same confidence.
    fn heard(text: &str) -> Vec<Token> {
        text.split(' ')
            .enumerate()
            .map(|(i, word)| Token {
                text: format!(" {word}"),
                t_start: i as f32 * 0.5,
                t_end: i as f32 * 0.5 + 0.4,
                logp: -0.5,
            })
            .collect()
    }

    fn write(text: &str, terms: &[&str], found: Option<&str>) -> Vec<Token> {
        let terms: Vec<String> = terms.iter().map(|t| t.to_string()).collect();
        apply(heard(text), &terms, || found.map(heard).ok_or("nothing had to be searched")).unwrap()
    }

    fn text(tokens: &[Token]) -> String {
        tokens.iter().map(|t| t.text.as_str()).collect::<String>().trim().to_string()
    }

    #[test]
    fn a_name_that_was_heard_well_enough_is_written_as_the_person_writes_it() {
        assert_eq!(text(&write("Lo dijo Laka Singh ayer", &["Lakkha Singh"], None)), "Lo dijo Lakkha Singh ayer");
        assert_eq!(text(&write("abre da vinci risolv", &["DaVinci Resolve"], None)), "abre DaVinci Resolve");
        assert_eq!(text(&write("el señor Velasquez", &["Velásquez"], None)), "el señor Velásquez");
    }

    #[test]
    fn a_name_that_was_misheard_needs_the_search_to_have_heard_it() {
        let said = "vimos chapangok en el puerto";
        assert_eq!(text(&write("en Scooter hay", &["Scotturb"], Some("en Scotturb hay"))), "en Scotturb hay");
        assert_eq!(text(&write("en Scooter hay", &["Scotturb"], Some("en scooter hay"))), "en Scooter hay");
        // Heard, but at another moment.
        assert_eq!(text(&write("en Scooter hay", &["Scotturb"], Some("en scooter hay un Scotturb"))), "en Scooter hay");
        assert_eq!(text(&write(said, &["Chhappan Bhog"], Some("vimos Chhappan Bhog el puerto"))), "vimos Chhappan Bhog en el puerto");
    }

    #[test]
    fn a_name_is_not_written_where_something_else_was_said() {
        // The search answers with the term anywhere when it is asked loudly.
        assert_eq!(text(&write("en Caroline du Nord", &["Cabo da Roca"], None)), "en Caroline du Nord");
        // "al" sounds like "Hall" without its silent letter: too short to be sure.
        assert_eq!(text(&write("voy al mar", &["Hall"], Some("voy al mar"))), "voy al mar");
        assert_eq!(text(&write("a la marina", &["Martina"], Some("a la marina"))), "a la marina");
    }

    #[test]
    fn what_is_around_a_name_stays() {
        let found = Some("en l'Australie d'Aristote");
        assert_eq!(text(&write("en l'Australi, d'Aristot", &["Australie", "Aristote"], found)), "en l'Australie, d'Aristote");
        assert_eq!(text(&write("¿«Michael Backman», dices?", &["Michele Bachmann"], None)), "¿«Michele Bachmann», dices?");
        assert_eq!(text(&write("it was Benet's", &["Bennett"], Some("it was Bennett's"))), "it was Bennett's");
    }

    #[test]
    fn the_longest_term_wins() {
        let terms = ["Crocodile", "Crocodile River"];
        assert_eq!(text(&write("o Crocodile Hiver é", &terms, None)), "o Crocodile River é");
        assert_eq!(text(&write("o Crocodile é", &terms, None)), "o Crocodile é");
        // But not at the cost of one that was heard right.
        assert_eq!(text(&write("Artico o", &["Antartico", "Artico"], Some("Antartico o"))), "Artico o");
    }

    #[test]
    fn the_times_and_the_confidence_stay() {
        let out = write("dice Jimmy Siminof hoy", &["Jamie Siminoff"], None);
        assert_eq!(out.len(), 4);
        assert_eq!((out[1].t_start, out[1].t_end, out[1].logp), (0.5, 0.9, -0.5));
        assert_eq!((out[2].t_start, out[2].t_end), (1.0, 1.4));
        // Two words where one was heard share its time.
        let out = write("un davincirisolv", &["DaVinci Resolve"], None);
        assert_eq!(text(&out), "un DaVinci Resolve");
        assert_eq!((out[1].t_start, out[1].t_end), (0.5, 0.7));
        assert_eq!((out[2].t_start, out[2].t_end), (0.7, 0.9));
    }

    #[test]
    fn a_term_is_not_a_guess() {
        let unsure = |text: &str| -> Vec<Token> { heard(text).into_iter().map(|t| Token { logp: -3.0, ..t }).collect() };
        for name in ["goti", "GOTY"] {
            let out = apply(unsure(&format!("gana el {name}")), &["GOTY".to_string()], || Ok::<_, &str>(unsure("gana el GOTY"))).unwrap();
            assert_eq!(text(&out), "gana el GOTY");
            assert_eq!((out[1].logp, out[2].logp), (-3.0, 0.5f64.ln()));
        }
    }

    #[test]
    fn nothing_changes_without_words_or_names() {
        assert!(write("", &["Ana"], None).iter().all(|t| t.text.trim().is_empty()));
        assert_eq!(text(&write("hola a todos", &["¿?", " "], None)), "hola a todos");
        assert_eq!(write("hola, Ana.", &["Ana"], None), heard("hola, Ana."));
    }
}
