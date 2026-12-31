//! Versioned project data model (schema v1) and validation.
//!
//! The model deliberately separates story logic from presentation:
//! [`StoryGraph`] -> [`StoryNode`] -> [`FrameSequence`] -> [`Frame`] -> [`Track`] -> [`Clip`].
//! Schema v1 freezes the tick time model, half-open clip intervals, keyframe
//! boundary semantics and deterministic animation mixing rules (see ADR-0003 and
//! `docs/schema/v1.md`). Breaking changes bump [`CURRENT_SCHEMA_VERSION`] and
//! require a migration from the previous version.

use std::collections::HashSet;
use std::fmt;
use std::path::{Component, Path};

use serde::{Deserialize, Serialize};

use crate::ids::{AssetId, ClipId, FrameId, MarkerId, ProjectId, StoryNodeId, TrackId};
use crate::time::{Tick, Timebase};

/// Schema version understood by this build.
pub const CURRENT_SCHEMA_VERSION: u32 = 1;

/// A FrameCore project: settings, asset library and story graph.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Project {
    /// Version of the persisted project schema.
    pub schema_version: u32,
    /// Stable project identifier.
    pub id: ProjectId,
    /// Human-readable project name.
    pub name: String,
    /// Author-managed project version.
    pub version: String,
    /// Project-level settings.
    pub settings: ProjectSettings,
    /// Asset library entries in declaration order.
    #[serde(default)]
    pub assets: Vec<Asset>,
    /// Story graph that organizes frame sequences.
    #[serde(default)]
    pub story: StoryGraph,
}

/// Project-level settings shared by editor, runtime and build tools.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectSettings {
    /// Canonical tick timebase; every persisted time in the project uses this unit.
    pub timebase: Timebase,
    /// Design resolution used for layout and preview scaling.
    pub resolution: Resolution,
}

/// Design resolution in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Resolution {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
}

/// A logical asset entry. The binding to a frame lives in a [`Clip`], not here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Asset {
    /// Unique asset identifier.
    pub id: AssetId,
    /// Display name.
    pub name: String,
    /// Coarse asset kind used for validation and UI grouping.
    pub kind: AssetKind,
    /// Project-relative path using `/` separators. Must not be absolute or contain `..`.
    pub path: String,
    /// Optional free-form retrieval tags.
    #[serde(default)]
    pub tags: Vec<String>,
}

/// Coarse classification of assets in the library.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetKind {
    /// Raster image such as a background, character sprite or CG.
    Image,
    /// Live2D model bundle.
    Live2d,
    /// Audio asset such as BGM, voice or sound effect.
    Audio,
    /// Video asset.
    Video,
    /// Font file.
    Font,
    /// Script source (for example Lua or Python).
    Script,
    /// Shader source.
    Shader,
    /// Reusable animation preset.
    AnimationPreset,
    /// UI component resource.
    Ui,
    /// Custom binary resource.
    Binary,
}

/// Story graph that organizes story nodes and the edges between them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoryGraph {
    /// Entry node of the story. Required once the graph has nodes.
    #[serde(default)]
    pub entry_node: Option<StoryNodeId>,
    /// Story nodes in declaration order.
    #[serde(default)]
    pub nodes: Vec<StoryNode>,
    /// Directed edges between story nodes.
    #[serde(default)]
    pub edges: Vec<StoryEdge>,
}

/// A logical story unit. It owns a frame sequence but is not itself a frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoryNode {
    /// Unique node identifier.
    pub id: StoryNodeId,
    /// Display name.
    pub name: String,
    /// Presentation sequence played by this node.
    pub sequence: FrameSequence,
}

/// An ordered list of frames played by one story node.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrameSequence {
    /// Frames in playback order.
    #[serde(default)]
    pub frames: Vec<Frame>,
}

/// A directed connection between two story nodes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoryEdge {
    /// Source node.
    pub from: StoryNodeId,
    /// Target node.
    pub to: StoryNodeId,
    /// Optional condition expression; evaluated by the story runtime (Phase 3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condition: Option<String>,
}

