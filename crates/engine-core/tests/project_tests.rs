//! Integration tests for the schema-v0 project model and its validation rules.

use framecore_core::{AssetId, CURRENT_SCHEMA_VERSION, Clip, ClipId, Project, Tick, TrackKind};

fn hello() -> Project {
    serde_json::from_str(include_str!("../../../examples/hello/project.json"))
        .expect("hello fixture must parse")
}

#[test]
fn hello_fixture_is_valid_and_roundtrips() {
    let project = hello();
    assert_eq!(project.validate(), Ok(()));

    let json = serde_json::to_string_pretty(&project).unwrap();
    let reparsed: Project = serde_json::from_str(&json).unwrap();
    assert_eq!(project, reparsed);
    assert_eq!(reparsed.validate(), Ok(()));
}

#[test]
fn fixture_has_the_expected_story_structure() {
    let project = hello();
    assert_eq!(project.story.nodes.len(), 1);
    let frame = &project.story.nodes[0].sequence.frames[0];
    assert_eq!(frame.tracks.len(), 5);
    assert_eq!(
        frame
            .tracks
            .iter()
            .map(|track| track.clips.len())
            .sum::<usize>(),
        5
    );
    assert_eq!(frame.markers.len(), 1);
}

#[test]
fn clip_end_outside_frame_is_rejected() {
    let mut project = hello();
    if let Clip::Visual(clip) = &mut project.story.nodes[0].sequence.frames[0].tracks[0].clips[0] {
        clip.end = Tick::new(1801);
    } else {
        panic!("expected the background clip to be visual");
    }

    let issues = project.validate().unwrap_err();
    assert!(
        issues
            .iter()
            .any(|issue| issue.path == "story.nodes[0].sequence.frames[0].tracks[0].clips[0].end")
    );
}

#[test]
fn clip_on_wrong_track_kind_is_rejected() {
    let mut project = hello();
    project.story.nodes[0].sequence.frames[0].tracks[3].kind = TrackKind::Visual;
    let issues = project.validate().unwrap_err();
    assert!(
        issues
            .iter()
            .any(|issue| issue.path == "story.nodes[0].sequence.frames[0].tracks[3].clips[0].type")
    );
}

#[test]
fn unknown_asset_reference_is_rejected() {
    let mut project = hello();
    if let Clip::Visual(clip) = &mut project.story.nodes[0].sequence.frames[0].tracks[0].clips[0] {
        clip.asset_id = AssetId::new("asset.missing").unwrap();
    } else {
        panic!("expected the background clip to be visual");
    }

    let issues = project.validate().unwrap_err();
    assert!(issues.iter().any(|issue| {
        issue.path == "story.nodes[0].sequence.frames[0].tracks[0].clips[0].asset_id"
    }));
}

#[test]
fn duplicate_asset_ids_are_rejected() {
    let mut project = hello();
    project.assets[1].id = project.assets[0].id.clone();
    let issues = project.validate().unwrap_err();
    assert!(issues.iter().any(|issue| issue.path == "assets[1].id"));
}

#[test]
fn unsafe_asset_paths_are_rejected() {
    for unsafe_path in [
        "../escape.png",
        "/absolute.png",
        "assets\\image.png",
        "./image.png",
    ] {
        let mut project = hello();
        project.assets[0].path = unsafe_path.to_string();
        let issues = project.validate().unwrap_err();
        assert!(
            issues.iter().any(|issue| issue.path == "assets[0].path"),
            "path {unsafe_path:?} should be rejected"
        );
    }
}

#[test]
fn animation_target_and_keyframe_order_are_validated() {
    let mut project = hello();
    if let Clip::Animation(clip) = &mut project.story.nodes[0].sequence.frames[0].tracks[2].clips[0]
    {
        clip.target = ClipId::new("clip.missing").unwrap();
        clip.keyframes[1].at = Tick::ZERO;
    } else {
        panic!("expected the entrance clip to be an animation");
    }

    let issues = project.validate().unwrap_err();
    assert!(issues.iter().any(|issue| {
        issue.path == "story.nodes[0].sequence.frames[0].tracks[2].clips[0].target"
    }));
    assert!(issues.iter().any(|issue| {
        issue.path == "story.nodes[0].sequence.frames[0].tracks[2].clips[0].keyframes[1].at"
    }));
}

#[test]
fn unsupported_schema_version_is_rejected() {
    let mut project = hello();
    project.schema_version = CURRENT_SCHEMA_VERSION + 1;
    let issues = project.validate().unwrap_err();
    assert!(issues.iter().any(|issue| issue.path == "schema_version"));
}

#[test]
fn malformed_or_unknown_fields_fail_to_parse() {
    let fixture = include_str!("../../../examples/hello/project.json");
    let wrong_enum = fixture.replace("\"kind\": \"visual\"", "\"kind\": \"nonsense\"");
    assert_ne!(fixture, wrong_enum);
    assert!(serde_json::from_str::<Project>(&wrong_enum).is_err());

    let unknown_field = fixture.replace(
        "\"name\": \"Hello FrameCore\"",
        "\"name\": \"Hello FrameCore\", \"mystery\": true",
    );
    assert_ne!(fixture, unknown_field);
    assert!(serde_json::from_str::<Project>(&unknown_field).is_err());
}
