//! Where a line or a subtitle can end without breaking up the sense.
//!
//! Every place between two words gets a cost. It is lowest after a sentence,
//! low after a comma or a pause and before a conjunction or a preposition, and
//! high between words that are read together: an article and its noun, a first
//! name and a surname, a number and its unit. The splitter and the line layout
//! both add these costs up, so a line and a subtitle end in the same places.
//!
//! The order of preference is the one Netflix's timed text style guides give
//! for every language (https://partnerhelp.netflixstudios.com/hc/en-us/articles/217350977).

use super::Tok;
use super::languages::{Language, Role, Roles, lookup_key};

pub(super) const SENTENCE: f64 = 0.0;
pub(super) const CLAUSE: f64 = 1.0;
pub(super) const PAUSE: f64 = 1.5;
pub(super) const BEFORE_CONJUNCTION: f64 = 2.0;
/// Also before the words that open a predicate: "la luna | se compone".
pub(super) const BEFORE_PREPOSITION: f64 = 2.5;
/// "de", "of": what follows usually completes the noun before.
const BEFORE_OF: f64 = 2.8;
pub(super) const PLAIN: f64 = 3.0;
/// Between two words that both carry meaning, which are likelier to form one
/// phrase ("capital letter", "plaza central") than a word and the small word after it.
const WITHIN_PHRASE: f64 = 3.75;
/// Inside a word. Only used when there is no other way to break the text.
pub(super) const NEVER: f64 = 1_000.0;

/// Added to a break's cost when it separates words that are read together.
const HOLDS_NOUN: f64 = 5.0;
const HOLDS_NAME: f64 = 5.0;
const HOLDS_NUMBER: f64 = 4.0;
const HOLDS_FOLLOWER: f64 = 4.0;
/// From here up, a short silence between the two words is a hesitation
/// ("the... house") and not the end of anything.
const TIED: f64 = 3.0;

/// What the punctuation after a word means for the sentence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Mark {
    None,
    Clause,
    Sentence,
}

pub(super) fn ends_sentence_mark(c: char) -> bool {
    matches!(c,
        '.' | '!' | '?' | '…' | '‼' | '⁇' | '⁈' | '⁉'
        | '。' | '！' | '？' | '｡' | '．'
        | '؟' | '۔' | '।' | '॥' | '։' | '።' | '။' | '។' | '៕')
}

fn is_clause_mark(c: char) -> bool {
    matches!(c,
        ',' | ';' | ':' | '—' | '–' | '，' | '、' | '；' | '：' | '､'
        | '،' | '؛' | '·' | '၊' | '፣' | '፤')
}

/// Punctuation taken at face value, without looking at the words around it.
pub(super) fn plain_mark(punctuation: &str) -> Mark {
    if punctuation.chars().any(ends_sentence_mark) {
        Mark::Sentence
    } else if punctuation.chars().any(is_clause_mark) || punctuation.ends_with(" -") {
        Mark::Clause
    } else {
        Mark::None
    }
}

/// What matters about a word for the breaks on either side of it.
struct Word {
    /// Roles towards the next word and towards the previous one. They differ
    /// for elided words: "d'un" starts as a preposition and ends as an article.
    ends: Roles,
    starts: Roles,
    /// Starts with a capital, and isn't a function word at the start of a sentence.
    capital: bool,
    lowercase: bool,
    number: Option<Number>,
    roman: bool,
    /// A single letter, as in "J. Smith".
    letter: bool,
    /// Letters with periods between them, as in "U.S." and "a.m.".
    dotted: bool,
    /// Has letters or digits at all.
    text: bool,
    short: bool,
    korean: Option<Ending>,
}

/// What the ending of a Korean word says about the break after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ending {
    /// Closes a clause: "-지만", "-고".
    Clause,
    /// Marks the topic or the subject: "-는", "-가".
    Topic,
    /// Marks an object, a place or a means: "-을", "-에서". A noun without an
    /// ending goes with the next one ("한국 음식").
    Case,
    /// Describes the next noun: "-의", "-하는", "-적인".
    Modifier,
}

