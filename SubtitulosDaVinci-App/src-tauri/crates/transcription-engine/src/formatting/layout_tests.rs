//! What the subtitles look like as a whole: where they end, how long they
//! stay, and that they say exactly what was said.

use super::*;

/// Speech at an even pace: a word every 0.3 s, or a character every 0.12 s in
/// scripts without spaces, cut into pieces of three as engines do.
fn speech(text: &str) -> Segment {
    speech_from(text, 0.0)
}

fn speech_from(text: &str, start: f64) -> Segment {
    let mut words = Vec::new();
    let mut at = start;
    for word in text.split(' ') {
        let graphemes: Vec<&str> = word.graphemes(true).collect();
        let unspaced = word.contains(unspaced::is_unspaced);
        let (piece, duration) = if unspaced { (3, 0.12) } else { (graphemes.len().max(1), 0.3 / graphemes.len().max(1) as f64) };
        for (index, piece) in graphemes.chunks(piece).enumerate() {
            let end = at + duration * piece.len() as f64;
            let space = if index == 0 { " " } else { "" };
            words.push(WordTimestamp { text: format!("{space}{}", piece.concat()), start: at, end, probability: None });
            at = end;
        }
    }
    Segment { start, end: at, text: text.to_string(), words: Some(words), speaker_id: None, asr: None }
}

fn recognized(mut segment: Segment, engine: &str, language: &str) -> Segment {
    segment.asr = Some(SegmentAsr {
        engine: engine.into(),
        language: language.into(),
        reason: "supported".into(),
        ..SegmentAsr::default()
    });
    segment
}

fn styled(language: &str, style: FormatStyle) -> PostProcessConfig {
    let mut cfg = PostProcessConfig::for_language(language);
    cfg.apply_style(style, style_script(language, "")).unwrap();
    cfg
}

fn texts(cues: &[Segment]) -> Vec<&str> {
    cues.iter().map(|cue| cue.text.as_str()).collect()
}

// --- Nothing said is lost or changed ---

/// A small generator, so a failure can be run again from its seed.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, limit: usize) -> usize {
        (self.next() % limit as u64) as usize
    }

    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }

    fn between(&mut self, low: f64, high: f64) -> f64 {
        low + (high - low) * self.below(1_000) as f64 / 999.0
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }
}

/// Words by language: the tag, whether spaces separate them, and the words.
const VOCABULARY: [(&str, bool, &str); 11] = [
    ("es", true, "la casa de mi abuela Gabriel García Márquez y que no vino 20 años por eso 3.5 ¿qué hacía"),
    ("en", true, "the old house of John Smith and it's a well-known U.S. place with 100% more people than I'd say"),
    ("fr", true, "l'homme qui n'est pas venu avec Mme Dubois jusqu'à la gare XIV où il pleut"),
    ("de", true, "der Mann mit dem Hund und die Donaudampfschifffahrtsgesellschaft am 3. Oktober nicht"),
    ("ru", true, "мы поехали в старый дом на берегу реки и не нашли Ивана Петрова"),
    ("ar", true, "ذهبنا إلى البيت القديم مع محمد علي و لم نجد YouTube في 2024"),
    ("hi", true, "हम पुराने घर में गए और राम ने किताब दी नहीं 20 साल"),
    ("ko", true, "우리는 오래된 집에 가서 한국 음식을 만드는 방법을 배웠습니다 20 명"),
    ("ja", false, "私たちは 古い 家に 行って YouTube の 動画を 2024 年に 見ました きゃっと データ"),
    ("zh", false, "我们 去了 老房子 使用 ChatGPT 提高 工作 效率 2024 年 第3 个"),
    ("th", false, "เราไป บ้านเก่า และ ดู YouTube ทุกวัน 2024 อร่อยมาก"),
];

struct Case {
    segments: Vec<Segment>,
    cfg: PostProcessConfig,
    /// The words as they should be read, in order.
    said: Vec<String>,
    spaced: bool,
    /// Whether the engine put spaces where the script has none.
    stray_spaces: bool,
    about: String,
}