/// A presentation unit with explicit duration and parallel tracks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    /// Unique frame identifier across the project.
    pub id: FrameId,
    /// Display name.
    pub name: String,
    /// Frame duration in project ticks; must be greater than zero.
    pub duration: Tick,
    /// Tracks whose clip time ranges are relative to this frame's start.
    #[serde(default)]
    pub tracks: Vec<Track>,
    /// Timeline markers that fire within the frame.
    #[serde(default)]
    pub markers: Vec<Marker>,
}

/// A named point on a frame's timeline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Marker {
    /// Unique marker identifier within the frame.
    pub id: MarkerId,
    /// Display name.
    pub name: String,
    /// Marker position in frame-relative ticks; must be inside the frame.
    pub at: Tick,
}

/// A parallel track inside a frame. Clips do not cross track kinds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Track {
    /// Unique track identifier within the frame.
    pub id: TrackId,
    /// Display name.
    pub name: String,
    /// Track kind; must match every clip variant placed on it.
    pub kind: TrackKind,
    /// Clips on this track in declaration order.
    #[serde(default)]
    pub clips: Vec<Clip>,
}

/// The semantic kind of a track.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackKind {
    /// Visual resources such as backgrounds, characters, CG and UI.
    Visual,
    /// Animation curves that target visual bindings.
    Animation,
    /// Dialogue, narration and other text clips.
    Text,
    /// Voice, BGM, ambient and sound effects.
    Audio,
    /// Camera moves and effects.
    Camera,
    /// Visual effects and particles.
    Effect,
    /// Logic events such as variable updates and script calls.
    Logic,
    /// Interaction events such as waits and input checks.
    Interaction,
}

/// A typed clip. Its variant must match the track kind it is placed on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Clip {
    /// A visual resource binding.
    Visual(VisualClip),
    /// A text presentation clip.
    Text(TextClip),
    /// An animation applied to a visual binding.
    Animation(AnimationClip),
    /// An audio playback clip.
    Audio(AudioClip),
}

impl Clip {
    /// Returns the clip identifier regardless of variant.
    pub fn id(&self) -> &ClipId {
        match self {
            Self::Visual(clip) => &clip.id,
            Self::Text(clip) => &clip.id,
            Self::Animation(clip) => &clip.id,
            Self::Audio(clip) => &clip.id,
        }
    }

    /// Returns the frame-relative start tick.
    pub fn start(&self) -> Tick {
        match self {
            Self::Visual(clip) => clip.start,
            Self::Text(clip) => clip.start,
            Self::Animation(clip) => clip.start,
            Self::Audio(clip) => clip.start,
        }
    }

    /// Returns the frame-relative exclusive end tick.
    pub fn end(&self) -> Tick {
        match self {
            Self::Visual(clip) => clip.end,
            Self::Text(clip) => clip.end,
            Self::Animation(clip) => clip.end,
            Self::Audio(clip) => clip.end,
        }
    }
}

/// Affine transform of a visual binding, stored as plain data for serialization.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Transform2D {
    /// Horizontal translation in design pixels.
    pub x: f32,
    /// Vertical translation in design pixels.
    pub y: f32,
    /// Horizontal scale factor.
    pub scale_x: f32,
    /// Vertical scale factor.
    pub scale_y: f32,
    /// Rotation in degrees.
    pub rotation_degrees: f32,
}

impl Default for Transform2D {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            rotation_degrees: 0.0,
        }
    }
}

