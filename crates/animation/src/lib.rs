//! Deterministic animation sampling and visual binding evaluation (task T1.5).
//!
//! All semantics follow ADR-0003:
//! - a clip is active on the half-open interval `[start, end)`;
//! - keyframe times are relative to the animation clip start;
//! - a segment `[k_i.at, k_{i+1}.at)` uses `k_i.easing` and reaches the next
//!   keyframe value only when the playhead enters the next segment;
//! - active animations for one target and property are applied in ascending
//!   `(priority, track index, clip index)` order;
//! - the result depends only on the frame data and integer tick.
//!
//! [`evaluate_frame`] never reads the wall clock, render rate or asset files, so
//! its [`SceneSnapshot`] is stable in headless CI and shared by any previewer.

#![forbid(unsafe_code)]

use std::collections::HashMap;

use framecore_core::{
    AnimatableProperty, AnimationBlend, AnimationClip, AssetId, Clip, ClipId, CubicBezierParams,
    Easing, Frame, Keyframe, Tick,
};
use serde::{Deserialize, Serialize};

/// Evaluates an easing function at normalized progress `progress` in `0.0..=1.0`.
///
/// Formulas are frozen in ADR-0003. Cubic Bezier curves solve `x(s) = progress`
/// with exactly 64 bisection iterations for deterministic output.
pub fn apply_easing(easing: Easing, progress: f64) -> f64 {
    let p = progress.clamp(0.0, 1.0);
    match easing {
        Easing::Step => 0.0,
        Easing::Linear => p,
        Easing::EaseIn => p * p,
        Easing::EaseOut => 1.0 - (1.0 - p) * (1.0 - p),
        Easing::EaseInOut => {
            if p < 0.5 {
                2.0 * p * p
            } else {
                let shifted = -2.0 * p + 2.0;
                1.0 - shifted * shifted / 2.0
            }
        }
        Easing::CubicBezier(params) => cubic_bezier(params, p),
    }
}

fn cubic_bezier(params: CubicBezierParams, p: f64) -> f64 {
    if p <= 0.0 {
        return 0.0;
    }
    if p >= 1.0 {
        return 1.0;
    }
    let x1 = f64::from(params.x1);
    let y1 = f64::from(params.y1);
    let x2 = f64::from(params.x2);
    let y2 = f64::from(params.y2);

    let mut low = 0.0_f64;
    let mut high = 1.0_f64;
    for _ in 0..64 {
        let mid = (low + high) * 0.5;
        if bezier_component(mid, x1, x2) < p {
            low = mid;
        } else {
            high = mid;
        }
    }
    bezier_component((low + high) * 0.5, y1, y2)
}

fn bezier_component(s: f64, c1: f64, c2: f64) -> f64 {
    let inv = 1.0 - s;
    3.0 * inv * inv * s * c1 + 3.0 * inv * s * s * c2 + s * s * s
}

/// Samples the keyframe curve at `local_tick` relative to the animation clip start.
///
/// Returns `None` only when the keyframe list is empty; validated projects
/// always have at least one keyframe starting at tick 0.
pub fn sample_keyframes(keyframes: &[Keyframe], local_tick: u64) -> Option<f32> {
    let first = keyframes.first()?;
    let last = keyframes.last()?;

    if local_tick <= first.at.get() {
        return Some(first.value);
    }
    if local_tick >= last.at.get() {
        return Some(last.value);
    }

    for pair in keyframes.windows(2) {
        let from = &pair[0];
        let to = &pair[1];
        if local_tick >= from.at.get() && local_tick < to.at.get() {
            let span = to.at.get().saturating_sub(from.at.get());
            if span == 0 {
                return Some(from.value);
            }
            let progress = (local_tick - from.at.get()) as f64 / span as f64;
            let eased = apply_easing(from.easing, progress);
            let start = f64::from(from.value);
            let end = f64::from(to.value);
            return Some((start + (end - start) * eased) as f32);
        }
    }

    Some(last.value)
}

