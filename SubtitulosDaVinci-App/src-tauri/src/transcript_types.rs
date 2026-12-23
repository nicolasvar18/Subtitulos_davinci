use serde::{Deserialize, Serialize};
use transcription_engine::auto::{DetectedLanguage, ReviewSpan};

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct WordTimestamp {
    pub word: String,
    pub start: f64,
    pub end: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub probability: Option<f32>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Segment {
    pub start: f64,
    pub end: f64,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speaker_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub words: Option<Vec<WordTimestamp>>,
    /// How the text was recognised (automatic model only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asr: Option<transcription_engine::SegmentAsr>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ColorModifier {
    pub enabled: bool,
    pub color: String,
}

impl Default for ColorModifier {
    fn default() -> Self {
        ColorModifier {
            enabled: false,
            color: String::new(),
        }
    }
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Sample {
    pub start: f64,
    pub end: f64,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Speaker {
    pub name: String,
    pub fill: ColorModifier,
    pub outline: ColorModifier,
    pub border: ColorModifier,
    pub sample: Sample,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Transcript {
    pub processing_time_sec: u64,
    pub language: String,
    /// End of the decoded audio in the same timeline coordinates as the cues.
    #[serde(rename = "mediaEnd", skip_serializing_if = "Option::is_none")]
    pub media_end: Option<f64>,
    /// Fully-formatted segments ready for display (structural line wrapping +
    /// content formatting: case, punctuation removal, censoring).
    pub segments: Vec<Segment>,
    /// Raw engine-output segments (post-translation) with untouched word data.
    /// Used as the source for reformatting: the frontend can invoke
    /// `reformat_subtitles` with new settings to regenerate `segments` without
    /// re-transcribing.
    #[serde(rename = "originalSegments")]
    pub original_segments: Vec<Segment>,
    pub speakers: Vec<Speaker>,
    /// `unsupported_pair` when a translation was asked for that the model can't
    /// do; the segments are then in the language that was spoken.
    #[serde(
        rename = "translationError",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub translation_error: Option<String>,
    /// The languages heard, most speech first (automatic model only).
    #[serde(rename = "detectedLanguages", default)]
    pub detected_languages: Vec<DetectedLanguage>,
    /// Speech nobody could write, for a person to look at.
    #[serde(rename = "reviewSpans", default)]
    pub review_spans: Vec<ReviewSpan>,
    /// Codes of what went differently than asked for.
    #[serde(default)]
    pub warnings: Vec<String>,
    /// The audio that was transcribed, as 16 kHz mono WAV. It is there until the
    /// app closes.
    #[serde(rename = "audioPath", default, skip_serializing_if = "Option::is_none")]
    pub audio_path: Option<String>,
}

/// What transcribing a section again gives. The times are the transcript's.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SectionTranscript {
    pub segments: Vec<Segment>,
    pub original_segments: Vec<Segment>,
    pub detected_languages: Vec<DetectedLanguage>,
    pub review_spans: Vec<ReviewSpan>,
    pub warnings: Vec<String>,
}