fn random_case(seed: u64) -> Case {
    let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let &(language, spaced, words) = random.pick(&VOCABULARY);
    let vocabulary: Vec<&str> = words.split(' ').collect();
    // How the engine marks its words.
    let spaces_first_words = random.chance(50);
    let stray_spaces = !spaced && random.chance(50);
    let labelled = random.chance(50);
    let mut at = random.between(0.0, 3.0);
    let mut said = Vec::new();
    let mut segments = Vec::new();
    for _ in 0..1 + random.below(6) {
        let speaker = random.chance(30).then(|| random.below(2).to_string());
        let start = at;
        let mut words: Vec<WordTimestamp> = Vec::new();
        let mut text = String::new();
        for index in 0..1 + random.below(25) {
            let word = *random.pick(&vocabulary);
            let mark = if random.chance(25) { *random.pick(&[".", ",", "?", "...", "!", ";", ":"]) } else { "" };
            let separated = spaced || (stray_spaces && random.chance(40));
            let space = if separated && (index > 0 || spaces_first_words) { " " } else { "" };
            let duration = if random.chance(3) { 0.0 } else { random.between(0.05, 0.6) };
            // A long word may come in pieces, and a mark on its own.
            let graphemes: Vec<&str> = word.graphemes(true).collect();
            let cut = if word.chars().all(char::is_alphabetic) && graphemes.len() > 3 && random.chance(30) { 2 } else { graphemes.len() };
            let mut pieces: Vec<String> = [graphemes[..cut].concat(), graphemes[cut..].concat()].into_iter().filter(|piece| !piece.is_empty()).collect();
            if !mark.is_empty() && random.chance(30) {
                pieces.push(mark.to_string());
            } else {
                pieces.last_mut().unwrap().push_str(mark);
            }
            for (part, piece) in pieces.iter().enumerate() {
                let space = if part == 0 { space } else { "" };
                let share = duration / pieces.len() as f64;
                let probability = random.chance(80).then(|| random.between(0.0, 1.0) as f32);
                words.push(WordTimestamp { text: format!("{space}{piece}"), start: at, end: at + share, probability });
                at += share;
            }
            if !text.is_empty() && (spaced || !space.is_empty()) {
                text.push(' ');
            }
            text.push_str(word);
            text.push_str(mark);
            said.push(format!("{word}{mark}"));
            at += if random.chance(10) { random.between(0.2, 2.5) } else { random.between(0.0, 0.08) };
        }
        let end = at;
        at += random.between(0.0, 1.5);
        // Some engines give no word times.
        let words = (!random.chance(8)).then_some(words);
        let segment = Segment { start, end, text, words, speaker_id: speaker, asr: None };
        segments.push(if labelled { recognized(segment, "parakeet", language) } else { segment });
    }

    let mut cfg = PostProcessConfig::for_language(language);
    let script = style_script(language, "");
    match random.below(4) {
        0 => cfg.apply_density(*random.pick(&[TextDensity::Less, TextDensity::Standard, TextDensity::More, TextDensity::Single])),
        1 => {
            cfg.max_lines = 1 + random.below(3);
            let words = random.chance(40).then(|| 1 + random.below(6));
            cfg.apply_custom_limit(Some(1 + random.below(60)), words);
        }
        _ => cfg.apply_style(*random.pick(&FormatStyle::ALL), script).unwrap(),
    }
    if random.chance(50) {
        let rates = [FrameRate::FPS_23_976, FrameRate::FPS_24, FrameRate::FPS_25, FrameRate::FPS_29_97, FrameRate::FPS_50, FrameRate::FPS_59_94];
        cfg.frame_rate = Some(*random.pick(&rates));
    }
    let about = format!("seed {seed}, {language}, {} segments", segments.len());
    Case { segments, cfg, said, spaced, stray_spaces, about }
}

/// Random transcripts tried by each test.
const SEEDS: Range<u64> = 0..400;

