//! Shared headless presentation snapshot for preview, runtime and tests.
//!
//! [`FramePresentation`] compiles the frame's text clips once and evaluates a
//! complete [`RuntimeSnapshot`] at any integer tick using the same animation
//! evaluator and text runtime that a GPU renderer or editor preview consumes.
//! [`FrameSession`] couples that presentation with [`FrameScheduler`] so
//! playback control and scene state cannot diverge.

use framecore_animation::{EvaluatedVisual, evaluate_frame};
use framecore_core::{Clip, Frame, Tick, Timebase};
use framecore_text::{TextRuntime, TextSample};
use serde::{Deserialize, Serialize};

use crate::{ExitTrigger, FrameScheduler};

/// Complete logical scene state for one frame at one tick.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RuntimeSnapshot {
    /// Frame-relative tick.
    pub tick: Tick,
    /// Active visual bindings in deterministic draw order.
    pub visuals: Vec<EvaluatedVisual>,
    /// Every text clip of the frame in track/clip declaration order, including
    /// clips currently [`framecore_text::TextState::Hidden`].
    pub texts: Vec<TextSample>,
}

/// Precompiled presentation evaluator for one frame.
#[derive(Debug, Clone)]
pub struct FramePresentation {
    frame: Frame,
    timebase: Timebase,
    text_runtimes: Vec<TextRuntime>,
}

impl FramePresentation {
    /// Compiles text clips from `frame` for deterministic sampling.
    pub fn new(frame: Frame, timebase: Timebase) -> Self {
        let mut text_runtimes = Vec::new();
        for track in &frame.tracks {
            for clip in &track.clips {
                if let Clip::Text(text) = clip {
                    text_runtimes.push(TextRuntime::new(text.clone(), timebase));
                }
            }
        }
        Self {
            frame,
            timebase,
            text_runtimes,
        }
    }

    /// Returns the evaluated frame.
    pub fn frame(&self) -> &Frame {
        &self.frame
    }

    /// Returns the project timebase used by this presentation.
    pub fn timebase(&self) -> Timebase {
        self.timebase
    }

    /// Evaluates visuals and texts at `tick`.
    ///
    /// This is a pure function of the frame data and tick. Ticks outside
    /// `[0, duration]` are accepted for fuzzing/diagnostics and naturally yield
    /// no active visuals or visible text.
    pub fn snapshot_at(&self, tick: Tick) -> RuntimeSnapshot {
        let visuals = evaluate_frame(&self.frame, tick).visuals;
        let texts = self
            .text_runtimes
            .iter()
            .map(|runtime| runtime.sample(tick))
            .collect();
        RuntimeSnapshot {
            tick,
            visuals,
            texts,
        }
    }
}

/// A scheduler paired with the presentation snapshot of its frame.
#[derive(Debug, Clone)]
pub struct FrameSession {
    scheduler: FrameScheduler,
    presentation: FramePresentation,
}

impl FrameSession {
    /// Creates a paused session at tick 0.
    pub fn new(frame: Frame, timebase: Timebase, exit_trigger: ExitTrigger) -> Self {
        let presentation = FramePresentation::new(frame.clone(), timebase);
        let scheduler = FrameScheduler::new(frame, timebase, exit_trigger);
        Self {
            scheduler,
            presentation,
        }
    }

    /// Returns the scheduler.
    pub fn scheduler(&self) -> &FrameScheduler {
        &self.scheduler
    }

    /// Returns the mutable scheduler used for play/pause/step/seek/advance.
    pub fn scheduler_mut(&mut self) -> &mut FrameScheduler {
        &mut self.scheduler
    }

    /// Returns the presentation evaluator.
    pub fn presentation(&self) -> &FramePresentation {
        &self.presentation
    }

    /// Starts or resumes playback through the shared scheduler.
    ///
    /// # Errors
    ///
    /// Propagates [`crate::SchedulerError`] from the scheduler.
    pub fn play(&mut self) -> Result<(), crate::SchedulerError> {
        self.scheduler.play()
    }

    /// Pauses playback through the shared scheduler.
    ///
    /// # Errors
    ///
    /// Propagates [`crate::SchedulerError`] from the scheduler.
    pub fn pause(&mut self) -> Result<(), crate::SchedulerError> {
        self.scheduler.pause()
    }

    /// Steps one configured project frame while paused.
    ///
    /// # Errors
    ///
    /// Propagates [`crate::SchedulerError`] from the scheduler.
    pub fn step_frame(&mut self) -> Result<Tick, crate::SchedulerError> {
        self.scheduler.step_frame()
    }

    /// Advances logical time while playing; returns the resulting tick.
    pub fn advance_ticks(&mut self, delta: u64) -> Tick {
        self.scheduler.advance_ticks(delta)
    }

    /// Seeks to `tick` and leaves the scheduler paused.
    ///
    /// # Errors
    ///
    /// Propagates [`crate::SchedulerError`] from the scheduler.
    pub fn seek(&mut self, tick: Tick) -> Result<(), crate::SchedulerError> {
        self.scheduler.seek(tick)
    }