/// A visual resource binding inside a frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VisualClip {
    /// Unique clip identifier within the frame.
    pub id: ClipId,
    /// Logical asset bound to the frame.
    pub asset_id: AssetId,
    /// Start tick relative to the frame start (inclusive).
    pub start: Tick,
    /// End tick relative to the frame start (exclusive).
    pub end: Tick,
    /// Primary layer; larger values draw on top.
    pub layer: i32,
    /// Ordering inside the same layer; larger values draw on top.
    #[serde(default)]
    pub z_order: i32,
    /// Base opacity in the range `0.0..=1.0`.
    #[serde(default = "default_unit")]
    pub opacity: f32,
    /// Base transform before animation is applied.
    #[serde(default)]
    pub transform: Transform2D,
    /// Base visibility; animations may override it in later phases.
    #[serde(default = "default_true")]
    pub visible: bool,
}

/// A text presentation clip.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextClip {
    /// Unique clip identifier within the frame.
    pub id: ClipId,
    /// Start tick relative to the frame start (inclusive).
    pub start: Tick,
    /// End tick relative to the frame start (exclusive).
    pub end: Tick,
    /// Optional speaker key; character-name display is resolved by the runtime.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker: Option<String>,
    /// Raw text content.
    pub content: String,
    /// Typewriter speed in characters per second.
    #[serde(default = "default_chars_per_second")]
    pub chars_per_second: f32,
}

/// An animation curve that targets a visual binding inside the same frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnimationClip {
    /// Unique clip identifier within the frame.
    pub id: ClipId,
    /// Start tick relative to the frame start (inclusive).
    pub start: Tick,
    /// End tick relative to the frame start (exclusive).
    pub end: Tick,
    /// Visual clip whose property is animated.
    pub target: ClipId,
    /// Target property.
    pub property: AnimatableProperty,
    /// Keyframes with times relative to this clip's start.
    pub keyframes: Vec<Keyframe>,
    /// Mixing order; larger values are applied later and therefore win over lower ones.
    #[serde(default)]
    pub priority: i32,
    /// How the sampled value combines with the value produced by earlier clips.
    #[serde(default)]
    pub blend: AnimationBlend,
    /// Blend factor in `0.0..=1.0` used by additive and weighted blending.
    #[serde(default = "default_unit")]
    pub weight: f32,
}

/// How an animation clip combines its sampled value with the current channel value.
///
/// Active clips for one target/property are applied in ascending
/// `(priority, track declaration order, clip declaration order)` order, starting
/// from the visual clip's base value. See ADR-0003 for the exact formulas.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnimationBlend {
    /// Replace the current value with the sampled value.
    #[default]
    Override,
    /// Add `sampled * weight` to the current value.
    Additive,
    /// Interpolate from the current value to the sampled value by `weight`.
    Weighted,
}

/// A property that can be animated in schema v0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnimatableProperty {
    /// Horizontal transform offset.
    X,
    /// Vertical transform offset.
    Y,
    /// Uniform scale factor applied to both axes.
    Scale,
    /// Rotation in degrees.
    RotationDegrees,
    /// Opacity in the range `0.0..=1.0`.
    Opacity,
}

/// A single keyframe. Time is relative to the containing animation clip's start.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Keyframe {
    /// Time offset from the animation clip's start.
    pub at: Tick,
    /// Value at this keyframe.
    pub value: f32,
    /// Easing used from this keyframe towards the next one.
    #[serde(default)]
    pub easing: Easing,
}

/// Control points of a cubic Bezier easing curve.
///
/// The curve runs from `(0, 0)` to `(1, 1)` with control points `(x1, y1)` and
/// `(x2, y2)`. `x1` and `x2` must lie in `0.0..=1.0` so that the curve is a
/// function of time; `y1` and `y2` may overshoot and only need to be finite.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CubicBezierParams {
    /// X coordinate of the first control point, in `0.0..=1.0`.
    pub x1: f32,
    /// Y coordinate of the first control point.
    pub y1: f32,
    /// X coordinate of the second control point, in `0.0..=1.0`.
    pub x2: f32,
    /// Y coordinate of the second control point.
    pub y2: f32,
}