impl Ending {
    fn of(word: &str) -> Option<Self> {
        const CLAUSE: [&str; 20] = [
            "지만", "는데", "은데", "니까", "면서", "려고", "어서", "아서", "해서", "으면", "다면", "라면", "하면", "되면",
            "하고", "되고", "있고", "없고", "이고", "으며",
        ];
        const MODIFIER: [&str; 19] = [
            "의", "하는", "되는", "있는", "없는", "드는", "르는", "받는", "먹는", "주는", "보는", "오는", "다는", "라는", "한", "된", "할", "던", "인",
        ];
        let ends = |endings: &[&str]| endings.iter().any(|ending| word.len() > ending.len() && word.ends_with(ending));
        if ends(&CLAUSE) {
            Some(Self::Clause)
        } else if ends(&MODIFIER) || matches!(word, "하는" | "되는" | "있는" | "없는") {
            Some(Self::Modifier)
        } else if ends(&["은", "는", "이", "가"]) {
            Some(Self::Topic)
        } else if ends(&["을", "를", "에", "서", "로", "와", "과", "도", "만", "까지", "부터", "에게", "한테", "께"]) {
            Some(Self::Case)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Number {
    digits: usize,
    value: f64,
    /// Carries its unit already ("20%", "$5") or needs none ("10:30").
    complete: bool,
}

impl Number {
    fn parse(word: &str) -> Option<Self> {
        let core = word.trim_matches(|c: char| !c.is_alphanumeric());
        let first = core.chars().next()?;
        if !first.is_numeric() || core.chars().filter(|c| c.is_alphabetic()).count() > 3 {
            return None;
        }
        let digits: String = core.chars().filter_map(|c| c.to_digit(10)).filter_map(|d| char::from_digit(d, 10)).collect();
        let symbol = |c: char| matches!(c, '%' | '％' | '‰' | '°' | '$' | '€' | '£' | '¥' | '₩' | '₹' | '₽' | '₺' | '₴');
        Some(Self {
            digits: digits.len(),
            value: digits.parse().unwrap_or(f64::MAX),
            complete: word.contains(symbol) || core.contains(':'),
        })
    }

    fn could_be_a_year(self) -> bool {
        self.digits == 4 && (1000.0..=2100.0).contains(&self.value)
    }
}

/// "XIV", but not "DVD" or "CIVIL". A lone "I" is left to the caller.
fn is_roman(word: &str) -> bool {
    fn skip<'a>(text: &'a str, unit: &str, most: usize) -> &'a str {
        (0..most).fold(text, |text, _| text.strip_prefix(unit).unwrap_or(text))
    }
    if word.is_empty() || word.len() > 8 {
        return false;
    }
    let mut rest = skip(word, "M", 3);
    for (nine, five, four, one) in [("CM", "D", "CD", "C"), ("XC", "L", "XL", "X"), ("IX", "V", "IV", "I")] {
        rest = match rest.strip_prefix(nine).or_else(|| rest.strip_prefix(four)) {
            Some(after) => after,
            None => skip(skip(rest, five, 1), one, 3),
        };
    }
    rest.is_empty()
}

const FUNCTION_ROLES: [Role; 10] = [
    Role::Determiner, Role::Preposition, Role::Conjunction, Role::Relative, Role::Clitic,
    Role::Pronoun, Role::Auxiliary, Role::Negation, Role::Degree, Role::Object,
];

impl Word {
    fn of(tok: &Tok) -> Self {
        let core = tok.word.trim_matches(|c: char| !c.is_alphanumeric());
        let first = core.chars().next();
        let key = lookup_key(&tok.word);
        let roles = |word: &str| tok.language.map_or(Roles::default(), |language| language.roles(word));
        let whole = roles(&key);
        let (mut starts, mut ends) = (whole, whole);
        if whole.is_empty() {
            if let Some(index) = key.find('\'') {
                starts = roles(&key[..=index]);
            }
            if let Some(index) = key.rfind('\'') {
                ends = roles(&key[index..]);
                if ends.is_empty() {
                    ends = roles(&key[index + 1..]);
                }
            }
        }
        let letters = core.chars().count();
        Self {
            ends,
            starts,
            capital: first.is_some_and(char::is_uppercase),
            lowercase: first.is_some_and(char::is_lowercase),
            number: Number::parse(&tok.word),
            roman: is_roman(core),
            letter: letters == 1 && first.is_some_and(char::is_alphabetic),
            dotted: core.contains('.') && core.split('.').all(|part| (1..=3).contains(&part.chars().count()) && part.chars().all(char::is_alphabetic)),
            text: first.is_some(),
            short: letters <= 2 && first.is_some_and(char::is_lowercase),
            korean: if tok.language.is_some_and(|language| language.code == "ko") { Ending::of(core) } else { None },
        }
    }

