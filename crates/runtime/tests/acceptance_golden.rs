//! T1.9 logic golden tests for the acceptance fixture.
//!
//! These tests are pure data comparisons and must pass on any machine, with or
//! without a GPU. GPU pixel goldens are collected separately on R1 (see
//! `docs/planning/phase-1-g1-record.md`).

use framecore_core::{AnimatableProperty, AnimationBlend, Clip, Easing, Project, Tick, Timebase};
use framecore_runtime::{FramePresentation, FrameSession};

const ACCEPTANCE: &str = include_str!("../../../examples/acceptance/project.json");

fn presentation() -> FramePresentation {
    let project: Project = serde_json::from_str(ACCEPTANCE).expect("acceptance fixture parses");
    project.validate().expect("acceptance fixture validates");
    let frame = &project.story.nodes[0].sequence.frames[0];
    FramePresentation::new(frame.clone(), Timebase::new(600, 60).unwrap())
}

fn find_visual<'a>(
    snapshot: &'a framecore_runtime::RuntimeSnapshot,
    clip_id: &str,
) -> &'a framecore_animation::EvaluatedVisual {
    snapshot
        .visuals
        .iter()
        .find(|visual| visual.clip_id.as_str() == clip_id)
        .unwrap_or_else(|| panic!("visual `{clip_id}` not found"))
}

#[test]
fn acceptance_fixture_is_valid_and_complete() {
    let project: Project = serde_json::from_str(ACCEPTANCE).unwrap();
    assert_eq!(project.validate(), Ok(()));
    let frame = &project.story.nodes[0].sequence.frames[0];
    assert_eq!(frame.duration, Tick::new(1200));
    assert_eq!(frame.markers.len(), 3);
    let visual_clips = frame
        .tracks
        .iter()
        .flat_map(|track| &track.clips)
        .filter(|clip| matches!(clip, Clip::Visual(_)))
        .count();
    assert_eq!(visual_clips, 4, "bg + 2 characters + CG/UI expected");
    let text_clips = frame
        .tracks
        .iter()
        .flat_map(|track| &track.clips)
        .filter(|clip| matches!(clip, Clip::Text(_)))
        .count();
    assert_eq!(text_clips, 2);
    let animation_clips = frame
        .tracks
        .iter()
        .flat_map(|track| &track.clips)
        .filter(|clip| matches!(clip, Clip::Animation(_)))
        .count();
    assert_eq!(animation_clips, 6);
}

#[test]
fn a12_binding_boundaries_are_half_open() {
    let presentation = presentation();
    // heroine binds [100, 1200): not visible at 99, visible at 100 and 1199.
    let before = presentation.snapshot_at(Tick::new(99));
    assert!(
        before
            .visuals
            .iter()
            .all(|v| v.clip_id.as_str() != "clip.heroine")
    );
    assert!(
        before
            .visuals
            .iter()
            .any(|v| v.clip_id.as_str() == "clip.bg")
    );
    let at_start = presentation.snapshot_at(Tick::new(100));
    assert_eq!(
        at_start
            .visuals
            .iter()
            .map(|visual| visual.clip_id.as_str())
            .collect::<Vec<_>>(),
        vec!["clip.bg", "clip.heroine"]
    );
    let near_end = presentation.snapshot_at(Tick::new(1199));
    assert!(find_visual(&near_end, "clip.heroine").opacity > 0.99);
    // CG binds [800, 1000): visible at 799? no; at 800 yes; at 1000 gone.
    let before_cg = presentation.snapshot_at(Tick::new(799));
    assert!(
        before_cg
            .visuals
            .iter()
            .all(|v| v.clip_id.as_str() != "clip.flashback")
    );
    let at_cg = presentation.snapshot_at(Tick::new(800));
    assert!(
        at_cg
            .visuals
            .iter()
            .any(|v| v.clip_id.as_str() == "clip.flashback")
    );
    let after_cg = presentation.snapshot_at(Tick::new(1000));
    assert!(
        after_cg
            .visuals
            .iter()
            .all(|v| v.clip_id.as_str() != "clip.flashback")
    );
}

