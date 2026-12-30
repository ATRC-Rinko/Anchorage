//! Canonical time primitives for FrameCore.
//!
//! All persisted timeline times are integer [`Tick`] values on a project-level
//! [`Timebase`]. Frame indices, seconds and milliseconds are derived display or
//! integration concerns and are never stored next to tick values.

use std::fmt;
use std::num::NonZeroU32;

use serde::{Deserialize, Serialize};

/// An integer instant or span on the project timeline, measured in ticks.
///
/// A tick is the smallest logical time step. Its duration is defined by the
/// project [`Timebase`]; the same tick value always means the same instant inside
/// one project, regardless of render frame rate.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Tick(u64);

impl Tick {
    /// The zero tick, the start of every timeline.
    pub const ZERO: Self = Self(0);

    /// Creates a tick from an unsigned integer tick count.
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    /// Returns the raw tick count.
    pub const fn get(self) -> u64 {
        self.0
    }

    /// Adds two tick counts, returning `None` on overflow.
    pub const fn checked_add(self, rhs: Self) -> Option<Self> {
        match self.0.checked_add(rhs.0) {
            Some(value) => Some(Self(value)),
            None => None,
        }
    }

    /// Adds two tick counts, saturating at `u64::MAX` on overflow.
    pub const fn saturating_add(self, rhs: Self) -> Self {
        Self(self.0.saturating_add(rhs.0))
    }

    /// Subtracts `rhs`, returning `None` if the result would be negative.
    pub const fn checked_sub(self, rhs: Self) -> Option<Self> {
        match self.0.checked_sub(rhs.0) {
            Some(value) => Some(Self(value)),
            None => None,
        }
    }
}

impl fmt::Display for Tick {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}t", self.0)
    }
}

/// Project-level timebase: how many ticks make up one second and one project frame.
///
/// `ticks_per_second` must be a positive multiple of `frames_per_second`. This
/// guarantees that every project frame boundary lands on an exact tick, so
/// frame snapping never needs rounding or floating-point arithmetic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "TimebaseDef", into = "TimebaseDef")]
pub struct Timebase {
    ticks_per_second: NonZeroU32,
    frames_per_second: NonZeroU32,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TimebaseDef {
    ticks_per_second: NonZeroU32,
    frames_per_second: NonZeroU32,
}

/// The reason a timebase definition was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimebaseError {
    /// `ticks_per_second` was zero.
    ZeroTickRate,
    /// `frames_per_second` was zero.
    ZeroFrameRate,
    /// `ticks_per_second` is not an exact multiple of `frames_per_second`.
    NotFrameAligned {
        /// The rejected tick rate.
        ticks_per_second: u32,
        /// The rejected project frame rate.
        frames_per_second: u32,
    },
}

impl fmt::Display for TimebaseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ZeroTickRate => f.write_str("ticks_per_second must be greater than zero"),
            Self::ZeroFrameRate => f.write_str("frames_per_second must be greater than zero"),
            Self::NotFrameAligned {
                ticks_per_second,
                frames_per_second,
            } => write!(
                f,
                "ticks_per_second ({ticks_per_second}) must be divisible by frames_per_second ({frames_per_second})"
            ),
        }
    }
}

impl std::error::Error for TimebaseError {}

impl Timebase {
    /// Creates a validated timebase.
    ///
    /// # Errors
    ///
    /// Returns [`TimebaseError`] when either rate is zero or the tick rate is not
    /// evenly divisible by the frame rate.
    pub fn new(ticks_per_second: u32, frames_per_second: u32) -> Result<Self, TimebaseError> {
        if ticks_per_second == 0 {
            return Err(TimebaseError::ZeroTickRate);
        }
        if frames_per_second == 0 {
            return Err(TimebaseError::ZeroFrameRate);
        }
        if ticks_per_second % frames_per_second != 0 {
            return Err(TimebaseError::NotFrameAligned {
                ticks_per_second,
                frames_per_second,
            });
        }

        Ok(Self {
            ticks_per_second: NonZeroU32::new(ticks_per_second)
                .ok_or(TimebaseError::ZeroTickRate)?,
            frames_per_second: NonZeroU32::new(frames_per_second)
                .ok_or(TimebaseError::ZeroFrameRate)?,
        })
    }