    fn is_function_word(&self) -> bool {
        self.starts.any(&FUNCTION_ROLES)
    }

    fn is_content(&self) -> bool {
        self.text && self.starts.is_empty() && self.ends.is_empty() && self.number.is_none()
    }

    /// Could be part of a name, going by its capital.
    fn is_name(&self) -> bool {
        self.capital && !self.is_function_word()
    }
}

/// Small words inside names: "Ludwig van Beethoven", "Carlos de la Cruz".
fn is_name_particle(word: &str) -> bool {
    matches!(word,
        "de" | "del" | "della" | "di" | "da" | "do" | "dos" | "das" | "du" | "des" | "la" | "las" | "los" | "le"
        | "van" | "von" | "der" | "den" | "ten" | "zu" | "zur" | "af" | "av" | "bin" | "ibn" | "al" | "el" | "of" | "the")
}

/// "of" in the languages that have it: "de", "von", "della".
fn is_of(word: &str) -> bool {
    matches!(word,
        "of" | "de" | "del" | "do" | "da" | "dos" | "das" | "du" | "des" | "d'" | "di" | "della" | "dei" | "degli" | "delle" | "dell'"
        | "dello" | "von" | "vom" | "van" | "dels" | "al" | "ale" | "av" | "af")
}

/// Whether a word's punctuation ends the sentence. A period may only mark an
/// abbreviation, an initial or an ordinal, and a sentence that goes on in
/// lowercase hasn't ended.
fn mark_after(tok: &Tok, word: &Word, next_tok: &Tok, next: &Word, cased: bool) -> Mark {
    let mark = plain_mark(&tok.punc);
    if mark != Mark::Sentence {
        // The Greek question mark looks like a semicolon.
        let greek = tok.punc.contains(';') && tok.language.is_some_and(|language| language.code == "el");
        return if greek { Mark::Sentence } else { mark };
    }
    if tok.punc == "." {
        // "3." + "14", "example." + "com", "U." + "S."
        if !next_tok.leading_space && (next.number.is_some() || next.lowercase || next.letter) {
            return Mark::None;
        }
        // Sentences rarely start with a name or a noun right after an
        // abbreviation, but often with a function word: "in the U.S. The".
        let new_sentence = next.capital && next.is_function_word();
        let ordinal = word.number.is_some_and(|number| number.digits <= 3)
            && tok.language.is_some_and(|language| language.ordinal_period)
            && next.text;
        // "J. Smith", "z. B."
        let initial = word.letter && next.number.is_none() && (next.letter || (word.capital && next.is_name()));
        let title = word.ends.has(Role::Title) && next.capital;
        if (ordinal || initial || title || (word.dotted && next.text)) && !new_sentence {
            return Mark::None;
        }
        if word.ends.has(Role::Abbreviation) && (next.number.is_some() || next.lowercase) {
            return Mark::None;
        }
    }
    if cased && next.lowercase { Mark::Clause } else { Mark::Sentence }
}

/// How strongly two words with nothing between them belong together.
struct Bond {
    strength: f64,
    /// It comes from grammar rather than from a guess about names, so it holds
    /// across a hesitation.
    certain: bool,
}

struct Context<'a> {
    before: Option<&'a Word>,
    after: Option<(&'a Word, String)>,
    right_key: String,
    /// Punctuation comes right after the word that follows the right one.
    after_ends: bool,
    left_starts_sentence: bool,
    names: bool,
    capital_nouns: bool,
    known_language: bool,
}

impl Context<'_> {
    /// Whether a name ends between the two words, most likely before its verb.
    fn ends_name(&self, left: &Word, right: &Word) -> bool {
        self.names && !self.capital_nouns && !self.left_starts_sentence && left.is_name() && right.lowercase
    }
}