#[test]
fn a13_four_visuals_composite_simultaneously() {
    let presentation = presentation();
    let snapshot = presentation.snapshot_at(Tick::new(850));
    let ids: Vec<&str> = snapshot
        .visuals
        .iter()
        .map(|visual| visual.clip_id.as_str())
        .collect();
    assert_eq!(
        ids,
        vec![
            "clip.bg",
            "clip.heroine",
            "clip.classmate",
            "clip.flashback"
        ]
    );
    assert_eq!(find_visual(&snapshot, "clip.bg").layer, 0);
    assert_eq!(find_visual(&snapshot, "clip.flashback").layer, 20);
    assert!(find_visual(&snapshot, "clip.flashback").opacity > 0.0);
}

#[test]
fn a14_easings_and_blends_produce_golden_values() {
    let presentation = presentation();

    // Heroine fade-in [100, 400): keyframe [0..300] ease_out; at tick 250,
    // local = 150, p = 0.5, ease_out(0.5) = 0.75.
    let mid_fade = presentation.snapshot_at(Tick::new(250));
    let heroine = find_visual(&mid_fade, "clip.heroine");
    assert!(
        (heroine.opacity - 0.75).abs() < 1e-6,
        "opacity={}",
        heroine.opacity
    );

    // Classmate slide-in [400, 700): override x channel; at 550, local = 150,
    // p = 0.5, ease_in_out(0.5) = 0.5 -> sampled = -20 + (280 - -20) * 0.5 = 130.
    let mid_slide = presentation.snapshot_at(Tick::new(550));
    let classmate = find_visual(&mid_slide, "clip.classmate");
    assert!((classmate.x - 130.0).abs() < 1e-4, "x={}", classmate.x);

    // Additive breathing [400, 1200): at 700, local = 300 -> peak +6 * 0.5 = +3.
    let breathing = presentation.snapshot_at(Tick::new(700));
    let heroine = find_visual(&breathing, "clip.heroine");
    assert!((heroine.y - 43.0).abs() < 1e-4, "y={}", heroine.y);

    // Cubic bezier sway at classmate start: rotation exactly 4 degrees at p=0.
    let sway_start = presentation.snapshot_at(Tick::new(400));
    let classmate = find_visual(&sway_start, "clip.classmate");
    assert!((classmate.rotation_degrees - 4.0).abs() < 1e-6);

    // Weighted CG fade-in [800, 900): at 899, p = 0.99 -> 0.6 * 0.99 = 0.594;
    // at 900 fade_out (priority 1, override) takes over starting at 0.6.
    let cg_faded = presentation.snapshot_at(Tick::new(899));
    let flashback = find_visual(&cg_faded, "clip.flashback");
    assert!(
        (flashback.opacity - 0.594).abs() < 1e-5,
        "opacity={}",
        flashback.opacity
    );
    let cg_peak = presentation.snapshot_at(Tick::new(900));
    let flashback = find_visual(&cg_peak, "clip.flashback");
    assert!(
        (flashback.opacity - 0.6).abs() < 1e-6,
        "opacity={}",
        flashback.opacity
    );

    // Override fade-out (priority 1) wins over weighted fade-in at 950:
    // fade_out at local 50, p = 0.5, linear -> 0.3.
    let mid_fadeout = presentation.snapshot_at(Tick::new(950));
    let flashback = find_visual(&mid_fadeout, "clip.flashback");
    assert!(
        (flashback.opacity - 0.3).abs() < 1e-6,
        "opacity={}",
        flashback.opacity
    );
}

#[test]
fn a14_sampling_depends_only_on_tick() {
    let presentation = presentation();
    let first = presentation.snapshot_at(Tick::new(777));
    for _ in 0..3 {
        assert_eq!(presentation.snapshot_at(Tick::new(777)), first);
    }
}

