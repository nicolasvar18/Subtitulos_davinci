//! Rational frame rates, frame numbers and timecode.
//!
//! A timeline is made of whole frames, so seconds are turned into a frame
//! number in one step with the exact rate (23.976 is 24000/1001), and lengths
//! are the difference between two frame numbers. Nothing is added up from
//! rounded pieces, which is what keeps a subtitle two hours in on its frame.

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum TimebaseError {
    #[error("{num}/{den} is not a usable frame rate")]
    InvalidRate { num: u32, den: u32 },
    #[error("\"{0}\" is not a timecode at this frame rate")]
    InvalidTimecode(String),
    #[error("drop frame timecode needs a rate of 29.97, 59.94 or 119.88")]
    NoDropFrame,
}

/// Frames per second as an exact fraction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "RawFrameRate")]
pub struct FrameRate {
    num: u32,
    den: u32,
}

#[derive(Deserialize)]
struct RawFrameRate {
    num: u32,
    den: u32,
}

impl TryFrom<RawFrameRate> for FrameRate {
    type Error = TimebaseError;

    fn try_from(raw: RawFrameRate) -> Result<Self, Self::Error> {
        FrameRate::new(raw.num, raw.den)
    }
}

impl FrameRate {
    pub const FPS_23_976: FrameRate = FrameRate { num: 24000, den: 1001 };
    pub const FPS_24: FrameRate = FrameRate { num: 24, den: 1 };
    pub const FPS_25: FrameRate = FrameRate { num: 25, den: 1 };
    pub const FPS_29_97: FrameRate = FrameRate { num: 30000, den: 1001 };
    pub const FPS_30: FrameRate = FrameRate { num: 30, den: 1 };
    pub const FPS_47_952: FrameRate = FrameRate { num: 48000, den: 1001 };
    pub const FPS_48: FrameRate = FrameRate { num: 48, den: 1 };
    pub const FPS_50: FrameRate = FrameRate { num: 50, den: 1 };
    pub const FPS_59_94: FrameRate = FrameRate { num: 60000, den: 1001 };
    pub const FPS_60: FrameRate = FrameRate { num: 60, den: 1 };
    pub const FPS_119_88: FrameRate = FrameRate { num: 120000, den: 1001 };
    pub const FPS_120: FrameRate = FrameRate { num: 120, den: 1 };

    /// `num`/`den` frames per second, between 1 and 1000.
    pub fn new(num: u32, den: u32) -> Result<Self, TimebaseError> {
        if den == 0 || num < den || u64::from(num) > 1000 * u64::from(den) {
            return Err(TimebaseError::InvalidRate { num, den });
        }
        Ok(Self { num, den })
    }

    /// The exact rate behind a decimal one, as Resolve and media files report
    /// it: 23.976 and 23.98 both mean 24000/1001. `None` when it isn't a rate.
    pub fn from_decimal(fps: f64) -> Option<Self> {
        if !fps.is_finite() || !(1.0..=1000.0).contains(&fps) {
            return None;
        }
        let whole = fps.round();
        if (fps - whole).abs() < 0.0005 {
            return Self::new(whole as u32, 1).ok();
        }
        let above = fps.ceil();
        if (fps - above * 1000.0 / 1001.0).abs() < 0.01 {
            return Self::new(above as u32 * 1000, 1001).ok();
        }
        let (mut num, mut den) = ((fps * 1000.0).round() as u32, 1000);
        while den != 0 {
            (num, den) = (den, num % den);
        }
        Self::new((fps * 1000.0).round() as u32 / num, 1000 / num).ok()
    }

    pub fn num(self) -> u32 {
        self.num
    }

    pub fn den(self) -> u32 {
        self.den
    }

    /// Whole frames that timecode counts in a second: 24 for 23.976.
    pub fn nominal(self) -> u32 {
        self.num.div_ceil(self.den)
    }

    /// The nearest frame to a time, counted from the same zero.
    pub fn frame_at(self, seconds: f64) -> i64 {
        (seconds * f64::from(self.num) / f64::from(self.den) + 0.5).floor() as i64
    }

    /// When a frame starts, in seconds.
    pub fn seconds_at(self, frame: i64) -> f64 {
        frame as f64 * f64::from(self.den) / f64::from(self.num)
    }