/// Tell prepositions from words that belong to the verb before them: "hid
/// behind a tree" from "lag behind by years", and German "mit dir" from "Komm mit."
fn settle_particles(words: &mut [Word], toks: &[Tok]) {
    for index in 0..words.len() {
        let roles = words[index].starts;
        if !roles.any(&[Role::Preposition, Role::Follower]) || words[index].ends != roles {
            continue;
        }
        let next = words.get(index + 1).filter(|_| toks[index].punc.is_empty());
        let governs = next.is_some_and(|next| match (roles.has(Role::Preposition), roles.has(Role::Follower)) {
            (true, true) => !next.starts.any(&[Role::Preposition, Role::Conjunction]),
            (true, false) => true,
            // "walked down the road"
            _ => toks[index].language.is_some_and(|language| language.code == "en") && next.starts.has(Role::Determiner),
        });
        let settled = if governs { roles.without(Role::Follower) } else { roles.without(Role::Preposition).with(Role::Follower) };
        (words[index].starts, words[index].ends) = (settled, settled);
    }
}

fn bond_between(left: &Word, right: &Word, context: &Context) -> Bond {
    let mut grammar: f64 = 0.0;
    let joins = right.starts.has(Role::Conjunction);
    let opens_phrase = joins || right.starts.has(Role::Preposition);

    if !joins {
        if left.ends.any(&[Role::Determiner, Role::Preposition]) {
            grammar = grammar.max(HOLDS_NOUN);
        }
        if left.ends.has(Role::Title) && right.capital {
            grammar = grammar.max(HOLDS_NAME);
        }
        if left.ends.has(Role::Abbreviation) && right.number.is_some() {
            grammar = grammar.max(HOLDS_NOUN);
        }
        if left.ends.has(Role::Clitic) {
            grammar = grammar.max(4.0);
        }
        if left.ends.has(Role::Conjunction) {
            grammar = grammar.max(3.5);
        }
        if left.ends.any(&[Role::Relative, Role::Negation, Role::Number]) {
            grammar = grammar.max(3.0);
        }
        // "just before", "more than"
        if left.ends.has(Role::Degree) {
            grammar = grammar.max(2.5);
        }
        if !opens_phrase {
            if left.ends.has(Role::Pronoun) {
                grammar = grammar.max(2.5);
            }
            if left.ends.has(Role::Auxiliary) {
                grammar = grammar.max(2.0);
            }
        }
        // Without a list for the language, short words are the likeliest articles and prepositions.
        if !context.known_language && left.short {
            grammar = grammar.max(2.5);
        }
    }
    if right.starts.has(Role::Follower) {
        grammar = grammar.max(HOLDS_FOLLOWER);
    }
    if left.korean == Some(Ending::Modifier) {
        grammar = grammar.max(2.0);
    }
    if right.starts.has(Role::Object) && left.text {
        grammar = grammar.max(2.0);
    }
    // "Men and women,": breaking the pair would leave one word on its own.
    if joins && context.after_ends {
        grammar = grammar.max(1.5);
    }
    // An adjective and its noun, where nouns take a capital.
    if context.capital_nouns && left.lowercase && left.is_content() && right.capital && right.is_content() {
        grammar = grammar.max(1.0);
    }
    if let Some(number) = left.number.filter(|_| !joins) {
        let year = number.could_be_a_year() && context.before.is_some_and(|word| word.ends.has(Role::Preposition));
        grammar = grammar.max(match () {
            _ if number.complete && !right.starts.has(Role::Number) => 0.0,
            _ if year => 1.5,
            _ => HOLDS_NUMBER,
        });
    }

    let mut guess: f64 = 0.0;
    if right.number.is_some() && left.text && left.number.is_none() {
        // "Apollo 13" and "chapter 3".
        guess = guess.max(if left.is_name() && !context.left_starts_sentence { HOLDS_NUMBER } else { 1.5 });
    }
    if right.roman && left.text && (left.is_name() || context.right_key.len() > 1) && context.right_key != "i" {
        guess = guess.max(HOLDS_NAME);
    }
    if context.names && left.is_name() {
        if right.is_name() {
            guess = guess.max(match () {
                _ if context.left_starts_sentence => 2.5,
                _ if context.capital_nouns => 3.0,
                _ => HOLDS_NAME,
            });
        } else if let Some((after, after_key)) = &context.after
            && !context.left_starts_sentence
            && is_name_particle(&context.right_key)
            && (after.is_name() || is_name_particle(after_key))
        {
            guess = guess.max(2.5);
        }
    }
    Bond { strength: grammar.max(guess), certain: grammar >= guess }
}