#[test]
fn a15_text_states_and_cjk_prefixes() {
    let presentation = presentation();

    // Narration [0, 400), 15 chars (CJK), 15 chars/s, 600 t/s -> typing 600 ticks
    // > duration; typing is clipped by the binding end. At 200: elapsed 199 ->
    // floor(15 * 199 / 600) = 4 chars visible.
    let narration = &presentation.snapshot_at(Tick::new(200)).texts[0];
    assert_eq!(narration.state, framecore_text::TextState::Typing);
    assert_eq!(narration.visible_chars, 4);
    assert_eq!(narration.visible_text, "放学后的");

    // Dialogue [500, 1100): "你好，同学！Hello, World!" -> 19 chars,
    // 20 chars/s, 600 t/s -> typing 570 ticks, leaving = 10 ticks.
    let entering = &presentation.snapshot_at(Tick::new(500)).texts[1];
    assert_eq!(entering.state, framecore_text::TextState::Entering);
    assert_eq!(entering.visible_chars, 0);
    let typing = &presentation.snapshot_at(Tick::new(501)).texts[1];
    assert_eq!(typing.state, framecore_text::TextState::Typing);
    let last_typing = &presentation.snapshot_at(Tick::new(1070)).texts[1];
    assert_eq!(last_typing.state, framecore_text::TextState::Typing);
    assert_eq!(last_typing.visible_chars, 18);
    let done = &presentation.snapshot_at(Tick::new(1071)).texts[1];
    assert_eq!(done.state, framecore_text::TextState::Completed);
    assert_eq!(done.visible_chars, 19);
    assert_eq!(done.visible_text, "你好，同学！Hello, World!");
    let leaving = &presentation.snapshot_at(Tick::new(1090)).texts[1];
    assert_eq!(leaving.state, framecore_text::TextState::Leaving);
    let hidden = &presentation.snapshot_at(Tick::new(1100)).texts[1];
    assert_eq!(hidden.state, framecore_text::TextState::Hidden);
    assert_eq!(hidden.visible_chars, 0);

    // Every visible prefix is a valid code-point boundary of the full text.
    let full: Vec<char> = "你好，同学！Hello, World!".chars().collect();
    for tick in 500..1100 {
        let sample = &presentation.snapshot_at(Tick::new(tick)).texts[1];
        assert_eq!(
            sample.visible_text,
            full.iter()
                .take(sample.visible_chars as usize)
                .collect::<String>(),
            "tick {tick}"
        );
    }
}

#[test]
fn a16_repeated_playback_traces_are_identical() {
    let project: Project = serde_json::from_str(ACCEPTANCE).unwrap();
    let frame = project.story.nodes[0].sequence.frames[0].clone();
    let timebase = Timebase::new(600, 60).unwrap();

    fn run(frame: &framecore_core::Frame, timebase: Timebase) -> Vec<u64> {
        use framecore_runtime::ExitTrigger;
        let mut session = FrameSession::new(frame.clone(), timebase, ExitTrigger::Time);
        session.play().unwrap();
        while session.state() == framecore_runtime::PlaybackState::Playing {
            session.advance_ticks(17);
        }
        session
            .events()
            .iter()
            .map(|event| match event {
                framecore_runtime::SchedulerEvent::MarkerTriggered { at, .. } => at.get() * 7 + 1,
                framecore_runtime::SchedulerEvent::FrameCompleted { at } => at.get() * 7 + 2,
                _ => 0,
            })
            .collect()
    }

    let first = run(&frame, timebase);
    let second = run(&frame, timebase);
    assert_eq!(first, second);
    assert!(first.contains(&(500 * 7 + 1)));
    assert!(first.contains(&(800 * 7 + 1)));
    assert!(first.contains(&(1000 * 7 + 1)));
    assert!(first.contains(&(1200 * 7 + 2)));
}

#[test]
fn schema_v1_mix_fields_survive_fixture_roundtrip() {
    let project: Project = serde_json::from_str(ACCEPTANCE).unwrap();
    let json = serde_json::to_string_pretty(&project).unwrap();
    let reparsed: Project = serde_json::from_str(&json).unwrap();
    assert_eq!(project, reparsed);

    let frame = &project.story.nodes[0].sequence.frames[0];
    let breathe = frame
        .tracks
        .iter()
        .flat_map(|track| &track.clips)
        .find_map(|clip| match clip {
            Clip::Animation(animation) if animation.id.as_str() == "clip.heroine.breathe" => {
                Some(animation)
            }
            _ => None,
        })
        .unwrap();
    assert_eq!(breathe.blend, AnimationBlend::Additive);
    assert_eq!(breathe.weight, 0.5);
    assert_eq!(breathe.property, AnimatableProperty::Y);

    let sway = frame
        .tracks
        .iter()
        .flat_map(|track| &track.clips)
        .find_map(|clip| match clip {
            Clip::Animation(animation) if animation.id.as_str() == "clip.classmate.sway" => {
                Some(animation)
            }
            _ => None,
        })
        .unwrap();
    assert!(matches!(sway.keyframes[0].easing, Easing::CubicBezier(_)));
}