/// Samples one animation clip at a frame-relative tick.
///
/// Returns `None` when `frame_tick` is outside the clip's half-open interval
/// `[start, end)`.
pub fn sample_animation(animation: &AnimationClip, frame_tick: Tick) -> Option<f32> {
    if frame_tick < animation.start || frame_tick >= animation.end {
        return None;
    }
    let local_tick = frame_tick.get() - animation.start.get();
    sample_keyframes(&animation.keyframes, local_tick)
}

/// A fully evaluated visual binding ready for rendering or snapshot comparison.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EvaluatedVisual {
    /// Visual clip identifier.
    pub clip_id: ClipId,
    /// Logical asset bound by the clip.
    pub asset_id: AssetId,
    /// Layer; larger values draw on top.
    pub layer: i32,
    /// Ordering within the layer; larger values draw on top.
    pub z_order: i32,
    /// Base visibility of the binding.
    pub visible: bool,
    /// Final opacity, clamped to `0.0..=1.0`.
    pub opacity: f32,
    /// Final horizontal translation in design pixels.
    pub x: f32,
    /// Final vertical translation in design pixels.
    pub y: f32,
    /// Final horizontal scale (`base.scale_x * animated multiplier`).
    pub scale_x: f32,
    /// Final vertical scale (`base.scale_y * animated multiplier`).
    pub scale_y: f32,
    /// Final rotation in degrees.
    pub rotation_degrees: f32,
}

/// Deterministic scene snapshot for one frame at one tick.
///
/// `visuals` contains every visual binding active at [`SceneSnapshot::tick`]
/// (including `visible == false` entries) in back-to-front draw order:
/// ascending `(layer, z_order)`, with ties broken by track declaration order
/// and clip declaration order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneSnapshot {
    /// Frame-relative tick at which the snapshot was taken.
    pub tick: Tick,
    /// Active visual bindings in deterministic draw order.
    pub visuals: Vec<EvaluatedVisual>,
}

struct WorkingVisual {
    visual: EvaluatedVisual,
    scale_multiplier: f32,
    track_index: usize,
    clip_index: usize,
}

struct ActiveAnimation<'a> {
    animation: &'a AnimationClip,
    track_index: usize,
    clip_index: usize,
}

/// Evaluates all visual bindings and animations of `frame` at `tick`.
///
/// The evaluation is pure and deterministic: it does not inspect assets,
/// wall-clock time, threads or render state.
pub fn evaluate_frame(frame: &Frame, tick: Tick) -> SceneSnapshot {
    let mut working: Vec<WorkingVisual> = Vec::new();
    let mut index_by_id: HashMap<&str, usize> = HashMap::new();
    let mut animations: Vec<ActiveAnimation<'_>> = Vec::new();

    for (track_index, track) in frame.tracks.iter().enumerate() {
        for (clip_index, clip) in track.clips.iter().enumerate() {
            match clip {
                Clip::Visual(visual) if visual.start <= tick && tick < visual.end => {
                    index_by_id.insert(visual.id.as_str(), working.len());
                    working.push(WorkingVisual {
                        visual: EvaluatedVisual {
                            clip_id: visual.id.clone(),
                            asset_id: visual.asset_id.clone(),
                            layer: visual.layer,
                            z_order: visual.z_order,
                            visible: visual.visible,
                            opacity: visual.opacity,
                            x: visual.transform.x,
                            y: visual.transform.y,
                            scale_x: visual.transform.scale_x,
                            scale_y: visual.transform.scale_y,
                            rotation_degrees: visual.transform.rotation_degrees,
                        },
                        scale_multiplier: 1.0,
                        track_index,
                        clip_index,
                    });
                }
                Clip::Animation(animation) if animation.start <= tick && tick < animation.end => {
                    animations.push(ActiveAnimation {
                        animation,
                        track_index,
                        clip_index,
                    });
                }
                _ => {}
            }
        }
    }

    animations.sort_by_key(|entry| {
        (
            entry.animation.priority,
            entry.track_index,
            entry.clip_index,
        )
    });

    for entry in animations {
        let Some(&target_index) = index_by_id.get(entry.animation.target.as_str()) else {
            continue;
        };
        let Some(sampled) = sample_animation(entry.animation, tick) else {
            continue;
        };
        let target = &mut working[target_index];
        apply_animation(target, entry.animation, sampled);
    }

    let mut visuals: Vec<(usize, usize, EvaluatedVisual)> = working
        .into_iter()
        .map(|mut entry| {
            entry.visual.opacity = entry.visual.opacity.clamp(0.0, 1.0);
            entry.scale_multiplier = entry.scale_multiplier.max(0.0);
            entry.visual.scale_x *= entry.scale_multiplier;
            entry.visual.scale_y *= entry.scale_multiplier;
            (entry.track_index, entry.clip_index, entry.visual)
        })
        .collect();

    visuals.sort_by(|left, right| {
        (left.2.layer, left.2.z_order, left.0, left.1).cmp(&(
            right.2.layer,
            right.2.z_order,
            right.0,
            right.1,
        ))
    });

    SceneSnapshot {
        tick,
        visuals: visuals.into_iter().map(|(_, _, visual)| visual).collect(),
    }
}