/// Easing between two keyframes.
///
/// Named easings serialize as plain strings such as `"ease_out"`.
/// [`Easing::CubicBezier`] serializes as
/// `{"cubic_bezier":{"x1":0.25,"y1":0.1,"x2":0.25,"y2":1.0}}`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Easing {
    /// Hold the previous value until the next keyframe.
    Step,
    /// Linear interpolation.
    #[default]
    Linear,
    /// Ease in (slow start).
    EaseIn,
    /// Ease out (slow end).
    EaseOut,
    /// Ease in and out.
    EaseInOut,
    /// Custom cubic Bezier easing curve.
    CubicBezier(CubicBezierParams),
}

/// An audio clip bound to the frame timeline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AudioClip {
    /// Unique clip identifier within the frame.
    pub id: ClipId,
    /// Logical audio asset.
    pub asset_id: AssetId,
    /// Start tick relative to the frame start (inclusive).
    pub start: Tick,
    /// End tick relative to the frame start (exclusive).
    pub end: Tick,
    /// Volume in the range `0.0..=1.0`.
    #[serde(default = "default_unit")]
    pub volume: f32,
    /// Whether the audio source loops for the duration of the clip.
    #[serde(default)]
    pub looped: bool,
}

fn default_unit() -> f32 {
    1.0
}

fn default_true() -> bool {
    true
}

fn default_chars_per_second() -> f32 {
    30.0
}

/// A located validation problem. Validation collects every issue it can find.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationIssue {
    /// Dot/bracket path of the offending value (for example `assets[0].path`).
    pub path: String,
    /// Human-readable explanation.
    pub message: String,
}

impl fmt::Display for ValidationIssue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.path, self.message)
    }
}

#[derive(Default)]
struct Validator {
    issues: Vec<ValidationIssue>,
}

impl Validator {
    fn push(&mut self, path: impl Into<String>, message: impl Into<String>) {
        self.issues.push(ValidationIssue {
            path: path.into(),
            message: message.into(),
        });
    }

    fn finish(self) -> Result<(), Vec<ValidationIssue>> {
        if self.issues.is_empty() {
            Ok(())
        } else {
            Err(self.issues)
        }
    }
}