/// Grade the breaks of text that puts spaces between words.
pub(super) fn grade(toks: &mut [Tok], split_gap: f64) {
    let mut words: Vec<Word> = toks.iter().map(Word::of).collect();
    settle_particles(&mut words, toks);
    let cased = words.iter().any(|word| word.capital);
    // Where even the ordinary words have a capital (a title, a transcript in
    // capitals) it says nothing about names.
    let content = || words.iter().filter(|word| (word.capital || word.lowercase) && !word.is_function_word());
    let names = content().filter(|word| word.lowercase).count() * 10 >= content().count();

    let mut starts_sentence = true;
    for index in 0..toks.len() {
        if index == 0 {
            toks[0].starts_unit = true;
            continue;
        }
        let (left, right) = (&words[index - 1], &words[index]);
        let (left_tok, right_tok) = (&toks[index - 1], &toks[index]);
        let apart = right_tok.is_apart_from(left_tok);
        let mark = mark_after(left_tok, left, right_tok, right, cased);
        let gap = right_tok.start - left_tok.end;

        let context = Context {
            before: index.checked_sub(2).map(|before| &words[before]),
            after: words.get(index + 1).map(|after| (after, lookup_key(&toks[index + 1].word))),
            right_key: lookup_key(&right_tok.word),
            after_ends: toks.get(index + 1).is_some_and(|after| !after.punc.is_empty()),
            left_starts_sentence: starts_sentence,
            names: names && gap < split_gap,
            capital_nouns: left_tok.language.is_some_and(|language| language.capital_nouns),
            known_language: left_tok.language.is_some(),
        };

        let mut cost = match mark {
            Mark::Sentence => SENTENCE,
            Mark::Clause => CLAUSE,
            Mark::None => base_cost(left_tok, right_tok, left, right, &context),
        };
        if gap >= split_gap * 0.5 {
            cost = cost.min(PAUSE);
        }
        let mut tied = false;
        // An abbreviation's period and an opening mark don't separate anything.
        let nothing_between = mark == Mark::None && (left_tok.punc.is_empty() || left_tok.punc == ".");
        if nothing_between {
            let bond = bond_between(left, right, &context);
            cost += bond.strength;
            tied = bond.certain && bond.strength >= TIED;
        }

        // A piece with no space before it continues the word, unless that word
        // ended a sentence and the space simply got lost.
        let glued = !apart && !right_tok.segment_break && !right_tok.leading_space && mark != Mark::Sentence;
        // Punctuation that couldn't join the word before it opens this one.
        let opening = left_tok.word.is_empty();
        if glued || opening {
            cost = NEVER;
        }

        toks[index - 1].ends_sentence = mark == Mark::Sentence;
        let tok = &mut toks[index];
        tok.break_before = cost;
        tok.tied = tied && !apart;
        tok.starts_unit = !glued;
        starts_sentence = mark == Mark::Sentence || apart || gap >= split_gap || (opening && starts_sentence);
    }
    if let Some(last) = toks.last_mut() {
        last.ends_sentence = plain_mark(&last.punc) == Mark::Sentence;
    }
}