    /// Returns the number of ticks per second.
    pub const fn ticks_per_second(self) -> u32 {
        self.ticks_per_second.get()
    }

    /// Returns the project frame rate.
    pub const fn frames_per_second(self) -> u32 {
        self.frames_per_second.get()
    }

    /// Returns how many ticks make up one project frame (always non-zero).
    pub const fn ticks_per_frame(self) -> u32 {
        self.ticks_per_second.get() / self.frames_per_second.get()
    }

    /// Converts a zero-based project frame index to its first tick.
    ///
    /// Returns `None` if the multiplication overflows.
    pub const fn tick_of_frame(self, frame_index: u64) -> Option<Tick> {
        let ticks_per_frame = self.ticks_per_frame() as u64;
        match frame_index.checked_mul(ticks_per_frame) {
            Some(value) => Some(Tick(value)),
            None => None,
        }
    }

    /// Returns the zero-based project frame index that contains `tick`.
    pub const fn frame_of_tick(self, tick: Tick) -> u64 {
        tick.0 / (self.ticks_per_frame() as u64)
    }
}

impl TryFrom<TimebaseDef> for Timebase {
    type Error = TimebaseError;

    fn try_from(value: TimebaseDef) -> Result<Self, Self::Error> {
        Self::new(value.ticks_per_second.get(), value.frames_per_second.get())
    }
}

impl From<Timebase> for TimebaseDef {
    fn from(value: Timebase) -> Self {
        Self {
            ticks_per_second: value.ticks_per_second,
            frames_per_second: value.frames_per_second,
        }
    }
}

impl fmt::Display for Timebase {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} ticks/s @ {} fps",
            self.ticks_per_second.get(),
            self.frames_per_second.get()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_between_ticks_and_project_frames() {
        let timebase = Timebase::new(600, 60).unwrap();
        assert_eq!(timebase.ticks_per_frame(), 10);
        assert_eq!(timebase.tick_of_frame(3), Some(Tick::new(30)));
        assert_eq!(timebase.frame_of_tick(Tick::new(35)), 3);
        assert_eq!(timebase.frame_of_tick(Tick::new(39)), 3);
        assert_eq!(timebase.frame_of_tick(Tick::new(40)), 4);
        assert_eq!(timebase.tick_of_frame(u64::MAX), None);
    }

    #[test]
    fn supports_common_frame_rates_with_integer_ticks() {
        for fps in [24, 30, 60, 120] {
            let timebase = Timebase::new(fps * 10, fps).unwrap();
            assert_eq!(timebase.ticks_per_frame(), 10);
            assert_eq!(
                timebase.frame_of_tick(timebase.tick_of_frame(120).unwrap()),
                120
            );
        }
    }

    #[test]
    fn rejects_invalid_timebases() {
        assert_eq!(Timebase::new(0, 60), Err(TimebaseError::ZeroTickRate));
        assert_eq!(Timebase::new(600, 0), Err(TimebaseError::ZeroFrameRate));
        assert_eq!(
            Timebase::new(100, 30),
            Err(TimebaseError::NotFrameAligned {
                ticks_per_second: 100,
                frames_per_second: 30,
            })
        );
    }

    #[test]
    fn validates_timebase_during_deserialization() {
        let valid: Timebase =
            serde_json::from_str(r#"{"ticks_per_second":600,"frames_per_second":60}"#).unwrap();
        assert_eq!(valid.ticks_per_frame(), 10);

        let invalid =
            serde_json::from_str::<Timebase>(r#"{"ticks_per_second":100,"frames_per_second":30}"#);
        let error = invalid.expect_err("misaligned timebase must be rejected");
        assert!(error.to_string().contains("divisible"));
    }

    #[test]
    fn tick_arithmetic_is_checked() {
        assert_eq!(Tick::new(4).checked_add(Tick::new(6)), Some(Tick::new(10)));
        assert_eq!(Tick::new(4).checked_sub(Tick::new(6)), None);
        assert_eq!(Tick::new(u64::MAX).checked_add(Tick::new(1)), None);
        assert_eq!(
            Tick::new(u64::MAX).saturating_add(Tick::new(1)),
            Tick::new(u64::MAX)
        );
    }
}