fn without_spaces(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

#[test]
fn words_are_never_changed_dropped_repeated_or_reordered() {
    for seed in SEEDS {
        let Case { segments, cfg, said, spaced, about, .. } = random_case(seed);
        let cues = process_segments(&segments, &cfg);
        let shown = texts(&cues).join("\n");
        assert_eq!(without_spaces(&shown), without_spaces(&said.concat()), "{about}");
        if spaced {
            // Neither joined with the next one nor cut in two.
            assert_eq!(shown.split_whitespace().collect::<Vec<_>>(), said, "{about}");
        }
        for cue in &cues {
            let words: String = cue.words.as_ref().unwrap().iter().map(|word| word.text.as_str()).collect();
            assert_eq!(without_spaces(&words), without_spaces(&cue.text), "{about}");
            assert!(!cue.text.contains("  ") && cue.text.lines().all(|line| line == line.trim() && !line.is_empty()), "{about}: {:?}", cue.text);
        }
    }
}

#[test]
fn cues_start_on_their_first_word_and_never_overlap() {
    for seed in SEEDS {
        let Case { segments, cfg, about, .. } = random_case(seed);
        let media_end = segments.last().unwrap().end + 1.0;
        let cues = process_segments_until(&segments, &cfg, media_end);
        for (index, cue) in cues.iter().enumerate() {
            let words = cue.words.as_ref().unwrap();
            assert_eq!(cue.start, words[0].start, "{about}");
            assert!(cue.start <= cue.end && cue.end <= media_end + 0.001, "{about}");
            assert!(words.iter().all(|word| cue.start <= word.start && word.start <= word.end), "{about}");
            let Some(next) = cues.get(index + 1) else { continue };
            assert!(cue.end <= next.start, "{about}: {} > {}", cue.end, next.start);
            assert!(words.iter().all(|word| word.end <= next.start), "{about}");
            // The gap is there whenever the cue would still be on screen with it.
            match (cfg.frame_rate, cfg.min_gap_frames) {
                (Some(rate), Some(frames)) => {
                    let room = rate.seconds_at(rate.frame_at(next.start) - i64::from(frames)) > cue.start;
                    let gap = rate.frame_at(next.start) - rate.frame_at(cue.end);
                    assert!(!room || gap >= i64::from(frames), "{about}: {gap} frames before {}", next.start);
                }
                _ => assert!(next.start - cfg.min_gap_sec <= cue.start || next.start - cue.end >= cfg.min_gap_sec - 0.0011, "{about}"),
            }
        }
    }
}

#[test]
fn lines_stay_within_the_limits() {
    for seed in SEEDS {
        let Case { segments, cfg, about, .. } = random_case(seed);
        // The limits of the labelled language are the ones set.
        for cue in process_segments(&segments, &cfg) {
            let lines: Vec<&str> = cue.text.lines().collect();
            assert!(lines.len() <= if cfg.single_word { 1 } else { cfg.max_lines }, "{about}: {:?}", cue.text);
            if cfg.single_word || segments.iter().any(|segment| segment_script(segment, cfg.script) != Some(cfg.script)) {
                continue;
            }
            for line in lines {
                let words = line.split_whitespace().count();
                // A single word longer than the line has nowhere else to go.
                let one_word = words == 1
                    && (!line.contains(unspaced::is_unspaced) || grapheme_count(line.trim_end_matches(is_trailing_punct)) == 1);
                assert!(one_word || grapheme_count(line) <= cfg.max_chars_per_line, "{about}: {line:?}");
                assert!(words <= cfg.max_words_per_line.unwrap_or(usize::MAX), "{about}: {line:?}");
            }
        }
    }
}

/// What the app asks for to compare the subtitles on screen with the words.
fn no_layout(language: &str) -> PostProcessConfig {
    let mut cfg = PostProcessConfig::for_language(language);
    cfg.max_lines = 1;
    cfg.apply_custom_limit(Some(NO_LINE_LIMIT), None);
    cfg
}

#[test]
fn cues_hold_the_plain_words_so_only_a_correction_differs() {
    for seed in SEEDS {
        let Case { segments, cfg, about, .. } = random_case(seed);
        let cues = process_segments(&segments, &cfg);
        let stretches = process_segments(&segments, &no_layout(&cfg.language));
        let mut plain = stretches.iter().enumerate().flat_map(|(stretch, cue)| cue.words.iter().flatten().map(move |word| (stretch, word)));
        for (index, cue) in cues.iter().enumerate() {
            let next_start = cues.get(index + 1).map_or(f64::INFINITY, |next| next.start);
            let mut inside = None;
            for word in cue.words.iter().flatten() {
                let (stretch, same) = plain.next().unwrap_or_else(|| panic!("{about}: {:?} isn't in the plain words", word.text));
                assert_eq!((word.text.trim(), word.start), (same.text.trim(), same.start), "{about}");
                // A word is only cut where the next subtitle starts.
                assert_eq!(word.end, same.end.min(next_start), "{about}: {:?}", word.text);
                assert_eq!(*inside.get_or_insert(stretch), stretch, "{about}: {:?} runs over two stretches", cue.text);
            }
        }
        assert!(plain.next().is_none(), "{about}");
    }
}

#[test]
fn plain_words_keep_the_details_of_their_section() {
    // No pause between the sections, so a subtitle may cover both.
    let mut other = recognized(speech_from("Gracias.", 0.6), "parakeet", "es");
    other.asr.as_mut().unwrap().review = vec!["wrong_language".into()];
    let segments = [recognized(speech("Muy bien."), "parakeet", "es"), other, recognized(speech_from("Hasta luego.", 0.9), "parakeet", "es")];
    let plain = process_segments(&segments, &no_layout("es"));
    let review = |cue: &Segment| cue.asr.as_ref().unwrap().review.len();
    assert_eq!(plain.iter().map(|cue| (cue.text.as_str(), review(cue))).collect::<Vec<_>>(), [("Muy bien.", 0), ("Gracias.", 1), ("Hasta luego.", 0)]);
    // Sections recognized alike go together until there is a pause.
    let segments = [recognized(speech("Muy bien."), "parakeet", "es"), recognized(speech_from("Gracias.", 0.6), "parakeet", "es"), recognized(speech_from("Hasta luego.", 2.0), "parakeet", "es")];
    assert_eq!(texts(&process_segments(&segments, &no_layout("es"))), ["Muy bien. Gracias.", "Hasta luego."]);
}

#[test]
fn finished_cues_can_be_formatted_again() {
    // The app formats twice: into plain cues, to match the user's edits, and
    // from those into the ones on screen. It must not show.
    for seed in SEEDS {
        let Case { segments, cfg, about, stray_spaces, .. } = random_case(seed);
        if cfg.single_word || stray_spaces {
            continue; // Finished cues have no trace of spaces that aren't shown.
        }
        let direct = process_segments(&segments, &cfg);
        let plain = process_segments(&segments, &no_layout(&cfg.language));
        // A cue with little but words of another script now follows its rules.
        let other_script = |cue: &Segment| segment_script(cue, cfg.script).is_some_and(|script| script != cfg.script);
        if direct.iter().chain(&plain).any(other_script) {
            continue;
        }
        let shown = |cues: &[Segment]| cues.iter().map(|cue| (cue.start, cue.end, cue.text.clone())).collect::<Vec<_>>();
        assert_eq!(shown(&process_segments(&direct, &cfg)), shown(&direct), "again, {about}");
        assert_eq!(shown(&process_segments(&plain, &cfg)), shown(&direct), "through plain cues, {about}");
    }
}

// --- Where lines and subtitles end ---

#[test]
fn lines_end_between_phrases() {
    let layout = |language: &str, text: &str| {
        let cues = process_segments(&[speech(text)], &styled(language, FormatStyle::Film));
        texts(&cues).join(" | ").replace('\n', " / ")
    };
    // No article, preposition or conjunction is left at the end of a line, and
    // no name, number or compound word is split.
    for (language, expected) in [
        ("es", "El escritor Gabriel García Márquez nació / en un pueblo de la costa del Caribe."),
        ("es", "Ayer vimos la casa donde vivió / mi abuela durante más de 40 años."),
        ("en", "She told us about the old house / where Martin Luther King used to live."),
        ("en", "They walked for more than 20 miles / before they reached the end of the road."),
        ("pt", "O presidente da câmara anunciou / que as obras da ponte vão continuar."),
        ("fr", "Nous avons rencontré Marie Curie / dans le jardin de la maison de campagne."),
        ("de", "Der Bürgermeister hat gestern gesagt, / dass die neue Brücke bald fertig ist."),
        ("it", "Il professore ci ha raccontato la storia / della città di Roma durante la guerra."),
    ] {
        assert_eq!(layout(language, &expected.replace(['/', '|'], "").replace("  ", " ")), expected);
    }
}

#[test]
fn a_subtitle_does_not_join_the_end_of_a_sentence_with_the_next() {
    // Said too fast to read, so two full lines each time would even out the
    // speed: "...por nuestro querido | Arturo Molina. Número tres. El mejor...".
    let text = "Este premio se lo habría llevado sin duda el capitán, obviamente por nuestro querido Arturo Molina. \
                Número tres. El mejor regreso o el mejor debut del año. \
                Y es que muchos no lo saben, pero esta copa ya existía desde la primera edición del torneo allá en 1994.";
    let cues = process_segments(&[speech(text)], &styled("es", FormatStyle::Standard));
    assert_eq!(texts(&cues), [
        "Este premio se lo habría llevado",
        "sin duda el capitán, obviamente\npor nuestro querido Arturo Molina.",
        "Número tres. El mejor regreso\no el mejor debut del año.",
        "Y es que muchos no lo saben,",
        "pero esta copa ya existía desde la primera\nedición del torneo allá en 1994.",
    ]);
}

#[test]
fn a_hesitation_after_an_article_does_not_end_the_subtitle() {
    let pause_after = |index: usize, pause: f64| {
        let mut segment = speech("Vimos la casa grande");
        for word in &mut segment.words.as_mut().unwrap()[index..] {
            word.start += pause;
            word.end += pause;
        }
        let cues = process_segments(&[segment], &styled("es", FormatStyle::Film));
        texts(&cues).join(" | ")
    };
    assert_eq!(pause_after(2, 0.7), "Vimos la casa grande");
    assert_eq!(pause_after(3, 0.7), "Vimos la casa | grande");
    // Nobody waits that long in the middle of a phrase.
    assert_eq!(pause_after(2, 1.4), "Vimos la | casa grande");

    // The engine may end its segment there too.
    let segments = |language: &str| {
        [recognized(speech("Vimos la"), "parakeet", "es"), recognized(speech_from("casa grande.", 1.3), "parakeet", language)]
    };
    assert_eq!(texts(&process_segments(&segments("es"), &styled("es", FormatStyle::Film))), ["Vimos la casa grande."]);
    assert_eq!(texts(&process_segments(&segments("pt"), &styled("es", FormatStyle::Film))), ["Vimos la", "casa grande."]);
}

#[test]
fn segments_in_one_subtitle_keep_a_space_between_them() {
    // Parakeet and others leave the space off the first word of a segment.
    let bare = |text: &str, start: f64| {
        let mut segment = speech_from(text, start);
        segment.words.as_mut().unwrap()[0].text = segment.words.as_ref().unwrap()[0].text.trim().to_string();
        segment
    };
    let segments = [bare("First one.", 0.0), bare("Second one.", 0.7)];
    assert_eq!(texts(&process_segments(&segments, &styled("en", FormatStyle::Film))), ["First one. Second one."]);
    // Whisper does write it, so a word without one goes on from the last segment.
    let segments = [speech("The trans"), bare("humanism idea", 0.6)];
    assert_eq!(texts(&process_segments(&segments, &styled("en", FormatStyle::Film))), ["The transhumanism idea"]);
}

#[test]
fn spaces_around_marks_follow_the_language() {
    let shown = |language: &str, text: &str| {
        let cues = process_segments(&[speech(text)], &styled(language, FormatStyle::Youtube));
        texts(&cues).join(" | ")
    };
    assert_eq!(shown("fr", "Tu viens avec nous ?"), "Tu viens avec nous ?");
    assert_eq!(shown("en", "Are you coming with us ?"), "Are you coming with us?");
    assert_eq!(shown("en", "He said \"come here\" twice"), "He said \"come here\" twice");
    // A dash closes its line, unless it opens a line of dialogue.
    assert_eq!(shown("uk", "Дорожній потік - це визначення руху окремих водіїв"), "Дорожній потік - | це визначення руху окремих водіїв");
    assert_eq!(shown("es", "- ¿Vienes a la fiesta de mañana? - No puedo."), "- ¿Vienes a la fiesta de mañana? | - No puedo.");
}

#[test]
fn one_word_mode_shows_phrases_where_there_are_no_spaces() {
    let shown = |language: &str, segments: &[Segment]| {
        let mut cfg = PostProcessConfig::for_language(language);
        cfg.apply_density(TextDensity::Single);
        texts(&process_segments(segments, &cfg)).join(" | ")
    };
    assert_eq!(shown("es", &[speech("Hola a todos.")]), "Hola | a | todos.");
    assert_eq!(shown("ja", &[speech("今日はYouTubeを見ました。")]), "今日は | YouTubeを | 見ました。");
    // A phrase doesn't go on after a pause, nor in another voice.
    let word = |text: &str, start: f64, speaker: &str| {
        let words = vec![WordTimestamp { text: text.into(), start, end: start + 0.5, probability: None }];
        Segment { start, end: start + 0.5, text: text.into(), words: Some(words), speaker_id: Some(speaker.into()), asr: None }
    };
    let after = |start: f64, speaker: &str| shown("th", &[word("ดู", 0.0, "1"), word("YouTube", 0.5, "1"), word("YouTube", start, speaker)]);
    assert_eq!(after(1.0, "1"), "ดูYouTubeYouTube");
    assert_eq!(after(2.5, "1"), "ดูYouTube | YouTube");
    assert_eq!(after(1.0, "2"), "ดูYouTube | YouTube");
}

// --- Other scripts ---

#[test]
fn text_without_spaces_breaks_between_words() {
    let layout = |language: &str, text: &str| {
        let cues = process_segments(&[speech(text)], &styled(language, FormatStyle::Film));
        texts(&cues).join(" | ").replace('\n', " / ")
    };
    for (language, expected) in [
        // Particles stay with their noun, and no line starts with a small kana or a closing mark.
        ("ja", "今日はYouTubeの新しい / 機能について詳しく説明します。 | この機能を使うと、動画の編集が / とても簡単になります。"),
        ("ja", "2024年の4月から誰でも / 使えるようになりました。"),
        ("zh", "很多人都在使用 / ChatGPT来提高工作效率，| 但是也有人担心它会取代自己的工作。"),
        ("th", "นักท่องเที่ยวจำนวนมากเดินทางมา / เยี่ยมชมวัดและชายหาดที่สวยงามทุกปี"),
    ] {
        let text = expected.replace([' ', '/', '|'], "");
        assert_eq!(layout(language, &text).replace(' ', ""), expected.replace(' ', ""));
    }
}

#[test]
fn no_line_breaks_inside_a_character_or_a_number() {
    // Combining vowels, tone marks and stacked consonants, digits and words of
    // another script, at every width.
    for (language, text) in [
        ("th", "ที่นี่มีร้านอาหารอร่อยๆ เยอะมากในปี 2024 และ YouTube ก็ดี"),
        ("km", "ខ្ញុំចង់ទៅភ្នំពេញជាមួយមិត្តភក្តិរបស់ខ្ញុំ"),
        ("my", "မင်္ဂလာပါ ကျွန်တော်တို့ ရန်ကုန်မြို့ကို သွားကြမယ်"),
        ("ja", "ちょっとジェットコースターに乗って、2024年もYouTubeを見た。"),
    ] {
        for width in 4..=20 {
            let mut cfg = PostProcessConfig::for_language(language);
            cfg.max_lines = 2;
            cfg.apply_custom_limit(Some(width), None);
            for cue in process_segments(&[speech(text)], &cfg) {
                for line in cue.text.lines() {
                    let first = line.chars().next().unwrap();
                    assert!(!unspaced::violates_kinsoku_start(first), "{language} at {width}: {line:?}");
                    assert!(!matches!(first as u32, 0x0E31 | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E | 0x17B6..=0x17D3 | 0x102B..=0x103E), "{language}: {line:?}");
                }
                for whole in ["2024", "YouTube"] {
                    let pieces = cue.text.replace('\n', "|");
                    assert!(!text.contains(whole) || !pieces.contains(|c: char| c.is_ascii_alphanumeric()) || pieces.split('|').all(|line| {
                        let latin: String = line.chars().filter(char::is_ascii_alphanumeric).collect();
                        ["", "2024", "YouTube", "2024YouTube", "YouTube2024"].contains(&latin.as_str())
                    }), "{language} at {width}: {pieces}");
                }
            }
        }
    }
}

#[test]
fn right_to_left_text_keeps_its_logical_order() {
    for (language, text) in [
        ("ar", "شاهدت فيديو على YouTube في عام 2024 مع محمد، ثم ذهبنا إلى السوق القديم في وسط المدينة."),
        ("he", "ראיתי סרטון ב YouTube בשנת 2024 עם דוד, ואחר כך הלכנו לשוק הישן במרכז העיר."),
    ] {
        let cues = process_segments(&[speech(text)], &styled(language, FormatStyle::Film));
        assert!(cues.iter().any(|cue| cue.text.contains('\n')), "{language}");
        assert_eq!(texts(&cues).join(" ").replace('\n', " "), text);
        // Directional controls are the player's business.
        assert!(!texts(&cues).concat().contains(|c| matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')));
    }
}

#[test]
fn each_script_in_a_transcript_gets_its_own_rules() {
    let spanish = "Hoy vamos a hablar de los trenes más rápidos del mundo.";
    let japanese = "新幹線は1964年に開業した日本の高速鉄道です。";
    let segments = [
        recognized(speech(spanish), "parakeet", "es"),
        recognized(speech_from(japanese, 4.0), "whisper-base", "ja"),
        recognized(speech_from("Es muy puntual.", 9.0), "parakeet", "es"),
    ];
    let cues = process_segments(&segments, &styled("es", FormatStyle::Film));
    assert_eq!(texts(&cues), ["Hoy vamos a hablar de los trenes\nmás rápidos del mundo.", "新幹線は1964年に開業した\n日本の高速鉄道です。", "Es muy puntual."]);
    assert_eq!(cues[1].asr.as_ref().unwrap().engine, "whisper-base");
    // The gap is kept across the change too.
    assert!(cues.windows(2).all(|pair| pair[1].start - pair[0].end >= 0.083 - 1e-9));

    // Limits the user set scale with the script: half of 42 letters is not half of 16 kanji.
    let mut cfg = PostProcessConfig::for_language("es");
    cfg.apply_custom_limit(Some(21), None);
    cfg.max_lines = 1;
    let longest = |cues: &[Segment]| cues.iter().filter(|cue| cue.text.contains(unspaced::is_unspaced)).map(|cue| grapheme_count(&cue.text)).max();
    assert!(longest(&process_segments(&segments, &cfg)).is_some_and(|longest| longest <= 8));
}

#[test]
fn a_change_of_language_starts_a_new_subtitle() {
    let segments = [
        recognized(speech("Hola a todos."), "parakeet", "es"),
        recognized(speech_from("Hello everyone.", 0.95), "parakeet", "en"),
    ];
    assert_eq!(texts(&process_segments(&segments, &styled("es", FormatStyle::Film))), ["Hola a todos.", "Hello everyone."]);
}

// --- Timing ---

#[test]
fn the_gap_is_a_whole_number_of_frames_at_every_rate() {
    let text = "Uno dos tres cuatro cinco seis siete ocho nueve diez once doce trece catorce quince dieciséis \
                diecisiete dieciocho diecinueve veinte veintiuno veintidós veintitrés veinticuatro veinticinco treinta";
    for rate in [
        FrameRate::FPS_23_976, FrameRate::FPS_24, FrameRate::FPS_25, FrameRate::FPS_29_97, FrameRate::FPS_30,
        FrameRate::FPS_50, FrameRate::FPS_59_94, FrameRate::FPS_60,
    ] {
        let mut cfg = styled("es", FormatStyle::Standard);
        cfg.frame_rate = Some(rate);
        let cues = process_segments(&[speech_from(text, 3_600.0)], &cfg);
        assert!(cues.len() >= 3);
        for pair in cues.windows(2) {
            assert_eq!(rate.frame_at(pair[1].start) - rate.frame_at(pair[0].end), 2, "{rate:?}");
        }
        // Changing another limit sends the style's own gap along with it.
        cfg.apply_timing(&CueTiming { max_chars_per_sec: Some(15.0), min_gap: Some(0.083), ..Default::default() }).unwrap();
        let cues = process_segments(&[speech_from(text, 3_600.0)], &cfg);
        assert!(cues.windows(2).all(|pair| rate.frame_at(pair[1].start) - rate.frame_at(pair[0].end) == 2), "{rate:?}");
        // Any other gap asked for in seconds stays in seconds.
        cfg.apply_timing(&CueTiming { min_gap: Some(0.2), ..Default::default() }).unwrap();
        let cues = process_segments(&[speech_from(text, 3_600.0)], &cfg);
        assert!(cues.windows(2).all(|pair| (pair[1].start - pair[0].end - 0.2).abs() < 0.0011), "{rate:?}");
    }
}

#[test]
fn a_subtitle_is_held_only_into_silence() {
    let mut segments = [speech("Hola."), speech_from("Adiós.", 0.5)];
    segments[1].speaker_id = Some("2".into());
    let cues = process_segments(&segments, &styled("es", FormatStyle::Standard));
    // Too short for the minimum, but the next one starts there.
    assert_eq!((cues[0].start, cues[0].end), (0.0, 0.417));
    assert_eq!((cues[1].start, cues[1].end), (0.5, 1.333));
    // The word is heard until 0.3, whatever the subtitle does.
    assert_eq!(cues[0].words.as_ref().unwrap()[0].end, 0.3);
}

// --- Recognition details ---

#[test]
fn recognition_details_follow_the_words() {
    let with_confidence = |mut segment: Segment, confidence: &[f32]| {
        for (word, value) in segment.words.as_mut().unwrap().iter_mut().zip(confidence.iter().cycle()) {
            word.probability = Some(*value);
        }
        segment
    };
    let mut doubtful = with_confidence(recognized(speech("Bien."), "whisper-base", "es"), &[0.6]);
    doubtful.asr.as_mut().unwrap().review = vec!["language_uncertain".into(), "low_confidence".into()];
    let sure = with_confidence(recognized(speech_from("Vamos a empezar.", 0.35), "parakeet", "es"), &[0.9, 0.8, 1.0]);
    // Both in one subtitle: most of it is Parakeet's.
    let cues = process_segments(&[doubtful.clone(), sure], &styled("es", FormatStyle::Film));
    assert_eq!(texts(&cues), ["Bien. Vamos a empezar."]);
    let asr = cues[0].asr.as_ref().unwrap();
    assert_eq!((asr.engine.as_str(), asr.review.len()), ("parakeet", 0));
    // Each word by its length: (4 x 0.6 + 5 x 0.9 + 0.8 + 7) / 17.
    assert_eq!(asr.confidence, Some(0.865));

    let cues = process_segments(&[doubtful.clone()], &styled("es", FormatStyle::Film));
    assert_eq!(cues[0].asr.as_ref().unwrap().review, ["language_uncertain", "low_confidence"]);

    // The same confidence means more doubt in Parakeet than in Whisper.
    let marked = |engine: &str, language: &str, confidence: f32| {
        let said = with_confidence(recognized(speech("Hola."), engine, language), &[confidence]);
        !process_segments(&[said], &styled(language, FormatStyle::Film))[0].asr.as_ref().unwrap().review.is_empty()
    };
    assert!(marked("parakeet", "es", 0.8) && !marked("whisper-base", "es", 0.8));

    // Whisper base is sure of itself even where it gets most of the words wrong.
    for (language, bad) in [("ar", true), ("hi", true), ("vi", true), ("ja", false), ("tr", false), ("zh", false)] {
        assert_eq!(marked("whisper-base", language, 0.99), bad, "{language}");
    }
    assert!(!marked("parakeet", "uk", 0.99), "Parakeet writes Ukrainian well");

    // A section marked for its mean passes the mark on only where it belongs.
    let mut section = recognized(speech("Esto se entiende bien. Pero aquí no se entendía nada de nada."), "parakeet", "es");
    section.asr.as_mut().unwrap().review = vec!["low_confidence".into()];
    for (index, word) in section.words.as_mut().unwrap().iter_mut().enumerate() {
        word.probability = Some(if index < 4 { 0.95 } else { 0.4 });
    }
    let cues = process_segments(&[section], &styled("es", FormatStyle::Youtube));
    assert_eq!(texts(&cues), ["Esto se entiende bien.", "Pero aquí no se entendía nada de nada."]);
    assert!(cues[0].asr.as_ref().unwrap().review.is_empty());
    assert_eq!(cues[1].asr.as_ref().unwrap().review, ["low_confidence"]);

    // Models that say nothing about it stay that way.
    assert!(process_segments(&[speech("Hola.")], &styled("es", FormatStyle::Film))[0].asr.is_none());
}

#[test]
fn subtitles_nobody_can_read_are_marked() {
    let reading = |seconds: f64| {
        let text = "Extraordinariamente complicado."; // 31 characters
        let words = vec![WordTimestamp { text: text.into(), start: 0.0, end: seconds, probability: None }];
        let fast = recognized(Segment { start: 0.0, end: seconds, text: text.into(), words: Some(words), speaker_id: None, asr: None }, "parakeet", "es");
        let mut next = recognized(speech_from("Sí.", seconds), "parakeet", "es");
        next.speaker_id = Some("2".into());
        process_segments(&[fast, next], &styled("es", FormatStyle::Standard))[0].asr.clone().unwrap().review
    };
    // A little over 17 characters a second is quick speech; twice that can't be read.
    assert!(reading(1.6).is_empty());
    assert_eq!(reading(0.9), ["too_fast"]);
}

// --- Settings ---

#[test]
fn standard_is_two_full_lines_at_17_characters_a_second() {
    let values = style_values(FormatStyle::Standard, StyleScript::Latin);
    assert_eq!((values.lines, values.max_chars_per_line, values.max_words_per_line), (2, Some(42), None));
    assert_eq!((values.timing.max_chars_per_sec, values.min_gap_frames), (Some(17.0), Some(2)));
    assert_eq!((values.timing.min_duration, values.timing.max_duration), (Some(0.833), Some(7.0)));
    // Never faster than Film in any script, on the same lines.
    for script in [
        StyleScript::Latin, StyleScript::Japanese, StyleScript::Chinese, StyleScript::Korean,
        StyleScript::Thai, StyleScript::Arabic, StyleScript::Indic,
    ] {
        let (standard, film) = (style_values(FormatStyle::Standard, script), style_values(FormatStyle::Film, script));
        assert_eq!(standard.max_chars_per_line, film.max_chars_per_line, "{script:?}");
        assert!(standard.timing.max_chars_per_sec < film.timing.max_chars_per_sec, "{script:?}");
    }
}

#[test]
fn saved_settings_still_load() {
    let style = |name: &str| serde_json::from_str::<FormatStyle>(&format!("\"{name}\"")).unwrap();
    for (name, expected) in [
        ("youtube", FormatStyle::Youtube), ("social", FormatStyle::Social), ("broadcast", FormatStyle::Broadcast),
        ("film", FormatStyle::Film), ("standard", FormatStyle::Standard), ("vertical", FormatStyle::Social),
    ] {
        assert_eq!(style(name), expected);
    }
    // A configuration written by 3.11.0.
    let old = r#"{"max_chars_per_line":38,"max_lines":1,"split_gap_sec":0.5,"min_sub_dur":1.0,"max_sub_dur":6.0,
                  "insert_interword_space":true,"enforce_kinsoku":false,"single_word":false}"#;
    let cfg: PostProcessConfig = serde_json::from_str(old).unwrap();
    assert_eq!((cfg.min_gap_frames, cfg.frame_rate, cfg.script), (None, None, StyleScript::Latin));
    assert_eq!(texts(&process_segments(&[speech("Good morning.")], &cfg)), ["Good morning."]);
}

#[test]
fn removing_punctuation_keeps_words_and_numbers_whole() {
    let shown = |language: &str, text: &str| {
        let mut cfg = styled(language, FormatStyle::Youtube);
        cfg.remove_punctuation = true;
        let cues = process_segments(&[speech(text)], &cfg);
        texts(&cues).join(" | ")
    };
    assert_eq!(shown("es", "¿Subió un 3.5% a las 10:30, no?"), "Subió un 3.5% a las 10:30 no");
    assert_eq!(shown("en", "The U.S. Wi-Fi at example.com..."), "The US Wi-Fi at example.com");
    // Vowel signs are part of the letters.
    assert_eq!(shown("hi", "यह किताब है।"), "यह किताब है");
    assert_eq!(shown("th", "นี่คือที่นี่"), "นี่คือที่นี่");
    // A mark on its own leaves neither an empty subtitle nor a double space.
    assert_eq!(shown("en", "Well — maybe not"), "Well maybe not");
    assert_eq!(shown("en", "..."), "");
}
