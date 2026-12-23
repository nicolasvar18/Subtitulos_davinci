//! Turns recognised segments into the captions people read: the same way after
//! a transcription and when somebody changes the layout later.

use crate::formatting::{
    process_segments_until, style_script, CensorStyle, CueTiming, FormatStyle, PostProcessConfig, TextCase,
    TextDensity,
};
use crate::timebase::FrameRate;
use crate::types::Segment;

/// Everything a person can choose about the captions.
#[derive(Clone, Debug, Default)]
pub struct CaptionOptions {
    /// A caption style, which sets the line count, line limit and timing for
    /// the text's script. The values given below replace its own.
    pub style: Option<FormatStyle>,
    pub max_lines: Option<usize>,
    pub density: Option<TextDensity>,
    /// Line limits of [`TextDensity::Custom`].
    pub max_chars_per_line: Option<usize>,
    pub max_words_per_line: Option<usize>,
    pub timing: CueTiming,
    /// The timeline's rate. With it, a style's gap is a whole number of frames.
    pub frame_rate: Option<FrameRate>,
    pub text_case: TextCase,
    pub remove_punctuation: bool,
    pub censored_words: Vec<String>,
    pub censor_style: CensorStyle,
}

impl CaptionOptions {
    /// The formatter's settings for text in `language`. `auto` goes by the
    /// script of the text, for engines that don't report a language.
    pub fn config(&self, language: &str, text: &str) -> Result<PostProcessConfig, String> {
        let mut config = if language.eq_ignore_ascii_case("auto") {
            PostProcessConfig::for_text(text)
        } else {
            PostProcessConfig::for_language(language)
        };
        if let Some(style) = self.style {
            config.apply_style(style, style_script(language, text))?;
        }
        if let Some(density) = self.density {
            config.apply_density(density);
            if density == TextDensity::Custom {
                config.apply_custom_limit(self.max_chars_per_line, self.max_words_per_line);
            }
        }
        if let Some(lines) = self.max_lines {
            config.max_lines = lines;
        }
        config.frame_rate = self.frame_rate;
        config.text_case = self.text_case;
        config.remove_punctuation = self.remove_punctuation;
        config.censored_words = self.censored_words.clone();
        config.censor_style = self.censor_style;
        config.apply_timing(&self.timing)?;
        Ok(config)
    }
}

/// Lay out `segments` as captions. `language` is the transcript's; a segment
/// that knows its own is laid out by that one, so Japanese and Spanish in one
/// video each get their own line limits, spacing and reading speed.
pub fn format_captions(
    segments: &[Segment],
    language: &str,
    media_end: f64,
    options: &CaptionOptions,
) -> Result<Vec<Segment>, String> {
    let text = segments.iter().map(|s| s.text.as_str()).collect::<Vec<_>>().join(" ");
    let config = options.config(language, &text)?;
    Ok(process_segments_until(segments, &config, media_end))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{SegmentAsr, WordTimestamp};

    fn segment(words: &[(&str, f64, f64)], language: Option<&str>) -> Segment {
        Segment {
            start: words[0].1,
            end: words[words.len() - 1].2,
            text: words.iter().map(|w| w.0).collect::<String>().trim().to_string(),
            words: Some(
                words
                    .iter()
                    .map(|w| WordTimestamp { text: w.0.into(), start: w.1, end: w.2, probability: None })
                    .collect(),
            ),
            speaker_id: None,
            asr: language.map(|l| SegmentAsr { language: l.into(), ..Default::default() }),
        }
    }

    #[test]
    fn each_language_is_laid_out_by_its_own_rules() {
        let segments = [
            segment(&[(" Hola", 0.0, 0.4), (" a", 0.4, 0.5), (" todos.", 0.5, 1.0)], Some("es")),
            segment(&[("今日", 1.05, 1.4), ("は", 1.4, 1.5), ("いい", 1.5, 1.8), ("天気", 1.8, 2.2), ("です。", 2.2, 2.6)], Some("ja")),
            segment(&[(" Hasta", 5.0, 5.4), (" luego.", 5.4, 5.9)], Some("es")),
        ];
        let captions = format_captions(&segments, "es", 10.0, &CaptionOptions::default()).unwrap();
        let texts: Vec<&str> = captions.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(texts, ["Hola a todos.", "今日はいい天気です。", "Hasta luego."]);
        assert!(captions.windows(2).all(|p| p[0].end <= p[1].start), "{captions:?}");
    }

    #[test]
    fn the_gap_is_kept_between_two_languages() {
        let segments = [
            // Held for the minimum duration, "Hola." would run into the next one.
            segment(&[(" Hola.", 0.4, 0.7)], Some("es")),
            segment(&[("今日は。", 1.0, 1.8)], Some("ja")),
        ];
        let options = CaptionOptions { style: Some(FormatStyle::Film), ..Default::default() };
        let captions = format_captions(&segments, "es", 5.0, &options).unwrap();
        assert!((captions[1].start - captions[0].end - 0.083).abs() < 0.002, "{captions:?}");
    }

    #[test]
    fn a_line_limit_means_the_same_in_every_script() {
        // 42 letters make a line; 42 kanji would be more than two.
        let japanese: Vec<(&str, f64, f64)> = (0..40).map(|i| ("漢", f64::from(i) * 0.1, f64::from(i) * 0.1 + 0.1)).collect();
        let options = CaptionOptions {
            density: Some(TextDensity::Custom),
            max_chars_per_line: Some(42),
            max_lines: Some(1),
            ..Default::default()
        };
        let captions = format_captions(&[segment(&japanese, Some("ja"))], "es", 10.0, &options).unwrap();
        assert!(captions.iter().all(|c| c.text.chars().count() <= 16), "{captions:?}");
    }

    #[test]
    fn the_gap_is_in_frames_when_the_rate_is_known() {
        let segments = [segment(&[(" Hola.", 1.0, 1.5)], Some("es")), segment(&[(" Hello.", 1.5, 2.0)], Some("en"))];
        let rate = FrameRate::FPS_59_94;
        let options = CaptionOptions { style: Some(FormatStyle::Standard), frame_rate: Some(rate), ..Default::default() };
        let captions = format_captions(&segments, "es", 5.0, &options).unwrap();
        assert_eq!(rate.frame_at(captions[1].start) - rate.frame_at(captions[0].end), 2);
    }

    #[test]
    fn text_without_a_language_of_its_own_uses_the_transcripts() {
        let segments = [segment(&[(" Good", 0.0, 0.4), (" morning.", 0.4, 1.0)], None)];
        let captions = format_captions(&segments, "auto", 3.0, &CaptionOptions::default()).unwrap();
        assert_eq!(captions[0].text, "Good morning.");
        assert!(format_captions(&[], "auto", 3.0, &CaptionOptions::default()).unwrap().is_empty());
    }

    #[test]
    fn impossible_timing_is_an_error() {
        let timing = CueTiming { min_duration: Some(5.0), max_duration: Some(1.0), ..Default::default() };
        let segments = [segment(&[(" Hola.", 0.0, 0.9)], None)];
        assert!(format_captions(&segments, "es", 3.0, &CaptionOptions { timing, ..Default::default() }).is_err());
    }
}