impl Project {
    /// Validates the whole project, collecting all issues instead of failing fast.
    ///
    /// Asset *files* are not opened here; only logical references, paths, timing,
    /// track/clip compatibility and animation targets are checked.
    ///
    /// # Errors
    ///
    /// Returns every [`ValidationIssue`] found.
    pub fn validate(&self) -> Result<(), Vec<ValidationIssue>> {
        let mut validator = Validator::default();

        if self.schema_version != CURRENT_SCHEMA_VERSION {
            validator.push(
                "schema_version",
                format!(
                    "unsupported schema version {} (this build expects {}); older projects can be upgraded with `framecore migrate <input> <output>`",
                    self.schema_version, CURRENT_SCHEMA_VERSION
                ),
            );
        }
        if self.name.trim().is_empty() {
            validator.push("name", "project name must not be empty");
        }
        if self.version.trim().is_empty() {
            validator.push("version", "project version must not be empty");
        }
        if self.settings.resolution.width == 0 || self.settings.resolution.height == 0 {
            validator.push(
                "settings.resolution",
                "resolution width and height must both be greater than zero",
            );
        }

        let mut seen_assets = HashSet::new();
        for (index, asset) in self.assets.iter().enumerate() {
            let path = format!("assets[{index}]");
            if !seen_assets.insert(asset.id.as_str()) {
                validator.push(
                    format!("{path}.id"),
                    format!("duplicate asset id `{}`", asset.id),
                );
            }
            if asset.name.trim().is_empty() {
                validator.push(format!("{path}.name"), "asset name must not be empty");
            }
            if !is_safe_relative_asset_path(&asset.path) {
                validator.push(
                    format!("{path}.path"),
                    "asset path must be relative, use '/' separators and contain no '.' or '..' components",
                );
            }
        }

        if let Some(entry) = &self.story.entry_node {
            if !self.story.nodes.iter().any(|node| &node.id == entry) {
                validator.push(
                    "story.entry_node",
                    format!("entry node `{entry}` does not exist"),
                );
            }
        } else if !self.story.nodes.is_empty() {
            validator.push(
                "story.entry_node",
                "entry_node is required when the story graph has nodes",
            );
        }

        let node_ids: HashSet<&str> = self.story.nodes.iter().map(|n| n.id.as_str()).collect();
        let mut seen_nodes = HashSet::new();
        let mut seen_frame_ids = HashSet::new();
        for (node_index, node) in self.story.nodes.iter().enumerate() {
            let node_path = format!("story.nodes[{node_index}]");
            if !seen_nodes.insert(node.id.as_str()) {
                validator.push(
                    format!("{node_path}.id"),
                    format!("duplicate story node id `{}`", node.id),
                );
            }
            if node.name.trim().is_empty() {
                validator.push(
                    format!("{node_path}.name"),
                    "story node name must not be empty",
                );
            }
            for (frame_index, frame) in node.sequence.frames.iter().enumerate() {
                let frame_path = format!("{node_path}.sequence.frames[{frame_index}]");
                if !seen_frame_ids.insert(frame.id.as_str()) {
                    validator.push(
                        format!("{frame_path}.id"),
                        format!("duplicate frame id `{}`", frame.id),
                    );
                }
                validate_frame(&mut validator, frame, &frame_path, &self.assets);
            }
        }

        for (edge_index, edge) in self.story.edges.iter().enumerate() {
            let edge_path = format!("story.edges[{edge_index}]");
            if !node_ids.contains(edge.from.as_str()) {
                validator.push(
                    format!("{edge_path}.from"),
                    format!("edge source `{}` does not exist", edge.from),
                );
            }
            if !node_ids.contains(edge.to.as_str()) {
                validator.push(
                    format!("{edge_path}.to"),
                    format!("edge target `{}` does not exist", edge.to),
                );
            }
            if edge
                .condition
                .as_ref()
                .is_some_and(|condition| condition.trim().is_empty())
            {
                validator.push(
                    format!("{edge_path}.condition"),
                    "condition must not be empty when present (remove the field for an unconditional edge)",
                );
            }
        }

        validator.finish()
    }
}

/// Returns whether `path` is a safe project-relative asset path.
///
/// Safe paths are non-empty, use `/` separators only, and consist exclusively of
/// normal path components (no absolute prefix, no `.` or `..`, no backslashes).
pub fn is_safe_relative_asset_path(path: &str) -> bool {
    if path.is_empty() || path.contains('\\') {
        return false;
    }
    let mut components = Path::new(path).components();
    let valid = components.all(|component| matches!(component, Component::Normal(_)));
    valid && Path::new(path).components().next().is_some()
}

fn find_asset<'a>(assets: &'a [Asset], id: &AssetId) -> Option<&'a Asset> {
    assets.iter().find(|asset| &asset.id == id)
}

