//! FrameCore shared data model and canonical time primitives.
//!
//! This crate is the single source of truth for project data structures used by
//! both the editor and the game runtime. It ships schema v1, validation and the
//! v0 -> v1 migration; scheduling, rendering, scripting and editor code live in
//! separate crates introduced by later phases.

#![forbid(unsafe_code)]

pub mod ids;
pub mod migration;
pub mod project;
pub mod time;

pub use ids::{AssetId, ClipId, FrameId, IdError, MarkerId, ProjectId, StoryNodeId, TrackId};
pub use migration::{MigrationError, migrate_project_str};
pub use project::{
    AnimatableProperty, AnimationBlend, AnimationClip, Asset, AssetKind, AudioClip,
    CURRENT_SCHEMA_VERSION, Clip, CubicBezierParams, Easing, Frame, FrameSequence, Keyframe,
    Marker, Project, ProjectSettings, Resolution, StoryEdge, StoryGraph, StoryNode, TextClip,
    Track, TrackKind, Transform2D, ValidationIssue, VisualClip, is_safe_relative_asset_path,
};
pub use time::{Tick, Timebase, TimebaseError};