/// The cost of a break with no punctuation or pause to justify it.
fn base_cost(left_tok: &Tok, right_tok: &Tok, left: &Word, right: &Word, context: &Context) -> f64 {
    let opens_bracket = right_tok.word.starts_with(['(', '[', '{', '«', '“', '„', '"', '¿', '¡']);
    let dash = |tok: &Tok| matches!(tok.word.as_str(), "-" | "–" | "—");
    if dash(right_tok) {
        CLAUSE
    } else if dash(left_tok) {
        // A dash opens what follows: a line of dialogue or an aside.
        PLAIN + HOLDS_NOUN
    } else if opens_bracket || right.starts.any(&[Role::Conjunction, Role::Relative]) || left.korean == Some(Ending::Clause) {
        BEFORE_CONJUNCTION
    } else if is_of(&context.right_key) && left_tok.punc.is_empty() {
        BEFORE_OF
    } else if right.starts.any(&[Role::Preposition, Role::Pronoun])
        || (left.is_content() && right.starts.any(&[Role::Clitic, Role::Negation, Role::Auxiliary]))
        || left.korean == Some(Ending::Topic)
        || !left_tok.punc.is_empty()
    {
        BEFORE_PREPOSITION
    } else if context.known_language
        && left.is_content()
        && right.is_content()
        && left.korean != Some(Ending::Case)
        && !context.ends_name(left, right)
    {
        WITHIN_PHRASE
    } else {
        PLAIN
    }
}

