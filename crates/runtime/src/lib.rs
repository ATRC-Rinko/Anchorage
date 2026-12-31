//! Deterministic frame scheduler and playback state machine.
//!
//! The scheduler owns one [`Frame`] and advances its logical time only by
//! explicit integer tick steps. It never reads the wall clock, so the same
//! initial project and the same sequence of calls always produce the same
//! tick, state and event trace (task T1.3, acceptance A1.6).
//!
//! # State machine
//!
//! ```text
//! Paused --play--> Playing --duration reached--> Completed          (ExitTrigger::Time)
//!    ^                |                              ^
//!    +----pause-------+                              |
//!                                      WaitingInput -+--confirm_input
//!                                      WaitingSignal -+--matching signal
//! ```
//!
//! Reaching the frame duration resolves the configured [`ExitTrigger`]:
//! - [`ExitTrigger::Time`] completes immediately;
//! - [`ExitTrigger::WaitForInput`] waits for [`FrameScheduler::confirm_input`];
//! - [`ExitTrigger::Signal`] waits until a signal with the configured name has
//!   been received (a matching signal received earlier in the frame counts).
//!
//! [`FrameScheduler::step_frame`] advances one configured frame step while
//! paused. [`FrameScheduler::seek`] jumps to any tick in `[0, duration]` and
//! leaves the scheduler paused at that tick.

#![forbid(unsafe_code)]

pub mod presentation;

use std::fmt;

use framecore_core::{Frame, FrameId, MarkerId, Tick, Timebase};
use serde::{Deserialize, Serialize};

pub use presentation::{FramePresentation, FrameSession, RuntimeSnapshot};

/// What causes a frame that has reached its duration to leave the frame.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ExitTrigger {
    /// Complete as soon as the logical tick reaches the frame duration.
    #[default]
    Time,
    /// Stay in [`PlaybackState::WaitingInput`] until input is confirmed.
    WaitForInput,
    /// Stay in [`PlaybackState::WaitingSignal`] until a matching signal arrives.
    Signal {
        /// Required signal name.
        name: String,
    },
}

/// Coarse playback state of a [`FrameScheduler`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaybackState {
    /// Time is frozen; playback can start or step one frame.
    Paused,
    /// Time advances only through explicit `advance_ticks` calls.
    Playing,
    /// The frame reached its duration and waits for confirmed input.
    WaitingInput,
    /// The frame reached its duration and waits for a named signal.
    WaitingSignal,
    /// The frame has left; no further time advances are accepted.
    Completed,
}

/// Deterministic event log entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SchedulerEvent {
    /// The scheduler was created for a frame.
    FrameEntered {
        /// Frame identifier.
        frame: FrameId,
        /// Frame duration in ticks.
        duration: Tick,
    },
    /// Playback transitioned from paused to playing.
    PlaybackStarted,
    /// Playback transitioned from playing to paused.
    Paused,
    /// A single frame step was performed while paused.
    Stepped {
        /// Tick before the step.
        from: Tick,
        /// Tick after the step.
        to: Tick,
    },
    /// Explicit playback time advanced.
    Advanced {
        /// Tick before advancing.
        from: Tick,
        /// Tick after advancing.
        to: Tick,
    },
    /// A marker was crossed by forward time movement.
    MarkerTriggered {
        /// Marker identifier.
        marker: MarkerId,
        /// Marker position within the frame.
        at: Tick,
    },
    /// The playhead was moved explicitly.
    Sought {
        /// Tick before seeking.
        from: Tick,
        /// Requested destination tick.
        to: Tick,
    },
    /// The frame reached its duration and started waiting for input.
    WaitingForInput {
        /// Tick at which the wait started.
        at: Tick,
    },
    /// The frame reached its duration and started waiting for a signal.
    WaitingForSignal {
        /// Tick at which the wait started.
        at: Tick,
        /// Required signal name.
        signal: String,
    },
    /// A signal was delivered to the scheduler.
    SignalReceived {
        /// Delivered signal name.
        name: String,
    },
    /// Input was confirmed while waiting for input.
    InputConfirmed,
    /// The frame left and playback completed.
    FrameCompleted {
        /// Tick at which the frame left.
        at: Tick,
    },
}