    /// Confirms input while waiting at the frame end.
    ///
    /// # Errors
    ///
    /// Propagates [`crate::SchedulerError`] from the scheduler.
    pub fn confirm_input(&mut self) -> Result<(), crate::SchedulerError> {
        self.scheduler.confirm_input()
    }

    /// Delivers a named signal to the shared scheduler.
    pub fn signal(&mut self, name: impl Into<String>) {
        self.scheduler.signal(name);
    }

    /// Returns the scheduler playback state.
    pub fn state(&self) -> crate::PlaybackState {
        self.scheduler.state()
    }

    /// Returns the current scheduler tick.
    pub fn tick(&self) -> Tick {
        self.scheduler.tick()
    }

    /// Returns the scheduler event trace.
    pub fn events(&self) -> &[crate::SchedulerEvent] {
        self.scheduler.events()
    }

    /// Evaluates the current logical scene state at the scheduler tick.
    pub fn snapshot(&self) -> RuntimeSnapshot {
        self.presentation.snapshot_at(self.scheduler.tick())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use framecore_core::{
        AnimatableProperty, AnimationBlend, AnimationClip, AssetId, ClipId, Easing, FrameId,
        Keyframe, TextClip, Track, TrackId, TrackKind, Transform2D, VisualClip,
    };

    fn demo_frame() -> Frame {
        Frame {
            id: FrameId::new("frame.demo").unwrap(),
            name: "Demo".to_string(),
            duration: Tick::new(600),
            markers: Vec::new(),
            tracks: vec![
                Track {
                    id: TrackId::new("track.visual").unwrap(),
                    name: "Visual".to_string(),
                    kind: TrackKind::Visual,
                    clips: vec![Clip::Visual(VisualClip {
                        id: ClipId::new("clip.bg").unwrap(),
                        asset_id: AssetId::new("asset.bg").unwrap(),
                        start: Tick::ZERO,
                        end: Tick::new(600),
                        layer: 0,
                        z_order: 0,
                        opacity: 1.0,
                        transform: Transform2D::default(),
                        visible: true,
                    })],
                },
                Track {
                    id: TrackId::new("track.anim").unwrap(),
                    name: "Anim".to_string(),
                    kind: TrackKind::Animation,
                    clips: vec![Clip::Animation(AnimationClip {
                        id: ClipId::new("clip.fade").unwrap(),
                        start: Tick::ZERO,
                        end: Tick::new(100),
                        target: ClipId::new("clip.bg").unwrap(),
                        property: AnimatableProperty::Opacity,
                        keyframes: vec![
                            Keyframe {
                                at: Tick::ZERO,
                                value: 0.0,
                                easing: Easing::Linear,
                            },
                            Keyframe {
                                at: Tick::new(100),
                                value: 1.0,
                                easing: Easing::Linear,
                            },
                        ],
                        priority: 0,
                        blend: AnimationBlend::Override,
                        weight: 1.0,
                    })],
                },
                Track {
                    id: TrackId::new("track.text").unwrap(),
                    name: "Text".to_string(),
                    kind: TrackKind::Text,
                    clips: vec![Clip::Text(TextClip {
                        id: ClipId::new("clip.line").unwrap(),
                        start: Tick::new(200),
                        end: Tick::new(500),
                        speaker: Some("narrator".to_string()),
                        content: "AB".to_string(),
                        chars_per_second: 60.0,
                    })],
                },
            ],
        }
    }

    #[test]
    fn session_snapshot_follows_scheduler_tick() {
        let timebase = Timebase::new(600, 60).unwrap();
        let mut session = FrameSession::new(demo_frame(), timebase, ExitTrigger::Time);
        assert_eq!(session.snapshot().visuals[0].opacity, 0.0);
        assert_eq!(
            session.snapshot().texts[0].state,
            framecore_text::TextState::Hidden
        );

        session.seek(Tick::new(50)).unwrap();
        assert_eq!(session.snapshot().visuals[0].opacity, 0.5);

        session.seek(Tick::new(200)).unwrap();
        let at_start = session.snapshot();
        assert_eq!(at_start.texts[0].visible_text, "");
        assert_eq!(at_start.texts[0].state, framecore_text::TextState::Entering);
    }

    #[test]
    fn seek_and_play_matches_direct_snapshot() {
        let timebase = Timebase::new(600, 60).unwrap();
        let mut session = FrameSession::new(demo_frame(), timebase, ExitTrigger::Time);
        session.play().unwrap();
        session.advance_ticks(230);
        let played = session.snapshot();
        let direct = session.presentation().snapshot_at(Tick::new(230));
        assert_eq!(played, direct);

        let mut sought = FrameSession::new(demo_frame(), timebase, ExitTrigger::Time);
        sought.seek(Tick::new(230)).unwrap();
        assert_eq!(sought.snapshot(), played);
    }
}