/// The language of a text, for its function words.
pub(super) fn language_of(text: &str, stated: &str) -> Option<&'static Language> {
    Language::of_text(text, stated)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Grades a text whose words are 0.05 s apart, and shows the breaks: `|`
    /// where one is welcome (cheaper than between any two words), `_` where
    /// words belong together, a space where it is neither.
    fn graded(language: &str, text: &str) -> String {
        let mut toks = tokens(language, text);
        grade(&mut toks, 0.5);
        let mut out = String::new();
        for (index, tok) in toks.iter().enumerate() {
            if index > 0 {
                out.push(match tok.break_before {
                    cost if cost < PLAIN => '|',
                    cost if cost > PLAIN + 1.0 => '_',
                    _ => ' ',
                });
            }
            out += &tok.word;
            out += &tok.punc;
        }
        out
    }

    fn tokens(language: &str, text: &str) -> Vec<Tok> {
        let named = Language::named(language);
        text.split_whitespace()
            .enumerate()
            .map(|(index, word)| {
                let (word, punc) = super::super::split_trailing_punct(word);
                Tok {
                    word: word.to_string(),
                    punc: punc.to_string(),
                    start: index as f64 * 0.4,
                    end: index as f64 * 0.4 + 0.35,
                    leading_space: index > 0,
                    language: named,
                    ..Tok::default()
                }
            })
            .collect()
    }

    fn check(language: &str, expected: &str) {
        let text = expected.replace(['|', '_'], " ");
        assert_eq!(graded(language, &text), expected);
    }

    #[test]
    fn articles_and_prepositions_stay_with_their_noun() {
        check("es", "Fuimos|a_la_casa|de_mi_abuela|y_comimos|con_el_perro.");
        check("en", "We_went|to_the_house|of_my_grandmother|and_ate|with_the_dog.");
        check("pt", "Fomos|à_casa|da_minha_avó|e_comemos|com_o_cachorro.");
        check("fr", "Nous_sommes_allés|à_la_maison|de_ma_grand-mère|et_nous_avons_mangé|avec_le_chien.");
        check("de", "Wir_gingen|zum_Haus meiner_Oma|und_aßen|mit_dem_Hund.");
        check("it", "Siamo_andati|a_casa|della_nonna|e_abbiamo_mangiato|con_il_cane.");
    }

    #[test]
    fn clauses_break_before_the_word_that_opens_them() {
        check("es", "El_hombre|que_vino ayer|porque_llovía|no_dijo nada.");
        check("en", "The_man|who_came yesterday|because_it rained said nothing.");
        check("fr", "L'homme|qui_est_venu|parce_que_tu_dormais.");
    }

    #[test]
    fn elided_words_have_a_role_at_each_end() {
        check("fr", "Il_parle|d'un_livre|qu'il_aime.");
        check("it", "Parla|dell'opera|d'un_autore.");
        check("en", "It's_late|and_John's_car isn't_here.");
    }

    #[test]
    fn names_stay_together() {
        check("es", "Ayer llegó Gabriel_García_Márquez|a_Bogotá.");
        check("en", "We_saw President_Barack_Obama meet Angela_Merkel.");
        check("fr", "On_a_vu Victor_Hugo rencontrer Mme_Dubois.");
        check("es", "Vimos|al_Dr._Juan_Pérez|y_a_doña_Marta.");
        // Titles and capitals that say nothing about names.
        check("en", "Every_Word Here|Has_Capitals Today");
    }

    #[test]
    fn particles_belong_to_names() {
        let mut toks = tokens("es", "Hoy vino Carlos de la Cruz temprano.");
        grade(&mut toks, 0.5);
        assert!(toks[3].break_before > PLAIN, "Carlos | de: {}", toks[3].break_before);
        // The same particle after a common noun is an ordinary preposition.
        let mut toks = tokens("es", "Hoy vino gente de la costa temprano.");
        grade(&mut toks, 0.5);
        assert_eq!(toks[3].break_before, BEFORE_OF);
    }

    #[test]
    fn numbers_stay_with_what_they_count() {
        check("es", "Tiene_20_años|y_pesa_70_kilos.");
        check("en", "It costs_1500_dollars|or_two_million_euros.");
        check("de", "Am_3._Oktober sind_40_Leute gekommen.");
        // Years and complete amounts can end a line.
        check("es", "En_1990_cayó el_muro");
        check("es", "Subió_20% ayer");
    }

    #[test]
    fn periods_that_end_nothing() {
        let ends = |language: &str, text: &str| -> Vec<String> {
            let mut toks = tokens(language, text);
            grade(&mut toks, 0.5);
            toks.iter().filter(|tok| tok.ends_sentence).map(|tok| format!("{}{}", tok.word, tok.punc)).collect()
        };
        assert_eq!(ends("en", "Dr. Smith met J. K. Rowling at 5 p.m. in the U.S. The end."), ["U.S.", "end."]);
        assert_eq!(ends("es", "Vea la pág. 5 del Sr. Ruiz. Es el núm. 3. No."), ["Ruiz.", "3.", "No."]);
        assert_eq!(ends("de", "Der 3. Oktober war 1990. Danach kam z. B. der Rest."), ["1990.", "Rest."]);
        assert_eq!(ends("en", "Well... maybe not. Vitamin C. We left."), ["not.", "C.", "left."]);
        // The dictionary doesn't matter when the script has no capitals.
        assert_eq!(ends("ar", "مرحبا. كيف حالك؟ جيد."), ["مرحبا.", "حالك؟", "جيد."]);
        assert_eq!(ends("hi", "यह अच्छा है। धन्यवाद।"), ["है।", "धन्यवाद।"]);
    }

    #[test]
    fn languages_with_postpositions_keep_them_with_the_noun() {
        check("hi", "राम_ने मोहन_को किताब दी|और_रोटी खाई।");
        check("tr", "Bunu senin_için yaptım.");
        check("ko", "그는|할_수_있습니다.");
        check("ko", "정부는|경제 위기를 막기_위해 새로운_정책을 발표했지만|효과는_없습니다.");
    }

    #[test]
    fn unknown_languages_still_get_names_numbers_and_short_words() {
        check("sw", "Nilikwenda na_rafiki yangu Juma_Hassan saa_5_asubuhi.");
    }

    #[test]
    fn roman_numerals() {
        for yes in ["I", "II", "IV", "IX", "XIV", "XX", "XLII", "MCMXC"] {
            assert!(is_roman(yes), "{yes}");
        }
        for no in ["", "DVD", "CIVIL", "IIII", "VX", "ABC", "iv"] {
            assert!(!is_roman(no), "{no}");
        }
        check("es", "El_rey Luis_XIV murió|en_el_siglo_XVIII.");
    }

    #[test]
    fn hesitations_are_told_from_endings() {
        let mut toks = tokens("es", "Vimos la casa grande");
        for tok in &mut toks[2..] {
            tok.start += 0.7;
            tok.end += 0.7;
        }
        grade(&mut toks, 0.5);
        assert!(toks[2].tied, "the article waits for its noun");
        assert!(!toks[3].tied);
    }
}