fn validate_frame(validator: &mut Validator, frame: &Frame, base: &str, assets: &[Asset]) {
    if frame.duration == Tick::ZERO {
        validator.push(
            format!("{base}.duration"),
            "frame duration must be greater than zero",
        );
    }

    let mut seen_markers = HashSet::new();
    for (marker_index, marker) in frame.markers.iter().enumerate() {
        let marker_path = format!("{base}.markers[{marker_index}]");
        if !seen_markers.insert(marker.id.as_str()) {
            validator.push(
                format!("{marker_path}.id"),
                format!("duplicate marker id `{}`", marker.id),
            );
        }
        if marker.at >= frame.duration {
            validator.push(
                format!("{marker_path}.at"),
                "marker must lie within [0, frame.duration)",
            );
        }
        if marker.name.trim().is_empty() {
            validator.push(
                format!("{marker_path}.name"),
                "marker name must not be empty",
            );
        }
    }

    let mut seen_tracks = HashSet::new();
    let mut seen_clips = HashSet::new();
    let mut visual_ids: HashSet<&str> = HashSet::new();
    let mut animations: Vec<(String, &AnimationClip)> = Vec::new();

    for (track_index, track) in frame.tracks.iter().enumerate() {
        let track_path = format!("{base}.tracks[{track_index}]");
        if !seen_tracks.insert(track.id.as_str()) {
            validator.push(
                format!("{track_path}.id"),
                format!("duplicate track id `{}`", track.id),
            );
        }
        if track.name.trim().is_empty() {
            validator.push(format!("{track_path}.name"), "track name must not be empty");
        }

        for (clip_index, clip) in track.clips.iter().enumerate() {
            let clip_path = format!("{track_path}.clips[{clip_index}]");
            let clip_id = clip.id().as_str();
            if !seen_clips.insert(clip_id) {
                validator.push(
                    format!("{clip_path}.id"),
                    format!("duplicate clip id `{clip_id}`"),
                );
            }

            let start = clip.start();
            let end = clip.end();
            if end <= start {
                validator.push(
                    format!("{clip_path}.end"),
                    "clip end must be greater than start",
                );
            }
            if end > frame.duration {
                validator.push(
                    format!("{clip_path}.end"),
                    "clip end must not exceed the frame duration",
                );
            }

            let allowed = matches!(
                (track.kind, clip),
                (TrackKind::Visual, Clip::Visual(_))
                    | (TrackKind::Text, Clip::Text(_))
                    | (TrackKind::Animation, Clip::Animation(_))
                    | (TrackKind::Audio, Clip::Audio(_))
            );
            if !allowed {
                validator.push(
                    format!("{clip_path}.type"),
                    "clip type is not allowed on this track kind",
                );
            }

            match clip {
                Clip::Visual(visual) => {
                    match find_asset(assets, &visual.asset_id) {
                        None => validator.push(
                            format!("{clip_path}.asset_id"),
                            format!("unknown asset `{}`", visual.asset_id),
                        ),
                        Some(asset) if asset.kind != AssetKind::Image => validator.push(
                            format!("{clip_path}.asset_id"),
                            "visual clips require an asset of kind 'image'",
                        ),
                        Some(_) => {}
                    }
                    if !visual.opacity.is_finite() || !(0.0..=1.0).contains(&visual.opacity) {
                        validator.push(
                            format!("{clip_path}.opacity"),
                            "opacity must be finite and within 0.0..=1.0",
                        );
                    }
                    validate_transform(validator, &clip_path, &visual.transform);
                    visual_ids.insert(visual.id.as_str());
                }
                Clip::Text(text) => {
                    if text.content.trim().is_empty() {
                        validator.push(
                            format!("{clip_path}.content"),
                            "text content must not be empty",
                        );
                    }
                    if !text.chars_per_second.is_finite() || text.chars_per_second <= 0.0 {
                        validator.push(
                            format!("{clip_path}.chars_per_second"),
                            "chars_per_second must be finite and greater than zero",
                        );
                    }
                }
                Clip::Animation(animation) => {
                    animations.push((clip_path.clone(), animation));
                }
                Clip::Audio(audio) => {
                    match find_asset(assets, &audio.asset_id) {
                        None => validator.push(
                            format!("{clip_path}.asset_id"),
                            format!("unknown asset `{}`", audio.asset_id),
                        ),
                        Some(asset) if asset.kind != AssetKind::Audio => validator.push(
                            format!("{clip_path}.asset_id"),
                            "audio clips require an asset of kind 'audio'",
                        ),
                        Some(_) => {}
                    }
                    if !audio.volume.is_finite() || !(0.0..=1.0).contains(&audio.volume) {
                        validator.push(
                            format!("{clip_path}.volume"),
                            "volume must be finite and within 0.0..=1.0",
                        );
                    }
                }
            }
        }
    }

    for (animation_path, animation) in animations {
        validate_animation(validator, &animation_path, animation, &visual_ids);
    }
}