fn apply_animation(target: &mut WorkingVisual, animation: &AnimationClip, sampled: f32) {
    let weight = f64::from(animation.weight);
    let sampled = f64::from(sampled);

    let current = match animation.property {
        AnimatableProperty::X => f64::from(target.visual.x),
        AnimatableProperty::Y => f64::from(target.visual.y),
        AnimatableProperty::Scale => f64::from(target.scale_multiplier),
        AnimatableProperty::RotationDegrees => f64::from(target.visual.rotation_degrees),
        AnimatableProperty::Opacity => f64::from(target.visual.opacity),
    };

    let next = match animation.blend {
        AnimationBlend::Override => sampled,
        AnimationBlend::Additive => current + sampled * weight,
        AnimationBlend::Weighted => current * (1.0 - weight) + sampled * weight,
    };
    let next = next as f32;

    match animation.property {
        AnimatableProperty::X => target.visual.x = next,
        AnimatableProperty::Y => target.visual.y = next,
        AnimatableProperty::Scale => target.scale_multiplier = next,
        AnimatableProperty::RotationDegrees => target.visual.rotation_degrees = next,
        AnimatableProperty::Opacity => target.visual.opacity = next,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use framecore_core::{
        AssetId, FrameId, Keyframe, Marker, Track, TrackKind, Transform2D, VisualClip,
    };

    fn tick(value: u64) -> Tick {
        Tick::new(value)
    }

    fn animation(
        id: &str,
        target: &str,
        property: AnimatableProperty,
        start: u64,
        end: u64,
        keyframes: Vec<Keyframe>,
    ) -> AnimationClip {
        AnimationClip {
            id: ClipId::new(id).unwrap(),
            start: tick(start),
            end: tick(end),
            target: ClipId::new(target).unwrap(),
            property,
            keyframes,
            priority: 0,
            blend: AnimationBlend::Override,
            weight: 1.0,
        }
    }

    fn keyframe(at: u64, value: f32, easing: Easing) -> Keyframe {
        Keyframe {
            at: tick(at),
            value,
            easing,
        }
    }

    fn visual(id: &str, asset: &str, start: u64, end: u64, layer: i32, z: i32) -> VisualClip {
        VisualClip {
            id: ClipId::new(id).unwrap(),
            asset_id: AssetId::new(asset).unwrap(),
            start: tick(start),
            end: tick(end),
            layer,
            z_order: z,
            opacity: 1.0,
            transform: Transform2D::default(),
            visible: true,
        }
    }

    fn frame_with(visuals: Vec<(&str, Clip)>, animations: Vec<(&str, Clip)>) -> Frame {
        let mut tracks = Vec::new();
        if !visuals.is_empty() {
            tracks.push(Track {
                id: framecore_core::TrackId::new("track.visual").unwrap(),
                name: "Visual".to_string(),
                kind: TrackKind::Visual,
                clips: visuals.into_iter().map(|(_, clip)| clip).collect(),
            });
        }
        for (index, (_, clip)) in animations.into_iter().enumerate() {
            tracks.push(Track {
                id: framecore_core::TrackId::new(format!("track.anim_{index}")).unwrap(),
                name: "Animation".to_string(),
                kind: TrackKind::Animation,
                clips: vec![clip],
            });
        }
        Frame {
            id: FrameId::new("frame.test").unwrap(),
            name: "Test".to_string(),
            duration: tick(1000),
            tracks,
            markers: Vec::<Marker>::new(),
        }
    }

    #[test]
    fn named_easings_match_frozen_formulas() {
        assert_eq!(apply_easing(Easing::Step, 0.75), 0.0);
        assert_eq!(apply_easing(Easing::Linear, 0.25), 0.25);
        assert!((apply_easing(Easing::EaseIn, 0.5) - 0.25).abs() < 1e-12);
        assert!((apply_easing(Easing::EaseOut, 0.5) - 0.75).abs() < 1e-12);
        assert!((apply_easing(Easing::EaseInOut, 0.25) - 0.125).abs() < 1e-12);
        assert!((apply_easing(Easing::EaseInOut, 0.5) - 0.5).abs() < 1e-12);
        assert!((apply_easing(Easing::EaseInOut, 0.75) - 0.875).abs() < 1e-12);
    }

    #[test]
    fn cubic_bezier_matches_linear_and_overshoot_curves() {
        let linear = Easing::CubicBezier(CubicBezierParams {
            x1: 0.25,
            y1: 0.25,
            x2: 0.75,
            y2: 0.75,
        });
        assert!((apply_easing(linear, 0.5) - 0.5).abs() < 1e-9);
        assert!((apply_easing(linear, 0.25) - 0.25).abs() < 1e-9);

        let standard = Easing::CubicBezier(CubicBezierParams {
            x1: 0.25,
            y1: 0.1,
            x2: 0.25,
            y2: 1.0,
        });
        let mid = apply_easing(standard, 0.5);
        assert!(mid > 0.5 && mid < 1.0);

        let overshoot = Easing::CubicBezier(CubicBezierParams {
            x1: 0.3,
            y1: 1.5,
            x2: 0.6,
            y2: 1.5,
        });
        assert!(apply_easing(overshoot, 0.5) > 1.0);
    }

    #[test]
    fn keyframe_segments_and_boundaries_are_half_open() {
        let animation = animation(
            "clip.anim",
            "clip.visual",
            AnimatableProperty::Opacity,
            100,
            200,
            vec![
                keyframe(0, 0.0, Easing::Linear),
                keyframe(50, 1.0, Easing::Linear),
                keyframe(80, 0.5, Easing::Step),
            ],
        );
        assert_eq!(sample_animation(&animation, tick(99)), None);
        assert_eq!(sample_animation(&animation, tick(100)), Some(0.0));
        assert_eq!(sample_animation(&animation, tick(125)), Some(0.5));
        assert_eq!(sample_animation(&animation, tick(149)), Some(0.98));
        assert_eq!(sample_animation(&animation, tick(150)), Some(1.0));
        assert_eq!(sample_animation(&animation, tick(180)), Some(0.5));
        assert_eq!(sample_animation(&animation, tick(199)), Some(0.5));
        assert_eq!(sample_animation(&animation, tick(200)), None);
    }

    #[test]
    fn step_and_last_keyframe_hold_value() {
        let animation = animation(
            "clip.step",
            "clip.visual",
            AnimatableProperty::X,
            0,
            100,
            vec![
                keyframe(0, 10.0, Easing::Step),
                keyframe(40, 90.0, Easing::Linear),
                keyframe(60, 120.0, Easing::Linear),
            ],
        );
        assert_eq!(sample_animation(&animation, tick(39)), Some(10.0));
        assert_eq!(sample_animation(&animation, tick(40)), Some(90.0));
        assert_eq!(sample_animation(&animation, tick(50)), Some(105.0));
        assert_eq!(sample_animation(&animation, tick(80)), Some(120.0));
    }

    #[test]
    fn visual_bindings_respect_boundaries_and_draw_order() {
        let frame = frame_with(
            vec![
                ("bg", Clip::Visual(visual("bg", "asset.bg", 0, 100, 0, 0))),
                (
                    "char",
                    Clip::Visual(visual("char", "asset.char", 10, 50, 10, 0)),
                ),
                ("ui", Clip::Visual(visual("ui", "asset.ui", 10, 50, 10, 5))),
                ("cg", Clip::Visual(visual("cg", "asset.cg", 0, 100, -1, 0))),
            ],
            Vec::new(),
        );

        let before = evaluate_frame(&frame, tick(9));
        assert_eq!(
            before
                .visuals
                .iter()
                .map(|visual| visual.clip_id.as_str())
                .collect::<Vec<_>>(),
            vec!["cg", "bg"]
        );
        let at_start = evaluate_frame(&frame, tick(10));
        assert_eq!(
            at_start
                .visuals
                .iter()
                .map(|visual| visual.clip_id.as_str())
                .collect::<Vec<_>>(),
            vec!["cg", "bg", "char", "ui"]
        );
        let at_end = evaluate_frame(&frame, tick(50));
        assert_eq!(
            at_end
                .visuals
                .iter()
                .map(|visual| visual.clip_id.as_str())
                .collect::<Vec<_>>(),
            vec!["cg", "bg"]
        );
    }

    #[test]
    fn animation_mix_order_is_priority_then_declaration_order() {
        let base_visual = Clip::Visual(visual("hero", "asset.hero", 0, 100, 0, 0));

        let mut low = animation(
            "anim.low",
            "hero",
            AnimatableProperty::Opacity,
            0,
            100,
            vec![keyframe(0, 0.2, Easing::Linear)],
        );
        low.priority = 0;
        low.blend = AnimationBlend::Override;

        let mut high = animation(
            "anim.high",
            "hero",
            AnimatableProperty::Opacity,
            0,
            100,
            vec![keyframe(0, 0.8, Easing::Linear)],
        );
        high.priority = 5;
        high.blend = AnimationBlend::Override;

        let frame = frame_with(
            vec![("hero", base_visual.clone())],
            vec![
                ("anim.high", Clip::Animation(high.clone())),
                ("anim.low", Clip::Animation(low.clone())),
            ],
        );
        let snapshot = evaluate_frame(&frame, tick(0));
        assert_eq!(snapshot.visuals[0].opacity, 0.8);

        // Higher priority applies later regardless of declaration order.
        let reversed = frame_with(
            vec![("hero", base_visual)],
            vec![
                ("anim.low", Clip::Animation(low)),
                ("anim.high", Clip::Animation(high)),
            ],
        );
        assert_eq!(evaluate_frame(&reversed, tick(0)).visuals[0].opacity, 0.8);
    }

    #[test]
    fn same_priority_tie_breaks_by_later_declaration() {
        let mut first = animation(
            "anim.first",
            "hero",
            AnimatableProperty::X,
            0,
            100,
            vec![keyframe(0, 10.0, Easing::Linear)],
        );
        first.priority = 2;
        let mut second = animation(
            "anim.second",
            "hero",
            AnimatableProperty::X,
            0,
            100,
            vec![keyframe(0, 30.0, Easing::Linear)],
        );
        second.priority = 2;
        let frame = frame_with(
            vec![(
                "hero",
                Clip::Visual(visual("hero", "asset.hero", 0, 100, 0, 0)),
            )],
            vec![
                ("anim.first", Clip::Animation(first)),
                ("anim.second", Clip::Animation(second)),
            ],
        );
        assert_eq!(evaluate_frame(&frame, tick(0)).visuals[0].x, 30.0);
    }

    #[test]
    fn additive_weighted_and_scale_multiplier_semantics() {
        let mut base = visual("hero", "asset.hero", 0, 100, 0, 0);
        base.opacity = 0.2;
        base.transform.x = 100.0;
        base.transform.scale_x = 2.0;
        base.transform.scale_y = 0.5;

        let mut add = animation(
            "anim.add",
            "hero",
            AnimatableProperty::X,
            0,
            100,
            vec![keyframe(0, 20.0, Easing::Linear)],
        );
        add.blend = AnimationBlend::Additive;
        add.weight = 0.5;

        let mut weighted = animation(
            "anim.weighted",
            "hero",
            AnimatableProperty::Opacity,
            0,
            100,
            vec![keyframe(0, 1.0, Easing::Linear)],
        );
        weighted.blend = AnimationBlend::Weighted;
        weighted.weight = 0.25;

        let mut scale = animation(
            "anim.scale",
            "hero",
            AnimatableProperty::Scale,
            0,
            100,
            vec![keyframe(0, 3.0, Easing::Linear)],
        );
        scale.blend = AnimationBlend::Override;

        let frame = frame_with(
            vec![("hero", Clip::Visual(base))],
            vec![
                ("anim.add", Clip::Animation(add)),
                ("anim.weighted", Clip::Animation(weighted)),
                ("anim.scale", Clip::Animation(scale)),
            ],
        );
        let evaluated = &evaluate_frame(&frame, tick(0)).visuals[0];
        assert_eq!(evaluated.x, 110.0);
        assert!((evaluated.opacity - 0.4).abs() < 1e-6);
        assert_eq!(evaluated.scale_x, 6.0);
        assert_eq!(evaluated.scale_y, 1.5);
    }

    #[test]
    fn animation_only_contributes_while_target_is_active() {
        let base = Clip::Visual(visual("hero", "asset.hero", 50, 100, 0, 0));
        let anim = animation(
            "anim.fade",
            "hero",
            AnimatableProperty::Opacity,
            0,
            100,
            vec![keyframe(0, 0.0, Easing::Linear)],
        );
        let frame = frame_with(
            vec![("hero", base)],
            vec![("anim.fade", Clip::Animation(anim))],
        );
        let snapshot = evaluate_frame(&frame, tick(0));
        assert!(snapshot.visuals.is_empty());
        let active = evaluate_frame(&frame, tick(60));
        assert_eq!(active.visuals.len(), 1);
        assert_eq!(active.visuals[0].opacity, 0.0);
    }

    #[test]
    fn snapshot_roundtrips_deterministically() {
        let frame = frame_with(
            vec![(
                "hero",
                Clip::Visual(visual("hero", "asset.hero", 0, 100, 0, 0)),
            )],
            vec![(
                "anim",
                Clip::Animation(animation(
                    "anim",
                    "hero",
                    AnimatableProperty::Y,
                    0,
                    100,
                    vec![
                        keyframe(0, 0.0, Easing::Linear),
                        keyframe(100, 50.0, Easing::Linear),
                    ],
                )),
            )],
        );
        let first = evaluate_frame(&frame, tick(50));
        let second = evaluate_frame(&frame, tick(50));
        assert_eq!(first, second);
        let json = serde_json::to_string(&first).unwrap();
        let reparsed: SceneSnapshot = serde_json::from_str(&json).unwrap();
        assert_eq!(reparsed, first);
    }
}
