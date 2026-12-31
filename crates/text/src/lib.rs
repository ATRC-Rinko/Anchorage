//! Deterministic text clip runtime (task T1.6, acceptance A1.5).
//!
//! A text clip is evaluated purely from its [`TextClip`] data, the project
//! [`Timebase`] and the current integer tick. Text is counted and sliced in
//! Unicode scalar values (`char`), so CJK and Latin text never expose half a
//! code point.
//!
//! # Timing contract
//!
//! For a clip with start `S`, exclusive end `E`, total characters `N`, project
//! tick rate `TPS` and `chars_per_second = CPS`:
//!
//! - `typing_ticks = max(1, ceil(N * TPS / CPS))`;
//! - `leaving_start = E - min(ticks_per_frame, E - S)`;
//! - `Hidden`:   `tick < S` or `tick >= E` (outside the binding interval);
//! - `Entering`: `tick == S` (one tick, zero characters visible);
//! - `Leaving`:  `leaving_start <= tick < E` (takes precedence over Typing/Completed);
//! - `Typing`:   `S < tick < S + 1 + typing_ticks`;
//! - `Completed`:`tick >= S + 1 + typing_ticks` (until `Leaving` or `Hidden`).
//!
//! For `tick > S`, with `elapsed = tick - S - 1`, the number of visible
//! characters is `min(N, floor(N * elapsed / typing_ticks))`. At the tick where
//! `elapsed == typing_ticks` the full text is visible and the state is
//! `Completed`. The binding end is exclusive: at `tick == E` the clip is
//! `Hidden` again.

#![forbid(unsafe_code)]

use framecore_core::{ClipId, TextClip, Tick, Timebase};
use serde::{Deserialize, Serialize};

/// Presentation state of a text clip at a tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextState {
    /// Outside the clip's `[start, end)` interval; nothing is shown.
    Hidden,
    /// First tick of the clip; the box appears with no characters yet.
    Entering,
    /// Typewriter output is in progress.
    Typing,
    /// All characters are visible; waiting for the next phase or tick.
    Completed,
    /// Final leaving window before the binding ends.
    Leaving,
}

/// Immutable input to the renderer's text layer for one tick.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextSample {
    /// Text clip identifier.
    pub clip_id: ClipId,
    /// State at the sampled tick.
    pub state: TextState,
    /// Visible character count (`0` when hidden).
    pub visible_chars: u64,
    /// Total character count of the clip content.
    pub total_chars: u64,
    /// Visible prefix, valid UTF-8 and never split inside a code point.
    pub visible_text: String,
    /// Optional speaker key.
    pub speaker: Option<String>,
}

/// A text clip compiled for deterministic tick-based sampling.
#[derive(Debug, Clone)]
pub struct TextRuntime {
    clip: TextClip,
    chars: Vec<char>,
    typing_ticks: u64,
    leaving_ticks: u64,
}

impl TextRuntime {
    /// Compiles `clip` against the project timebase.
    pub fn new(clip: TextClip, timebase: Timebase) -> Self {
        let chars: Vec<char> = clip.content.chars().collect();
        let total_chars = chars.len() as u64;
        let ticks_per_second = f64::from(timebase.ticks_per_second());
        let chars_per_second = f64::from(clip.chars_per_second);
        let estimated = if chars_per_second > 0.0 {
            (total_chars as f64 * ticks_per_second / chars_per_second).ceil()
        } else {
            1.0
        };
        let typing_ticks = if estimated.is_finite() && estimated >= 1.0 {
            estimated as u64
        } else {
            1
        };
        let duration = clip.end.get().saturating_sub(clip.start.get());
        let leaving_ticks = u64::from(timebase.ticks_per_frame()).min(duration);

        Self {
            clip,
            chars,
            typing_ticks,
            leaving_ticks,
        }
    }

    /// Returns the underlying text clip.
    pub fn clip(&self) -> &TextClip {
        &self.clip
    }

    /// Returns the number of ticks the typewriter phase takes.
    pub fn typing_ticks(&self) -> u64 {
        self.typing_ticks
    }

    /// Returns the number of ticks reserved for the leaving window.
    pub fn leaving_ticks(&self) -> u64 {
        self.leaving_ticks
    }

    /// Returns the total number of Unicode scalar values in the content.
    pub fn total_chars(&self) -> u64 {
        self.chars.len() as u64
    }

    /// Evaluates the text clip at `tick`.
    pub fn sample(&self, tick: Tick) -> TextSample {
        let total_chars = self.total_chars();
        let state = self.state_at(tick);
        let visible_chars = self.visible_chars_at(tick);
        let visible_text = self.chars.iter().take(visible_chars as usize).collect();

        TextSample {
            clip_id: self.clip.id.clone(),
            state,
            visible_chars,
            total_chars,
            visible_text,
            speaker: self.clip.speaker.clone(),
        }
    }

    /// Returns only the state at `tick`.
    pub fn state_at(&self, tick: Tick) -> TextState {
        if tick < self.clip.start || tick >= self.clip.end {
            return TextState::Hidden;
        }
        let local = tick.get() - self.clip.start.get();
        if local == 0 {
            return TextState::Entering;
        }
        let leaving_start = self.clip.end.get().saturating_sub(self.leaving_ticks);
        if tick.get() >= leaving_start {
            return TextState::Leaving;
        }
        if local < 1 + self.typing_ticks {
            TextState::Typing
        } else {
            TextState::Completed
        }
    }