fn validate_transform(validator: &mut Validator, clip_path: &str, transform: &Transform2D) {
    for (name, value) in [
        ("x", transform.x),
        ("y", transform.y),
        ("scale_x", transform.scale_x),
        ("scale_y", transform.scale_y),
        ("rotation_degrees", transform.rotation_degrees),
    ] {
        if !value.is_finite() {
            validator.push(
                format!("{clip_path}.transform.{name}"),
                "transform component must be finite",
            );
        }
    }
}

fn validate_animation(
    validator: &mut Validator,
    path: &str,
    animation: &AnimationClip,
    visual_ids: &HashSet<&str>,
) {
    if !visual_ids.contains(animation.target.as_str()) {
        validator.push(
            format!("{path}.target"),
            format!(
                "animation target `{}` is not a visual clip in this frame",
                animation.target
            ),
        );
    }

    if animation.keyframes.is_empty() {
        validator.push(
            format!("{path}.keyframes"),
            "animation clip requires at least one keyframe",
        );
        return;
    }
    if !animation.weight.is_finite() || !(0.0..=1.0).contains(&animation.weight) {
        validator.push(
            format!("{path}.weight"),
            "animation weight must be finite and within 0.0..=1.0",
        );
    }

    let clip_duration = animation.end.get().saturating_sub(animation.start.get());
    let mut previous_at: Option<Tick> = None;
    for (keyframe_index, keyframe) in animation.keyframes.iter().enumerate() {
        let keyframe_path = format!("{path}.keyframes[{keyframe_index}]");
        if keyframe_index == 0 && keyframe.at != Tick::ZERO {
            validator.push(
                format!("{keyframe_path}.at"),
                "the first keyframe must start at tick 0",
            );
        }
        if previous_at.is_some_and(|previous| keyframe.at <= previous) {
            validator.push(
                format!("{keyframe_path}.at"),
                "keyframe times must be strictly increasing",
            );
        }
        previous_at = Some(keyframe.at);
        if keyframe.at.get() > clip_duration {
            validator.push(
                format!("{keyframe_path}.at"),
                "keyframe must lie within [0, animation clip duration]",
            );
        }
        if !keyframe.value.is_finite() {
            validator.push(
                format!("{keyframe_path}.value"),
                "keyframe value must be finite",
            );
        } else if animation.property == AnimatableProperty::Opacity
            && !(0.0..=1.0).contains(&keyframe.value)
        {
            validator.push(
                format!("{keyframe_path}.value"),
                "opacity keyframe values must be within 0.0..=1.0",
            );
        } else if animation.property == AnimatableProperty::Scale && keyframe.value < 0.0 {
            validator.push(
                format!("{keyframe_path}.value"),
                "scale keyframe values must not be negative",
            );
        }
        validate_easing(validator, &keyframe_path, keyframe.easing);
    }
}

fn validate_easing(validator: &mut Validator, keyframe_path: &str, easing: Easing) {
    if let Easing::CubicBezier(params) = easing {
        let path = format!("{keyframe_path}.easing");
        for (name, value) in [
            ("x1", params.x1),
            ("y1", params.y1),
            ("x2", params.x2),
            ("y2", params.y2),
        ] {
            if !value.is_finite() {
                validator.push(
                    format!("{path}.{name}"),
                    "cubic bezier control point must be finite",
                );
            }
        }
        if !params.x1.is_finite() || !(0.0..=1.0).contains(&params.x1) {
            validator.push(
                format!("{path}.x1"),
                "cubic bezier x1 must be finite and within 0.0..=1.0",
            );
        }
        if !params.x2.is_finite() || !(0.0..=1.0).contains(&params.x2) {
            validator.push(
                format!("{path}.x2"),
                "cubic bezier x2 must be finite and within 0.0..=1.0",
            );
        }
    }
}
