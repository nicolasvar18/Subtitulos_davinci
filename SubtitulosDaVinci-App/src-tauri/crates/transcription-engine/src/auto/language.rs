//! Which language is spoken, decided from the audio.
//!
//! Whisper gives a probability for every language it knows. One window is easily
//! wrong, so the answer comes from all of them: a vote weighted by duration when
//! the audio has one language, or a path through the windows that pays for every
//! change of language when it may have several.

use super::sections::Span;
use super::SAMPLE_RATE;

/// Less speech than this says too little: it takes its neighbours' language.
pub const MIN_DECIDE_SECS: f64 = 3.0;
/// Whisper listens to 30 s at most.
pub const MAX_WINDOW_SECS: f64 = 30.0;
/// Window length when the language may change, so a change is found close to
/// where it happens.
pub const MULTI_WINDOW_SECS: f64 = 10.0;
/// Pauses longer than this are not bridged to reach `MIN_DECIDE_SECS`.
const MAX_BRIDGE_SECS: f64 = 5.0;
/// Silence kept between two phrases of a window.
const JOIN_SECS: f64 = 0.2;
/// Windows listened to at most when the audio has a single language. More of a
/// long film would not change the vote.
pub const MAX_VOTES: usize = 24;
/// Cost of changing language between two windows, in log-probability. Measured
/// on 516 windows of 10 s in 16 languages: at 1 to 2 no audio in one language
/// changes by mistake and 99.9 % of the windows of mixed audio are right; at 3
/// one in seven lone windows in another language is missed. With 5 s windows, 2
/// makes four times fewer false changes than 1.
const SWITCH_COST: f64 = 2.0;
/// Speech that gives a window its full say on the path.
const FULL_WEIGHT_SECS: f64 = 6.0;
/// Whisper can put a true language at almost zero. No window may veto one.
const MIN_PROBABILITY: f64 = 1e-4;

/// Phrases that are judged together.
#[derive(Clone, Debug, PartialEq)]
pub struct Window {
    pub pieces: Vec<Span>,
}

impl Window {
    pub fn speech_secs(&self) -> f64 {
        self.pieces.iter().map(Span::secs).sum()
    }
    pub fn start(&self) -> f64 {
        self.pieces.first().map_or(0.0, |p| p.start)
    }
    pub fn end(&self) -> f64 {
        self.pieces.last().map_or(0.0, |p| p.end)
    }
    /// Its speech with the long pauses taken out.
    pub fn audio(&self, samples: &[f32]) -> Vec<f32> {
        let mut out = Vec::new();
        for piece in &self.pieces {
            if !out.is_empty() {
                out.resize(out.len() + (JOIN_SECS * SAMPLE_RATE as f64) as usize, 0.0);
            }
            out.extend_from_slice(piece.of(samples));
        }
        out.truncate((MAX_WINDOW_SECS * SAMPLE_RATE as f64) as usize);
        out
    }
}

/// Windows of up to 30 s for a single vote, at most [`MAX_VOTES`] of them
/// spread over the audio.
pub fn vote_windows(speech: &[Span]) -> Vec<Window> {
    let mut windows: Vec<Window> = Vec::new();
    for piece in speech.iter().flat_map(|&s| cut(s, MAX_WINDOW_SECS)) {
        match windows.last_mut() {
            Some(w) if w.speech_secs() + piece.secs() + JOIN_SECS * w.pieces.len() as f64 <= MAX_WINDOW_SECS => {
                w.pieces.push(piece)
            }
            _ => windows.push(Window { pieces: vec![piece] }),
        }
    }
    if windows.len() > MAX_VOTES {
        let step = windows.len() as f64 / MAX_VOTES as f64;
        windows = (0..MAX_VOTES).map(|i| windows[((i as f64 + 0.5) * step) as usize].clone()).collect();
    }
    windows
}

/// Short windows that never mix distant phrases, for audio with several
/// languages. Phrases under [`MIN_DECIDE_SECS`] join their closest neighbour.
pub fn change_windows(speech: &[Span]) -> Vec<Window> {
    let mut windows: Vec<Window> =
        speech.iter().flat_map(|&s| cut(s, MULTI_WINDOW_SECS)).map(|p| Window { pieces: vec![p] }).collect();
    loop {
        let gap = |i: usize| windows[i + 1].start() - windows[i].end();
        let short = |i: usize| windows[i].speech_secs() < MIN_DECIDE_SECS;
        let joint = (0..windows.len().saturating_sub(1))
            .filter(|&i| {
                (short(i) || short(i + 1))
                    && gap(i) <= MAX_BRIDGE_SECS
                    && windows[i].speech_secs() + windows[i + 1].speech_secs() <= MAX_WINDOW_SECS
            })
            .min_by(|&a, &b| gap(a).total_cmp(&gap(b)));
        let Some(i) = joint else { return windows };
        let next = windows.remove(i + 1);
        windows[i].pieces.extend(next.pieces);
    }
}