    /// The timeline frame for a time measured from the start of a timeline
    /// whose first frame is `timeline_start` (86400 for 01:00:00:00 at 24).
    pub fn timeline_frame(self, timeline_start: i64, seconds: f64) -> i64 {
        timeline_start + self.frame_at(seconds)
    }

    /// Timeline frames (start, exclusive end) for times in order. Every item
    /// gets at least one frame and none overlaps the next: one that runs over
    /// the next start is cut there.
    pub fn timeline_spans(
        self,
        timeline_start: i64,
        times: impl IntoIterator<Item = (f64, f64)>,
    ) -> Vec<(i64, i64)> {
        let mut spans: Vec<(i64, i64)> = Vec::new();
        for (start, end) in times {
            let mut first = self.timeline_frame(timeline_start, start);
            if let Some(previous) = spans.last_mut() {
                if first < previous.1 {
                    previous.1 = first.max(previous.0 + 1);
                }
                first = first.max(previous.1);
            }
            spans.push((first, self.timeline_frame(timeline_start, end).max(first + 1)));
        }
        spans
    }

    /// The SRT time, in milliseconds, that Resolve's "using timecode" import
    /// puts on exactly this timeline frame.
    ///
    /// Resolve reads SRT times as real time, not as timecode, so at 23.976 the
    /// frame shown as 01:00:00:00 is at 01:00:03,600. Aiming 0.3 of a frame
    /// past the frame's start keeps millisecond rounding from landing on the
    /// one before. Measured on Resolve 21.0.4 at 23.976, 25, 29.97 and 30.
    pub fn resolve_srt_ms(self, timeline_frame: i64) -> i64 {
        // floor((frame + 0.3) * 1000 * den / num + 0.5), in whole numbers.
        let num = i128::from(self.num);
        let scaled = (10 * i128::from(timeline_frame) + 3) * 100 * i128::from(self.den);
        (2 * scaled + num).div_euclid(2 * num) as i64
    }

    /// Frame numbers skipped each minute, except every tenth, so drop frame
    /// timecode keeps up with the clock. `None` at rates that don't drift.
    fn dropped_per_minute(self) -> Option<i64> {
        let nominal = self.nominal();
        (self.den == 1001 && nominal % 30 == 0).then_some(i64::from(nominal / 15))
    }

    /// A frame number as timecode: `01:00:00:00`, or `01:00:00;00` for drop
    /// frame. Hours keep counting past 24.
    pub fn timecode(self, frame: i64, drop_frame: bool) -> Result<String, TimebaseError> {
        let nominal = i64::from(self.nominal());
        let mut count = frame.abs();
        if drop_frame {
            let dropped = self.dropped_per_minute().ok_or(TimebaseError::NoDropFrame)?;
            let per_minute = nominal * 60 - dropped;
            let per_ten = per_minute * 10 + dropped;
            let (tens, rest) = (count / per_ten, count % per_ten);
            // The first minute of each ten keeps all its frame numbers.
            count += dropped * (9 * tens + (rest - dropped).max(0) / per_minute);
        }
        let seconds = count / nominal;
        Ok(format!(
            "{}{:02}:{:02}:{:02}{}{:02}",
            if frame < 0 { "-" } else { "" },
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60,
            if drop_frame { ';' } else { ':' },
            count % nominal,
        ))
    }