/// Errors returned by scheduler operations that are invalid in the current state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SchedulerError {
    /// `seek` was called with a tick beyond the frame duration.
    SeekOutOfRange {
        /// Requested tick.
        tick: Tick,
        /// Frame duration.
        duration: Tick,
    },
    /// The operation is not allowed in the current playback state.
    InvalidState {
        /// Current state.
        state: PlaybackState,
        /// Operation that was attempted.
        operation: &'static str,
    },
}

impl fmt::Display for SchedulerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SeekOutOfRange { tick, duration } => {
                write!(f, "seek target {tick} is outside [0, {duration}]")
            }
            Self::InvalidState { state, operation } => {
                write!(
                    f,
                    "operation `{operation}` is not allowed in state {state:?}"
                )
            }
        }
    }
}

impl std::error::Error for SchedulerError {}

/// Deterministic frame scheduler for one logical [`Frame`].
#[derive(Debug, Clone)]
pub struct FrameScheduler {
    frame: Frame,
    step_ticks: u32,
    exit_trigger: ExitTrigger,
    state: PlaybackState,
    tick: Tick,
    matching_signal_received: bool,
    events: Vec<SchedulerEvent>,
}

impl FrameScheduler {
    /// Creates a paused scheduler at tick 0 for `frame`.
    ///
    /// One frame step equals `timebase.ticks_per_frame()`; this value is fixed
    /// by the project timebase and does not depend on the host display rate.
    pub fn new(frame: Frame, timebase: Timebase, exit_trigger: ExitTrigger) -> Self {
        let duration = frame.duration;
        let frame_id = frame.id.clone();
        Self {
            frame,
            step_ticks: timebase.ticks_per_frame(),
            exit_trigger,
            state: PlaybackState::Paused,
            tick: Tick::ZERO,
            matching_signal_received: false,
            events: vec![SchedulerEvent::FrameEntered {
                frame: frame_id,
                duration,
            }],
        }
    }

    /// Returns the scheduled frame.
    pub fn frame(&self) -> &Frame {
        &self.frame
    }

    /// Returns the current playback state.
    pub fn state(&self) -> PlaybackState {
        self.state
    }

    /// Returns the current frame-relative logical tick.
    pub fn tick(&self) -> Tick {
        self.tick
    }

    /// Returns the frame duration in ticks.
    pub fn duration(&self) -> Tick {
        self.frame.duration
    }

    /// Returns the configured logical frame-step size in ticks.
    pub fn step_ticks(&self) -> u32 {
        self.step_ticks
    }

    /// Returns the configured exit trigger.
    pub fn exit_trigger(&self) -> &ExitTrigger {
        &self.exit_trigger
    }

    /// Returns the complete event trace in emission order.
    pub fn events(&self) -> &[SchedulerEvent] {
        &self.events
    }

    /// Starts or resumes playback from [`PlaybackState::Paused`].
    ///
    /// # Errors
    ///
    /// Returns [`SchedulerError::InvalidState`] unless the scheduler is paused.
    pub fn play(&mut self) -> Result<(), SchedulerError> {
        if self.state != PlaybackState::Paused {
            return Err(SchedulerError::InvalidState {
                state: self.state,
                operation: "play",
            });
        }
        self.state = PlaybackState::Playing;
        self.events.push(SchedulerEvent::PlaybackStarted);
        if self.tick >= self.frame.duration {
            self.resolve_end();
        }
        Ok(())
    }

    /// Pauses active playback.
    ///
    /// # Errors
    ///
    /// Returns [`SchedulerError::InvalidState`] unless the scheduler is playing.
    pub fn pause(&mut self) -> Result<(), SchedulerError> {
        if self.state != PlaybackState::Playing {
            return Err(SchedulerError::InvalidState {
                state: self.state,
                operation: "pause",
            });
        }
        self.state = PlaybackState::Paused;
        self.events.push(SchedulerEvent::Paused);
        Ok(())
    }

