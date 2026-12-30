//! FrameCore shared data model and canonical time primitives.
//!
//! This crate is the single source of truth for project data structures used by
//! both the editor and the game runtime. Phase 0 ships a versioned schema-v0
//! skeleton plus validation; scheduling, rendering, scripting and editor code
//! live in separate crates introduced by later phases.

#![forbid(unsafe_code)]

pub mod ids;
pub mod project;
pub mod time;

pub use ids::{AssetId, ClipId, FrameId, IdError, MarkerId, ProjectId, StoryNodeId, TrackId};
pub use project::{
    AnimatableProperty, AnimationClip, Asset, AssetKind, AudioClip, CURRENT_SCHEMA_VERSION, Clip,
    Easing, Frame, FrameSequence, Keyframe, Marker, Project, ProjectSettings, Resolution,
    StoryEdge, StoryGraph, StoryNode, TextClip, Track, TrackKind, Transform2D, ValidationIssue,
    VisualClip,
};
pub use time::{Tick, Timebase, TimebaseError};