    /// Returns the visible UTF-8 prefix at `tick`.
    pub fn visible_text_at(&self, tick: Tick) -> String {
        let count = self.visible_chars_at(tick) as usize;
        self.chars.iter().take(count).collect()
    }

    /// Returns the number of visible characters at `tick`.
    pub fn visible_chars_at(&self, tick: Tick) -> u64 {
        if tick < self.clip.start || tick >= self.clip.end {
            return 0;
        }
        let local = tick.get() - self.clip.start.get();
        if local == 0 {
            return 0;
        }
        let elapsed = local - 1;
        let total_chars = self.total_chars();
        let revealed =
            (u128::from(total_chars) * u128::from(elapsed)) / u128::from(self.typing_ticks.max(1));
        u64::try_from(revealed).unwrap_or(u64::MAX).min(total_chars)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(start: u64, end: u64) -> TextClip {
        TextClip {
            id: ClipId::new("clip.dialogue").unwrap(),
            start: Tick::new(start),
            end: Tick::new(end),
            speaker: Some("heroine".to_string()),
            content: "你好，世界！Hello".to_string(),
            chars_per_second: 12.0,
        }
    }

    fn timebase() -> Timebase {
        Timebase::new(600, 60).unwrap()
    }

    #[test]
    fn tracks_unicode_scalar_count_and_prefixes() {
        let runtime = TextRuntime::new(clip(600, 1500), timebase());
        assert_eq!(runtime.total_chars(), 11);
        assert_eq!(runtime.typing_ticks(), 550);
        assert_eq!(runtime.leaving_ticks(), 10);

        let full = runtime.sample(Tick::new(1200));
        assert_eq!(full.state, TextState::Completed);
        assert_eq!(full.visible_chars, 11);
        assert_eq!(full.visible_text, "你好，世界！Hello");
        assert_eq!(full.speaker.as_deref(), Some("heroine"));

        let expected: Vec<char> = "你好，世界！Hello".chars().collect();
        for tick in 600..1500 {
            let sample = runtime.sample(Tick::new(tick));
            assert_eq!(
                sample.visible_text.chars().count() as u64,
                sample.visible_chars
            );
            assert_eq!(
                sample.visible_text,
                expected
                    .iter()
                    .take(sample.visible_chars as usize)
                    .collect::<String>()
            );
        }
    }

    #[test]
    fn state_boundaries_follow_the_contract() {
        let runtime = TextRuntime::new(clip(600, 1500), timebase());
        assert_eq!(runtime.state_at(Tick::new(599)), TextState::Hidden);
        assert_eq!(runtime.state_at(Tick::new(600)), TextState::Entering);
        assert_eq!(runtime.state_at(Tick::new(601)), TextState::Typing);
        assert_eq!(runtime.state_at(Tick::new(1150)), TextState::Typing);
        assert_eq!(runtime.state_at(Tick::new(1151)), TextState::Completed);
        assert_eq!(runtime.state_at(Tick::new(1489)), TextState::Completed);
        assert_eq!(runtime.state_at(Tick::new(1490)), TextState::Leaving);
        assert_eq!(runtime.state_at(Tick::new(1499)), TextState::Leaving);
        assert_eq!(runtime.state_at(Tick::new(1500)), TextState::Hidden);

        assert_eq!(runtime.visible_text_at(Tick::new(600)), "");
        assert_eq!(runtime.visible_text_at(Tick::new(1500)), "");
    }

    #[test]
    fn typing_prefix_advances_proportionally_and_completes() {
        let runtime = TextRuntime::new(clip(600, 1500), timebase());
        assert_eq!(runtime.visible_chars_at(Tick::new(601)), 0);
        assert_eq!(runtime.visible_chars_at(Tick::new(650)), 0);
        assert_eq!(runtime.visible_chars_at(Tick::new(651)), 1);
        assert_eq!(runtime.visible_text_at(Tick::new(651)), "你");
        assert_eq!(runtime.visible_chars_at(Tick::new(701)), 2);
        assert_eq!(runtime.visible_text_at(Tick::new(701)), "你好");
        assert_eq!(runtime.visible_chars_at(Tick::new(1150)), 10);
        assert_eq!(runtime.visible_chars_at(Tick::new(1151)), 11);
        assert_eq!(
            runtime.visible_text_at(Tick::new(1151)),
            "你好，世界！Hello"
        );
    }

    #[test]
    fn short_clip_reserves_duration_for_leaving() {
        let mut short = clip(100, 105);
        short.chars_per_second = 120.0;
        let runtime = TextRuntime::new(short, timebase());
        assert_eq!(runtime.leaving_ticks(), 5);
        assert_eq!(runtime.state_at(Tick::new(100)), TextState::Entering);
        assert_eq!(runtime.state_at(Tick::new(101)), TextState::Leaving);
        assert_eq!(runtime.state_at(Tick::new(105)), TextState::Hidden);
    }

    #[test]
    fn sample_roundtrips_through_json() {
        let runtime = TextRuntime::new(clip(600, 1500), timebase());
        let sample = runtime.sample(Tick::new(701));
        let json = serde_json::to_string(&sample).unwrap();
        let reparsed: TextSample = serde_json::from_str(&json).unwrap();
        assert_eq!(reparsed, sample);
    }
}