    /// Advances one configured frame step while paused.
    ///
    /// The step is clamped to the frame duration. If the frame end is reached,
    /// the configured exit trigger is evaluated.
    ///
    /// # Errors
    ///
    /// Returns [`SchedulerError::InvalidState`] unless the scheduler is paused.
    pub fn step_frame(&mut self) -> Result<Tick, SchedulerError> {
        if self.state != PlaybackState::Paused {
            return Err(SchedulerError::InvalidState {
                state: self.state,
                operation: "step_frame",
            });
        }
        let from = self.tick;
        let remaining = self.frame.duration.get().saturating_sub(from.get());
        let delta = u64::from(self.step_ticks).min(remaining);
        let to = Tick::new(from.get() + delta);
        self.events.push(SchedulerEvent::Stepped { from, to });
        if to > from {
            self.emit_markers(from, to);
        }
        self.tick = to;
        if self.tick >= self.frame.duration {
            self.resolve_end();
        }
        Ok(self.tick)
    }

    /// Advances logical time by `delta` ticks while playing.
    ///
    /// In paused and waiting/completed states time does not move and the
    /// current tick is returned unchanged. Delta is clamped to the frame
    /// duration.
    pub fn advance_ticks(&mut self, delta: u64) -> Tick {
        if self.state != PlaybackState::Playing || delta == 0 {
            return self.tick;
        }
        let from = self.tick;
        let target = Tick::new(
            from.get()
                .saturating_add(delta)
                .min(self.frame.duration.get()),
        );
        if target > from {
            self.events
                .push(SchedulerEvent::Advanced { from, to: target });
            self.emit_markers(from, target);
            self.tick = target;
        }
        if self.tick >= self.frame.duration {
            self.resolve_end();
        }
        self.tick
    }

    /// Moves the playhead to `tick` and leaves the scheduler paused.
    ///
    /// Seeking itself does not emit marker events; markers fire when forward
    /// time movement (`step_frame` or `advance_ticks`) crosses them. A pending
    /// signal match is cleared.
    ///
    /// # Errors
    ///
    /// Returns [`SchedulerError::SeekOutOfRange`] when `tick > duration`.
    pub fn seek(&mut self, tick: Tick) -> Result<(), SchedulerError> {
        if tick > self.frame.duration {
            return Err(SchedulerError::SeekOutOfRange {
                tick,
                duration: self.frame.duration,
            });
        }
        let from = self.tick;
        self.tick = tick;
        self.state = PlaybackState::Paused;
        self.matching_signal_received = false;
        self.events.push(SchedulerEvent::Sought { from, to: tick });
        Ok(())
    }

    /// Confirms input while waiting at the frame end, completing the frame.
    ///
    /// # Errors
    ///
    /// Returns [`SchedulerError::InvalidState`] unless waiting for input.
    pub fn confirm_input(&mut self) -> Result<(), SchedulerError> {
        if self.state != PlaybackState::WaitingInput {
            return Err(SchedulerError::InvalidState {
                state: self.state,
                operation: "confirm_input",
            });
        }
        self.events.push(SchedulerEvent::InputConfirmed);
        self.complete();
        Ok(())
    }

    /// Delivers a named signal to the scheduler.
    ///
    /// The signal is always recorded. If the scheduler is waiting for a signal
    /// with the same name, or if playback is still running and the configured
    /// exit trigger is a matching signal, the match is remembered and the frame
    /// completes (immediately when waiting, at the frame duration when still
    /// playing).
    pub fn signal(&mut self, name: impl Into<String>) {
        let name = name.into();
        self.events
            .push(SchedulerEvent::SignalReceived { name: name.clone() });
        if let ExitTrigger::Signal { name: expected } = &self.exit_trigger {
            if *expected == name {
                self.matching_signal_received = true;
                if self.state == PlaybackState::WaitingSignal {
                    self.complete();
                }
            }
        }
    }