fn cut(span: Span, max: f64) -> impl Iterator<Item = Span> {
    let parts = (span.secs() / max).ceil().max(1.0);
    let size = span.secs() / parts;
    (0..parts as usize).map(move |i| Span::new(span.start + size * i as f64, span.start + size * (i + 1) as f64))
}

/// What one window says: a probability per language, or nothing when there is
/// too little speech to tell.
#[derive(Clone, Debug)]
pub struct Evidence {
    pub secs: f64,
    pub probabilities: Option<Vec<f32>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Decision {
    /// Index in the list of languages.
    pub language: usize,
    pub confidence: f32,
}

/// Probabilities of the allowed languages only, adding up to one.
fn restrict(probabilities: &[f32], allowed: &[usize]) -> Vec<f64> {
    let values: Vec<f64> =
        allowed.iter().map(|&l| (*probabilities.get(l).unwrap_or(&0.0) as f64).max(MIN_PROBABILITY)).collect();
    let total: f64 = values.iter().sum();
    values.into_iter().map(|p| p / total).collect()
}

/// One language for the whole audio: every window votes with its probabilities
/// and its duration. `allowed` must not be empty.
pub fn vote(evidence: &[Evidence], allowed: &[usize]) -> Option<Decision> {
    let long_enough = |e: &&Evidence| e.secs >= MIN_DECIDE_SECS;
    // Audio with less than 3 s of speech in total has nothing better to go by.
    let any_long = evidence.iter().filter(long_enough).any(|e| e.probabilities.is_some());
    let mut totals = vec![0.0; allowed.len()];
    let mut weight = 0.0;
    for e in evidence.iter().filter(|e| !any_long || long_enough(e)) {
        let Some(probabilities) = &e.probabilities else { continue };
        for (total, p) in totals.iter_mut().zip(restrict(probabilities, allowed)) {
            *total += p * e.secs;
        }
        weight += e.secs;
    }
    let (best, total) = totals.iter().copied().enumerate().max_by(|a, b| a.1.total_cmp(&b.1))?;
    (weight > 0.0).then(|| Decision { language: allowed[best], confidence: (total / weight) as f32 })
}

/// A language per window: the likeliest path when every change costs
/// [`SWITCH_COST`]. The confidence is what the window itself says about that
/// language, so it is low where the neighbours overruled it.
pub fn path(evidence: &[Evidence], allowed: &[usize]) -> Vec<Decision> {
    if evidence.is_empty() || allowed.is_empty() {
        return Vec::new();
    }
    let n = allowed.len();
    let scores: Vec<Vec<f64>> = evidence
        .iter()
        .map(|e| match &e.probabilities {
            Some(p) if e.secs >= MIN_DECIDE_SECS => {
                let weight = (e.secs / FULL_WEIGHT_SECS).min(1.0);
                restrict(p, allowed).into_iter().map(|p| p.ln() * weight).collect()
            }
            _ => vec![0.0; n],
        })
        .collect();
    let transition = |from: usize, to: usize| if from == to { 0.0 } else { -SWITCH_COST };

    // Likeliest path.
    let mut best = scores[0].clone();
    let mut back: Vec<Vec<usize>> = Vec::with_capacity(scores.len());
    for score in &scores[1..] {
        let from: Vec<usize> = (0..n)
            .map(|to| {
                (0..n)
                    .max_by(|&a, &b| {
                        (best[a] + transition(a, to))
                            .total_cmp(&(best[b] + transition(b, to)))
                            // On a tie, staying is the simpler story.
                            .then((a == to).cmp(&(b == to)))
                    })
                    .unwrap_or(to)
            })
            .collect();
        best = (0..n).map(|to| best[from[to]] + transition(from[to], to) + score[to]).collect();
        back.push(from);
    }
    let mut language = (0..n).max_by(|&a, &b| best[a].total_cmp(&best[b])).unwrap_or(0);
    let mut route = vec![language];
    for from in back.iter().rev() {
        language = from[language];
        route.push(language);
    }
    route.reverse();

    // What each window says about the language it got, itself.
    let own: Vec<Option<f32>> = evidence
        .iter()
        .zip(&route)
        .map(|(e, &language)| match &e.probabilities {
            Some(p) if e.secs >= MIN_DECIDE_SECS => Some(restrict(p, allowed)[language] as f32),
            _ => None,
        })
        .collect();
    (0..route.len())
        .map(|i| {
            // A short window is as sure as the closest one it took the language from.
            let confidence = own[i].or_else(|| {
                (0..own.len())
                    .filter(|&k| route[k.min(i)..=k.max(i)].iter().all(|&l| l == route[i]))
                    .filter_map(|k| own[k].map(|c| (k.abs_diff(i), c)))
                    .min_by_key(|(distance, _)| *distance)
                    .map(|(_, c)| c)
            });
            Decision { language: allowed[route[i]], confidence: confidence.unwrap_or(0.0) }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    const ES: usize = 0;
    const EN: usize = 1;
    const PT: usize = 2;
    const ALL: [usize; 3] = [ES, EN, PT];

    fn heard(secs: f64, es: f32, en: f32, pt: f32) -> Evidence {
        Evidence { secs, probabilities: Some(vec![es, en, pt]) }
    }
    fn short() -> Evidence {
        Evidence { secs: 1.0, probabilities: None }
    }
    fn languages(decisions: &[Decision]) -> Vec<usize> {
        decisions.iter().map(|d| d.language).collect()
    }

    #[test]
    fn longer_windows_weigh_more() {
        let evidence = [heard(28.0, 0.7, 0.1, 0.2), heard(4.0, 0.1, 0.1, 0.8), heard(4.0, 0.2, 0.1, 0.7)];
        let decision = vote(&evidence, &ALL).unwrap();
        assert_eq!(decision.language, ES);
        assert!((decision.confidence - 0.578).abs() < 0.01, "{}", decision.confidence);
    }

    #[test]
    fn short_windows_do_not_vote_when_there_is_a_long_one() {
        let evidence = [heard(5.0, 0.6, 0.2, 0.2), heard(2.9, 0.0, 1.0, 0.0), heard(2.9, 0.0, 1.0, 0.0)];
        assert_eq!(vote(&evidence, &ALL).unwrap().language, ES);
        assert_eq!(vote(&evidence[1..], &ALL).unwrap().language, EN);
    }

    #[test]
    fn only_allowed_languages_are_chosen() {
        let evidence = [heard(20.0, 0.10, 0.85, 0.05)];
        let decision = vote(&evidence, &[ES, PT]).unwrap();
        assert_eq!(decision.language, ES);
        assert!(decision.confidence > 0.6);
        assert_eq!(languages(&path(&evidence, &[ES, PT])), vec![ES]);
    }

    #[test]
    fn no_speech_gives_no_language() {
        assert!(vote(&[], &ALL).is_none());
        assert!(vote(&[short()], &ALL).is_none());
        assert!(path(&[], &ALL).is_empty());
    }

    #[test]
    fn a_single_doubtful_window_does_not_change_the_language() {
        let evidence = [heard(9.0, 0.95, 0.01, 0.04), heard(9.0, 0.30, 0.02, 0.68), heard(9.0, 0.95, 0.01, 0.04)];
        assert_eq!(languages(&path(&evidence, &ALL)), vec![ES; 3]);
    }

    #[test]
    fn a_clear_change_is_followed() {
        let es = || heard(9.0, 0.97, 0.01, 0.02);
        let en = || heard(9.0, 0.004, 0.995, 0.001);
        assert_eq!(languages(&path(&[es(), es(), en(), en(), es()], &ALL)), vec![ES, ES, EN, EN, ES]);
        assert_eq!(languages(&path(&[es(), en(), es()], &ALL)), vec![ES, EN, ES]);
    }

    #[test]
    fn short_phrases_inherit() {
        let decisions = path(&[short(), heard(9.0, 0.01, 0.98, 0.01), short(), heard(9.0, 0.02, 0.97, 0.01)], &ALL);
        assert_eq!(languages(&decisions), vec![EN; 4]);
        assert!(decisions.iter().all(|d| d.confidence > 0.9), "{decisions:?}");
    }

    #[test]
    fn doubt_shows_in_the_confidence() {
        let sure = path(&[heard(9.0, 0.98, 0.01, 0.01)], &ALL)[0].confidence;
        let unsure = path(&[heard(9.0, 0.45, 0.15, 0.40)], &ALL)[0].confidence;
        assert!(sure > 0.95 && unsure < 0.6, "{sure} {unsure}");
    }

    #[test]
    fn windows_join_short_phrases_to_the_closest_neighbour() {
        let speech = [Span::new(0.0, 5.0), Span::new(6.5, 7.5), Span::new(7.8, 12.0), Span::new(40.0, 41.0)];
        let windows = change_windows(&speech);
        assert_eq!(windows.len(), 3);
        assert_eq!(windows[1].pieces, vec![Span::new(6.5, 7.5), Span::new(7.8, 12.0)]);
        assert_eq!(windows[2].speech_secs(), 1.0, "too far to join: it inherits instead");
    }

    #[test]
    fn a_long_film_is_sampled() {
        let speech: Vec<Span> = (0..700).map(|i| Span::new(i as f64 * 10.0, i as f64 * 10.0 + 8.0)).collect();
        let windows = vote_windows(&speech);
        assert_eq!(windows.len(), MAX_VOTES);
        assert!(windows.iter().all(|w| w.speech_secs() <= MAX_WINDOW_SECS));
        assert!(windows[0].start() < 400.0 && windows.last().unwrap().end() > 6600.0);
    }

    #[test]
    fn window_audio_has_no_long_pauses() {
        let samples = vec![0.5; SAMPLE_RATE * 10];
        let window = Window { pieces: vec![Span::new(1.0, 2.0), Span::new(8.0, 9.0)] };
        assert_eq!(window.audio(&samples).len(), (2.2 * SAMPLE_RATE as f64) as usize);
    }
}