    /// The frame number behind `HH:MM:SS:FF`. A `;` or `.` before the frames
    /// marks drop frame, as does `drop_frame` for text that uses `:` throughout.
    pub fn parse_timecode(self, text: &str, drop_frame: bool) -> Result<i64, TimebaseError> {
        let invalid = || TimebaseError::InvalidTimecode(text.to_string());
        let trimmed = text.trim();
        let drop_frame = drop_frame || trimmed.contains([';', '.']);
        let parts = trimmed
            .split([':', ';', '.'])
            .map(|part| {
                let digits = !part.is_empty() && part.len() <= 3 && part.bytes().all(|b| b.is_ascii_digit());
                digits.then(|| part.parse::<i64>().ok()).flatten().ok_or_else(invalid)
            })
            .collect::<Result<Vec<i64>, _>>()?;
        let [hours, minutes, seconds, frames] = parts[..] else { return Err(invalid()) };
        let nominal = i64::from(self.nominal());
        if minutes > 59 || seconds > 59 || frames >= nominal {
            return Err(invalid());
        }
        let total_minutes = hours * 60 + minutes;
        let count = (total_minutes * 60 + seconds) * nominal + frames;
        if !drop_frame {
            return Ok(count);
        }
        let dropped = self.dropped_per_minute().ok_or(TimebaseError::NoDropFrame)?;
        if seconds == 0 && frames < dropped && minutes % 10 != 0 {
            return Err(invalid());
        }
        Ok(count - dropped * (total_minutes - total_minutes / 10))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [FrameRate; 12] = [
        FrameRate::FPS_23_976,
        FrameRate::FPS_24,
        FrameRate::FPS_25,
        FrameRate::FPS_29_97,
        FrameRate::FPS_30,
        FrameRate::FPS_47_952,
        FrameRate::FPS_48,
        FrameRate::FPS_50,
        FrameRate::FPS_59_94,
        FrameRate::FPS_60,
        FrameRate::FPS_119_88,
        FrameRate::FPS_120,
    ];
    const DROP_FRAME: [FrameRate; 3] = [FrameRate::FPS_29_97, FrameRate::FPS_59_94, FrameRate::FPS_119_88];
    const TWO_HOURS: f64 = 7200.0;

    #[test]
    fn decimal_rates_become_exact_fractions() {
        for (decimal, exact) in [
            (23.976, FrameRate::FPS_23_976),
            (23.98, FrameRate::FPS_23_976),
            (24000.0 / 1001.0, FrameRate::FPS_23_976),
            (24.0, FrameRate::FPS_24),
            (25.0, FrameRate::FPS_25),
            (29.97, FrameRate::FPS_29_97),
            (30.0, FrameRate::FPS_30),
            (47.95, FrameRate::FPS_47_952),
            (47.952, FrameRate::FPS_47_952),
            (48.0, FrameRate::FPS_48),
            (50.0, FrameRate::FPS_50),
            (59.94, FrameRate::FPS_59_94),
            (60.0, FrameRate::FPS_60),
            (119.88, FrameRate::FPS_119_88),
            (120.0, FrameRate::FPS_120),
            (12.5, FrameRate { num: 25, den: 2 }),
        ] {
            assert_eq!(FrameRate::from_decimal(decimal), Some(exact), "{decimal}");
        }
        for bad in [0.0, -24.0, 0.5, 1001.0, f64::NAN, f64::INFINITY] {
            assert_eq!(FrameRate::from_decimal(bad), None, "{bad}");
        }
    }

    #[test]
    fn rates_are_checked_when_read() {
        let bridge = r#"{ "num": 30000, "den": 1001, "dropFrame": true }"#;
        assert_eq!(serde_json::from_str::<FrameRate>(bridge).unwrap(), FrameRate::FPS_29_97);
        assert_eq!(serde_json::to_string(&FrameRate::FPS_25).unwrap(), r#"{"num":25,"den":1}"#);
        for bad in [r#"{"num":24,"den":0}"#, r#"{"num":0,"den":1}"#, r#"{"num":5000,"den":1}"#, r#"{"num":-1,"den":1}"#] {
            assert!(serde_json::from_str::<FrameRate>(bad).is_err(), "{bad}");
        }
        assert_eq!(FrameRate::new(1, 2), Err(TimebaseError::InvalidRate { num: 1, den: 2 }));
    }

    #[test]
    fn every_frame_in_two_hours_survives_a_round_trip() {
        for rate in ALL {
            for frame in 0..=rate.frame_at(TWO_HOURS) {
                assert_eq!(rate.frame_at(rate.seconds_at(frame)), frame, "{rate:?}");
            }
        }
    }

    #[test]
    fn times_never_drift_from_their_frame_in_two_hours() {
        for rate in ALL {
            let half_frame = 0.5 * rate.seconds_at(1);
            for start in [0, 3600 * i64::from(rate.nominal())] {
                // 0.417 s steps drift through every position inside a frame.
                for step in 0..=(TWO_HOURS / 0.417) as i64 {
                    let seconds = step as f64 * 0.417;
                    let placed = rate.seconds_at(rate.timeline_frame(start, seconds) - start);
                    assert!((placed - seconds).abs() <= half_frame + 1e-9, "{rate:?} at {seconds}");
                }
            }
        }
        // Whole-number arithmetic for the same two hours: 7200 * num / den.
        assert_eq!(FrameRate::FPS_23_976.frame_at(TWO_HOURS), 172_627);
        assert_eq!(FrameRate::FPS_24.frame_at(TWO_HOURS), 172_800);
        assert_eq!(FrameRate::FPS_25.frame_at(TWO_HOURS), 180_000);
        assert_eq!(FrameRate::FPS_29_97.frame_at(TWO_HOURS), 215_784);
        assert_eq!(FrameRate::FPS_59_94.frame_at(TWO_HOURS), 431_568);
    }

    #[test]
    fn timelines_start_at_zero_or_one_hour() {
        for (rate, drop_frame, one_hour) in [
            (FrameRate::FPS_23_976, false, 86_400),
            (FrameRate::FPS_24, false, 86_400),
            (FrameRate::FPS_25, false, 90_000),
            (FrameRate::FPS_29_97, false, 108_000),
            (FrameRate::FPS_29_97, true, 107_892),
            (FrameRate::FPS_30, false, 108_000),
            (FrameRate::FPS_47_952, false, 172_800),
            (FrameRate::FPS_48, false, 172_800),
            (FrameRate::FPS_50, false, 180_000),
            (FrameRate::FPS_59_94, false, 216_000),
            (FrameRate::FPS_59_94, true, 215_784),
            (FrameRate::FPS_60, false, 216_000),
        ] {
            let mark = if drop_frame { ';' } else { ':' };
            for (text, frame) in [(format!("00:00:00{mark}00"), 0), (format!("01:00:00{mark}00"), one_hour)] {
                assert_eq!(rate.parse_timecode(&text, drop_frame), Ok(frame), "{rate:?} {text}");
                assert_eq!(rate.timecode(frame, drop_frame), Ok(text));
                // Ten seconds in is the same distance from either start.
                assert_eq!(rate.timeline_frame(frame, 10.0) - frame, rate.frame_at(10.0));
            }
        }
    }

    #[test]
    fn drop_frame_skips_the_right_numbers() {
        let rate = FrameRate::FPS_29_97;
        for (frame, text) in [
            (1799, "00:00:59;29"),
            (1800, "00:01:00;02"),
            (3597, "00:01:59;29"),
            (3598, "00:02:00;02"),
            (17_981, "00:09:59;29"),
            (17_982, "00:10:00;00"),
            (19_781, "00:10:59;29"),
            (19_782, "00:11:00;02"),
            (215_784, "02:00:00;00"),
        ] {
            assert_eq!(rate.timecode(frame, true).unwrap(), text);
            assert_eq!(rate.parse_timecode(text, false), Ok(frame));
        }
        assert_eq!(FrameRate::FPS_59_94.timecode(3600, true).unwrap(), "00:01:00;04");
        assert_eq!(FrameRate::FPS_119_88.timecode(7200, true).unwrap(), "00:01:00;08");
        // Numbers that drop frame timecode never shows.
        assert!(rate.parse_timecode("00:01:00;00", true).is_err());
        assert!(rate.parse_timecode("00:01:00;01", true).is_err());
        assert!(rate.parse_timecode("00:10:00;01", true).is_ok());
    }

    #[test]
    fn drop_frame_keeps_up_with_the_clock() {
        // Two hours of real time are within a frame of 02:00:00;00, and read
        // 7.2 s less without drop frame, though it's the same frame.
        for rate in DROP_FRAME {
            let frame = rate.frame_at(TWO_HOURS);
            let labelled = rate.parse_timecode("02:00:00;00", true).unwrap();
            assert!((frame - labelled).abs() <= 1, "{rate:?}: {frame} is not {labelled}");
            assert!(rate.timecode(frame, false).unwrap().starts_with("01:59:52:"));
        }
    }

    #[test]
    fn timecode_round_trips_at_every_rate() {
        for rate in ALL {
            // Around each start, and every frame of a stretch that crosses
            // ordinary and tenth minutes.
            let minutes = 60 * i64::from(rate.nominal());
            let frames = (0..12 * minutes).chain(60 * minutes - 50..61 * minutes);
            for frame in frames {
                for drop_frame in [false, true] {
                    if drop_frame && !DROP_FRAME.contains(&rate) {
                        assert_eq!(rate.timecode(frame, true), Err(TimebaseError::NoDropFrame));
                        continue;
                    }
                    let text = rate.timecode(frame, drop_frame).unwrap();
                    assert_eq!(rate.parse_timecode(&text, drop_frame), Ok(frame), "{rate:?} {text}");
                }
            }
        }
        assert_eq!(FrameRate::FPS_25.timecode(-26, false).unwrap(), "-00:00:01:01");
    }

    #[test]
    fn malformed_timecode_is_rejected() {
        for bad in ["", "01:00:00", "01:00:00:25", "01:60:00:00", "01:00:60:00", "a:00:00:00", "01:00:00:00:00", "-1:00:00:00", "9999:00:00:00"] {
            assert!(FrameRate::FPS_25.parse_timecode(bad, false).is_err(), "{bad}");
        }
        assert_eq!(FrameRate::FPS_25.parse_timecode("01:00:00;00", false), Err(TimebaseError::NoDropFrame));
    }

    #[test]
    fn srt_times_match_the_cues_resolve_placed() {
        // Cues that landed on their exact frame when imported "using timecode"
        // in Resolve 21.0.4: frames from the timeline start, each 24 long.
        let frames = [48, 241, 1439, 1770, 1800, 1830, 3597];
        for (rate, timeline_start, starts, ends) in [
            (
                FrameRate::FPS_23_976,
                86_400,
                [3_605_615, 3_613_664, 3_663_631, 3_677_436, 3_678_688, 3_679_939, 3_753_637],
                [3_606_616, 3_614_665, 3_664_632, 3_678_437, 3_679_689, 3_680_940, 3_754_638],
            ),
            (
                FrameRate::FPS_29_97,
                107_892,
                [3_601_608, 3_608_048, 3_648_021, 3_659_065, 3_660_066, 3_661_067, 3_720_026],
                [3_602_409, 3_608_849, 3_648_822, 3_659_866, 3_660_867, 3_661_868, 3_720_827],
            ),
        ] {
            for ((frame, start), end) in frames.into_iter().zip(starts).zip(ends) {
                assert_eq!(rate.resolve_srt_ms(timeline_start + frame), start);
                assert_eq!(rate.resolve_srt_ms(timeline_start + frame + 24), end);
            }
        }
    }

    #[test]
    fn srt_times_read_as_real_time_give_back_their_frame() {
        // Resolve floors real time to a frame; a rounded millisecond must not
        // fall short of it, at any rate and over three hours.
        for rate in ALL {
            for start in [0, 3600 * i64::from(rate.nominal())] {
                for frame in (start..start + rate.frame_at(TWO_HOURS)).step_by(7) {
                    let seconds = rate.resolve_srt_ms(frame) as f64 / 1000.0;
                    let read = seconds * f64::from(rate.num) / f64::from(rate.den);
                    assert_eq!(read.floor() as i64, frame, "{rate:?}");
                    assert_eq!(rate.frame_at(seconds), frame, "{rate:?}");
                }
            }
        }
    }

    #[test]
    fn spans_keep_order_and_never_overlap() {
        let rate = FrameRate::FPS_25;
        let spans = rate.timeline_spans(90_000, [(0.0, 1.0), (1.0, 2.0), (1.5, 1.5), (1.51, 3.0), (4.0, 3.0)]);
        assert_eq!(
            spans,
            [
                (90_000, 90_025),
                // Cut where the next one starts.
                (90_025, 90_038),
                // No length of its own, so it gets one frame.
                (90_038, 90_039),
                // Starts on the same frame as the one before, so it waits for it.
                (90_039, 90_075),
                (90_100, 90_101),
            ]
        );
        // Lengths are the difference between rounded ends, so touching times
        // stay touching two hours in.
        let rate = FrameRate::FPS_23_976;
        let times = (0..7200).map(|i| (f64::from(i) * 0.999, f64::from(i + 1) * 0.999));
        let spans = rate.timeline_spans(0, times);
        assert!(spans.windows(2).all(|pair| pair[0].1 == pair[1].0));
        assert_eq!(spans[7199].1, rate.frame_at(7200.0 * 0.999));
    }
}