    fn emit_markers(&mut self, from: Tick, to: Tick) {
        let mut triggered: Vec<(Tick, &MarkerId)> = self
            .frame
            .markers
            .iter()
            .filter(|marker| marker.at >= from && marker.at < to)
            .map(|marker| (marker.at, &marker.id))
            .collect();
        triggered.sort_by(|left, right| left.0.cmp(&right.0).then(left.1.cmp(right.1)));
        for (at, marker) in triggered {
            self.events.push(SchedulerEvent::MarkerTriggered {
                marker: marker.clone(),
                at,
            });
        }
    }

    fn resolve_end(&mut self) {
        match &self.exit_trigger {
            ExitTrigger::Time => self.complete(),
            ExitTrigger::WaitForInput => {
                self.state = PlaybackState::WaitingInput;
                self.events
                    .push(SchedulerEvent::WaitingForInput { at: self.tick });
            }
            ExitTrigger::Signal { name } => {
                if self.matching_signal_received {
                    self.complete();
                } else {
                    let signal = name.clone();
                    self.state = PlaybackState::WaitingSignal;
                    self.events.push(SchedulerEvent::WaitingForSignal {
                        at: self.tick,
                        signal,
                    });
                }
            }
        }
    }

    fn complete(&mut self) {
        self.state = PlaybackState::Completed;
        self.events
            .push(SchedulerEvent::FrameCompleted { at: self.tick });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use framecore_core::{FrameId, MarkerId};

    fn frame(duration: u64) -> Frame {
        Frame {
            id: FrameId::new("frame.test").unwrap(),
            name: "Test".to_string(),
            duration: Tick::new(duration),
            tracks: Vec::new(),
            markers: Vec::new(),
        }
    }

    fn timebase() -> Timebase {
        Timebase::new(600, 60).unwrap()
    }

    #[test]
    fn starts_paused_at_zero_with_entered_event() {
        let scheduler = FrameScheduler::new(frame(100), timebase(), ExitTrigger::Time);
        assert_eq!(scheduler.state(), PlaybackState::Paused);
        assert_eq!(scheduler.tick(), Tick::ZERO);
        assert_eq!(scheduler.step_ticks(), 10);
        assert_eq!(scheduler.events().len(), 1);
        assert!(matches!(
            scheduler.events()[0],
            SchedulerEvent::FrameEntered { .. }
        ));
    }

    #[test]
    fn paused_time_does_not_advance() {
        let mut scheduler = FrameScheduler::new(frame(100), timebase(), ExitTrigger::Time);
        assert_eq!(scheduler.advance_ticks(50), Tick::ZERO);
        assert_eq!(scheduler.tick(), Tick::ZERO);
        assert!(matches!(
            scheduler.pause(),
            Err(SchedulerError::InvalidState { .. })
        ));
    }

    #[test]
    fn play_advance_and_complete_at_duration() {
        let mut scheduler = FrameScheduler::new(frame(100), timebase(), ExitTrigger::Time);
        scheduler.play().unwrap();
        assert_eq!(scheduler.state(), PlaybackState::Playing);
        assert_eq!(scheduler.advance_ticks(35), Tick::new(35));
        assert_eq!(scheduler.advance_ticks(500), Tick::new(100));
        assert_eq!(scheduler.state(), PlaybackState::Completed);
        assert!(matches!(
            scheduler.events().last(),
            Some(SchedulerEvent::FrameCompleted { at }) if *at == Tick::new(100)
        ));
        assert!(matches!(
            scheduler.play(),
            Err(SchedulerError::InvalidState { .. })
        ));
    }

    #[test]
    fn step_frame_advances_configured_step_and_clamps_to_duration() {
        let mut scheduler = FrameScheduler::new(frame(25), timebase(), ExitTrigger::Time);
        assert_eq!(scheduler.step_frame().unwrap(), Tick::new(10));
        assert_eq!(scheduler.state(), PlaybackState::Paused);
        assert_eq!(scheduler.step_frame().unwrap(), Tick::new(20));
        assert_eq!(scheduler.step_frame().unwrap(), Tick::new(25));
        assert_eq!(scheduler.state(), PlaybackState::Completed);
    }

    #[test]
    fn markers_fire_once_when_crossed() {
        let mut scheduler = FrameScheduler::new(frame(100), timebase(), ExitTrigger::Time);
        scheduler.frame.markers.push(framecore_core::Marker {
            id: MarkerId::new("marker.zero").unwrap(),
            name: "Zero".to_string(),
            at: Tick::ZERO,
        });
        scheduler.frame.markers.push(framecore_core::Marker {
            id: MarkerId::new("marker.mid").unwrap(),
            name: "Mid".to_string(),
            at: Tick::new(50),
        });
        scheduler.play().unwrap();
        scheduler.advance_ticks(50);
        scheduler.advance_ticks(10);
        scheduler.advance_ticks(40);
        let markers: Vec<&MarkerId> = scheduler
            .events()
            .iter()
            .filter_map(|event| match event {
                SchedulerEvent::MarkerTriggered { marker, .. } => Some(marker),
                _ => None,
            })
            .collect();
        assert_eq!(markers.len(), 2);
        assert_eq!(markers[0].as_str(), "marker.zero");
        assert_eq!(markers[1].as_str(), "marker.mid");
    }

    #[test]
    fn seek_then_play_matches_continuous_playback() {
        let mut continuous = FrameScheduler::new(frame(100), timebase(), ExitTrigger::Time);
        continuous.play().unwrap();
        continuous.advance_ticks(60);

        let mut sought = FrameScheduler::new(frame(100), timebase(), ExitTrigger::Time);
        sought.seek(Tick::new(40)).unwrap();
        assert_eq!(sought.state(), PlaybackState::Paused);
        sought.play().unwrap();
        sought.advance_ticks(20);

        assert_eq!(continuous.tick(), sought.tick());
        assert_eq!(continuous.state(), sought.state());

        assert!(sought.seek(Tick::new(101)).is_err());
    }

    #[test]
    fn wait_for_input_exit_trigger() {
        let mut scheduler = FrameScheduler::new(frame(20), timebase(), ExitTrigger::WaitForInput);
        scheduler.play().unwrap();
        scheduler.advance_ticks(30);
        assert_eq!(scheduler.state(), PlaybackState::WaitingInput);
        assert_eq!(scheduler.tick(), Tick::new(20));
        assert_eq!(scheduler.advance_ticks(5), Tick::new(20));
        scheduler.confirm_input().unwrap();
        assert_eq!(scheduler.state(), PlaybackState::Completed);
        assert!(matches!(
            scheduler.confirm_input(),
            Err(SchedulerError::InvalidState { .. })
        ));
    }

    #[test]
    fn signal_exit_trigger_waits_and_accepts_early_match() {
        let trigger = ExitTrigger::Signal {
            name: "next".to_string(),
        };
        let mut scheduler = FrameScheduler::new(frame(20), timebase(), trigger.clone());
        scheduler.play().unwrap();
        scheduler.advance_ticks(30);
        assert_eq!(scheduler.state(), PlaybackState::WaitingSignal);
        scheduler.signal("other");
        assert_eq!(scheduler.state(), PlaybackState::WaitingSignal);
        scheduler.signal("next");
        assert_eq!(scheduler.state(), PlaybackState::Completed);

        let mut early = FrameScheduler::new(frame(20), timebase(), trigger);
        early.play().unwrap();
        early.signal("next");
        early.advance_ticks(30);
        assert_eq!(early.state(), PlaybackState::Completed);
    }

    #[test]
    fn identical_scripts_produce_identical_traces() {
        fn run() -> FrameScheduler {
            let mut scheduler = FrameScheduler::new(frame(100), timebase(), ExitTrigger::Time);
            scheduler.seek(Tick::new(15)).unwrap();
            scheduler.play().unwrap();
            scheduler.advance_ticks(25);
            scheduler.pause().unwrap();
            scheduler.step_frame().unwrap();
            scheduler.play().unwrap();
            scheduler.advance_ticks(100);
            scheduler
        }
        assert_eq!(run().events(), run().events());
        assert_eq!(run().tick(), run().tick());
        assert_eq!(run().state(), run().state());
    }
}
