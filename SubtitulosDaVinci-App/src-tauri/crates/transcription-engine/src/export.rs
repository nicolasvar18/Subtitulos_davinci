//! SRT and WebVTT files.
//!
//! The app writes these files from TypeScript (`src/lib/srt-utils.ts`), the
//! command line from here. Both follow the rules below and are tested against
//! `scripts/fixtures/subtitle-export.json`:
//!
//! - Times start at zero and are rounded to the nearest millisecond.
//! - Subtitles keep their own times. Ones that touch still touch, short ones
//!   stay short, and only an overlap is cut, where the next one starts.
//! - Empty subtitles are left out and use no number.
//! - Lines end in LF. A blank line would end a subtitle early, so none is kept.

use crate::timebase::FrameRate;
use crate::types::Segment;
use serde::{Deserialize, Serialize};
use std::fmt::Write;

/// One subtitle as it goes into a file. Times are in seconds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FileCue {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

impl From<&Segment> for FileCue {
    fn from(segment: &Segment) -> Self {
        Self { start: segment.start, end: segment.end, text: segment.text.clone() }
    }
}

impl FileCue {
    /// The subtitle with its speaker in front: "Speaker 1: Hello". One with no
    /// known speaker, or no text, stays as it is.
    pub fn with_speaker(segment: &Segment) -> Self {
        let mut cue = Self::from(segment);
        let speaker = segment.speaker_id.as_deref().map(str::trim).filter(|id| !id.is_empty() && *id != "?");
        if let Some(id) = speaker
            && !cue.text.trim().is_empty()
        {
            cue.text = format!("Speaker {id}: {}", cue.text.trim());
        }
        cue
    }
}

/// An SRT file with times from zero.
pub fn to_srt(cues: &[FileCue]) -> String {
    write_srt(&from_zero(cues))
}

/// A WebVTT file with times from zero.
pub fn to_vtt(cues: &[FileCue]) -> String {
    let mut out = String::from("WEBVTT\n");
    for block in from_zero(cues) {
        let text = block.text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        let _ = write!(out, "\n{} --> {}\n{text}\n", clock(block.start_ms, '.'), clock(block.end_ms, '.'));
    }
    out
}

/// An SRT file for Resolve's "Insert Selected Subtitles to Timeline Using
/// Timecode": its times put every subtitle on its exact frame of a timeline
/// whose first frame is `timeline_start`. Cue times count from that frame.
pub fn to_timeline_srt(cues: &[FileCue], rate: FrameRate, timeline_start: i64) -> String {
    let cues = usable(cues);
    let times = cues.iter().map(|cue| (cue.start.max(0.0), cue.end.max(0.0)));
    let spans = rate.timeline_spans(timeline_start, times);
    let blocks: Vec<Block> = cues
        .iter()
        .zip(spans)
        .map(|(cue, (start, end))| Block {
            start_ms: rate.resolve_srt_ms(start),
            end_ms: rate.resolve_srt_ms(end),
            text: cue.text.clone(),
        })
        .collect();
    write_srt(&blocks)
}

/// A subtitle ready to write.
struct Block {
    start_ms: i64,
    end_ms: i64,
    text: String,
}

/// Subtitles that have a place and something to say, with tidy text and an
/// end no earlier than their start.
fn usable(cues: &[FileCue]) -> Vec<FileCue> {
    cues.iter()
        .filter(|cue| cue.start.is_finite() && cue.end.is_finite())
        .map(|cue| FileCue { start: cue.start, end: cue.end.max(cue.start), text: tidy(&cue.text) })
        .filter(|cue| !cue.text.is_empty())
        .collect()
}

/// The text with LF line ends and no blank lines.
fn tidy(text: &str) -> String {
    text.replace("\r\n", "\n")
        .split(['\n', '\r'])
        .map(str::trim_end)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
        .trim_start()
        .to_string()
}

fn from_zero(cues: &[FileCue]) -> Vec<Block> {
    let cues = usable(cues);
    // A file can't hold a time before zero, so a set that starts there moves
    // as a whole and keeps its spacing.
    let zero = cues.iter().map(|cue| cue.start).fold(0.0, f64::min);
    let ms = |seconds: f64| ((seconds - zero) * 1000.0 + 0.5).floor() as i64;
    let mut blocks: Vec<Block> = cues
        .into_iter()
        .map(|cue| Block { start_ms: ms(cue.start), end_ms: ms(cue.end), text: cue.text })
        .collect();
    for index in 1..blocks.len() {
        let next_start = blocks[index].start_ms;
        let block = &mut blocks[index - 1];
        if next_start > block.start_ms {
            block.end_ms = block.end_ms.min(next_start);
        }
    }
    blocks
}

fn write_srt(blocks: &[Block]) -> String {
    let mut out = String::new();
    for (index, block) in blocks.iter().enumerate() {
        if index > 0 {
            out.push('\n');
        }
        let (start, end) = (clock(block.start_ms, ','), clock(block.end_ms, ','));
        let _ = write!(out, "{}\n{start} --> {end}\n{}\n", index + 1, block.text);
    }
    out
}

/// `HH:MM:SS,mmm`, with the mark each format uses before the milliseconds.
fn clock(ms: i64, mark: char) -> String {
    let ms = ms.max(0);
    format!("{:02}:{:02}:{:02}{mark}{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cue(start: f64, end: f64, text: &str) -> FileCue {
        FileCue { start, end, text: text.into() }
    }

    fn segment(text: &str, speaker: Option<&str>) -> Segment {
        Segment { start: 0.0, end: 1.0, text: text.into(), words: None, speaker_id: speaker.map(Into::into), asr: None }
    }

    #[test]
    fn files_match_the_fixture_shared_with_the_app() {
        #[derive(Deserialize)]
        struct Case {
            name: String,
            cues: Vec<FileCue>,
            srt: Vec<String>,
            vtt: Vec<String>,
        }
        #[derive(Deserialize)]
        struct Fixture {
            cases: Vec<Case>,
        }
        let fixture: Fixture =
            serde_json::from_str(include_str!("../../../../scripts/fixtures/subtitle-export.json")).unwrap();
        assert!(fixture.cases.len() >= 10);
        for case in fixture.cases {
            assert_eq!(to_srt(&case.cues), case.srt.join("\n"), "SRT: {}", case.name);
            assert_eq!(to_vtt(&case.cues), case.vtt.join("\n"), "WebVTT: {}", case.name);
        }
    }

    #[test]
    fn unusable_times_are_left_out() {
        let cues = [cue(f64::NAN, 1.0, "a"), cue(0.0, f64::INFINITY, "b"), cue(1.0, 2.0, "c")];
        assert_eq!(to_srt(&cues), "1\n00:00:01,000 --> 00:00:02,000\nc\n");
    }

    #[test]
    fn speaker_labels_skip_unknown_speakers_and_empty_text() {
        for (text, speaker, expected) in [
            (" Hi\nthere", Some("1"), "Speaker 1: Hi\nthere"),
            ("Hi", Some(" host "), "Speaker host: Hi"),
            ("Hi", Some("?"), "Hi"),
            ("Hi", Some("  "), "Hi"),
            ("Hi", None, "Hi"),
            ("  ", Some("1"), "  "),
        ] {
            assert_eq!(FileCue::with_speaker(&segment(text, speaker)).text, expected);
        }
    }

    #[test]
    fn timeline_files_carry_the_times_resolve_places_exactly() {
        // The same cues Resolve put on frames 86448-86472 and 86641-86665 of a
        // 23.976 timeline that starts at 01:00:00:00.
        let rate = FrameRate::FPS_23_976;
        let at = |frame: i64| rate.seconds_at(frame);
        let cues = [cue(at(48), at(72), "one"), cue(at(241), at(265), "two\n\nlines"), cue(at(300), at(320), " ")];
        assert_eq!(
            to_timeline_srt(&cues, rate, 86_400),
            "1\n01:00:05,615 --> 01:00:06,616\none\n\n2\n01:00:13,664 --> 01:00:14,665\ntwo\nlines\n"
        );
        // From 00:00:00:00 at 25 frames a second, a touching pair shares its time.
        let cues = [cue(0.0, 1.0, "a"), cue(1.0, 1.0, "b")];
        assert_eq!(
            to_timeline_srt(&cues, FrameRate::FPS_25, 0),
            "1\n00:00:00,012 --> 00:00:01,012\na\n\n2\n00:00:01,012 --> 00:00:01,052\nb\n"
        );
    }

    #[test]
    fn two_hours_of_timeline_cues_stay_on_their_frames() {
        for (rate, start) in [(FrameRate::FPS_23_976, 86_400), (FrameRate::FPS_29_97, 107_892)] {
            let cues: Vec<FileCue> = (0..2400).map(|i| cue(f64::from(i) * 3.0, f64::from(i) * 3.0 + 2.9, "x")).collect();
            let file = to_timeline_srt(&cues, rate, start);
            let times: Vec<&str> = file.lines().filter(|line| line.contains("-->")).collect();
            assert_eq!(times.len(), cues.len());
            for (line, cue) in times.iter().zip(&cues) {
                // Read a time back the way Resolve does: as real time, down to a frame.
                let frame = |text: &str| {
                    let part = |range: std::ops::Range<usize>| text[range].parse::<f64>().unwrap();
                    let seconds = part(0..2) * 3600.0 + part(3..5) * 60.0 + part(6..8) + part(9..12) / 1000.0;
                    (seconds * f64::from(rate.num()) / f64::from(rate.den())).floor() as i64
                };
                let (from, to) = line.split_once(" --> ").unwrap();
                assert_eq!(frame(from), rate.timeline_frame(start, cue.start), "{line}");
                assert_eq!(frame(to), rate.timeline_frame(start, cue.end), "{line}");
            }
        }
    }
}
