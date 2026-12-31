//! Integration tests for the schema-v1 project model, validation and migration.

use framecore_core::{
    AnimatableProperty, AnimationBlend, AssetId, CURRENT_SCHEMA_VERSION, Clip, ClipId,
    CubicBezierParams, Easing, Keyframe, MigrationError, Project, Tick, TrackKind,
    migrate_project_str,
};

const HELLO_V0: &str = include_str!("../../../examples/hello/project.v0.json");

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
    assert!(issues[0].message.contains("framecore migrate"));
}

#[test]
fn fixed_v0_fixture_is_preserved_and_requires_migration() {
    let v0: Project = serde_json::from_str(HELLO_V0).expect("v0 fixture remains parseable as data");
    assert_eq!(v0.schema_version, 0);
    let issues = v0.validate().unwrap_err();
    assert!(issues.iter().any(|issue| issue.path == "schema_version"));
}

#[test]
fn v0_fixture_migrates_to_the_v1_example() {
    let migrated = migrate_project_str(HELLO_V0).expect("v0 fixture must migrate");
    assert_eq!(migrated.schema_version, CURRENT_SCHEMA_VERSION);
    assert_eq!(migrated.validate(), Ok(()));
    assert_eq!(migrated, hello());

    let serialized = serde_json::to_string_pretty(&migrated).unwrap();
    let reparsed: Project = serde_json::from_str(&serialized).unwrap();
    assert_eq!(reparsed, migrated);

    let migrated_again = migrate_project_str(&serialized).unwrap();
    assert_eq!(migrated_again, migrated);
}

#[test]
fn migration_rejects_missing_invalid_and_newer_versions() {
    let missing = HELLO_V0.replace("  \"schema_version\": 0,\n", "");
    assert_ne!(missing, HELLO_V0);
    assert!(matches!(
        migrate_project_str(&missing),
        Err(MigrationError::MissingSchemaVersion)
    ));

    let invalid = HELLO_V0.replace("\"schema_version\": 0", "\"schema_version\": \"zero\"");
    assert!(matches!(
        migrate_project_str(&invalid),
        Err(MigrationError::InvalidSchemaVersion)
    ));

    let newer = HELLO_V0.replace("\"schema_version\": 0", "\"schema_version\": 2");
    assert!(matches!(
        migrate_project_str(&newer),
        Err(MigrationError::UnsupportedSchemaVersion { found: 2, .. })
    ));
}

#[test]
fn migration_validates_the_migrated_document() {
    let broken = HELLO_V0.replace("\"end\": 1800,", "\"end\": 999999,");
    assert_ne!(broken, HELLO_V0);
    match migrate_project_str(&broken) {
        Err(MigrationError::Validation(issues)) => assert!(issues.iter().any(|issue| {
            issue.path == "story.nodes[0].sequence.frames[0].tracks[0].clips[0].end"
        })),
        other => panic!("expected validation failure, got {other:?}"),
    }
}

fn first_animation_mut(project: &mut Project) -> &mut framecore_core::AnimationClip {
    if let Clip::Animation(clip) = &mut project.story.nodes[0].sequence.frames[0].tracks[2].clips[0]
    {
        clip
    } else {
        panic!("expected the entrance clip to be an animation");
    }
}

#[test]
fn cubic_bezier_easing_roundtrips_and_validates_control_points() {
    let params = CubicBezierParams {
        x1: 0.25,
        y1: 0.1,
        x2: 0.25,
        y2: 1.0,
    };
    let mut project = hello();
    first_animation_mut(&mut project).keyframes[0].easing = Easing::CubicBezier(params);
    assert_eq!(project.validate(), Ok(()));

    let json = serde_json::to_string(&project).unwrap();
    assert!(json.contains("\"cubic_bezier\""));
    let reparsed: Project = serde_json::from_str(&json).unwrap();
    assert_eq!(reparsed, project);

    let mut invalid = hello();
    first_animation_mut(&mut invalid).keyframes[0].easing =
        Easing::CubicBezier(CubicBezierParams { x1: -0.1, ..params });
    let issues = invalid.validate().unwrap_err();
    assert!(issues.iter().any(|issue| {
        issue.path == "story.nodes[0].sequence.frames[0].tracks[2].clips[0].keyframes[0].easing.x1"
    }));

    let mut invalid_x2 = hello();
    first_animation_mut(&mut invalid_x2).keyframes[0].easing =
        Easing::CubicBezier(CubicBezierParams { x2: 1.5, ..params });
    let issues = invalid_x2.validate().unwrap_err();
    assert!(issues.iter().any(|issue| {
        issue.path == "story.nodes[0].sequence.frames[0].tracks[2].clips[0].keyframes[0].easing.x2"
    }));
}

#[test]
fn animation_mix_fields_validate_and_deserialize() {
    let mut project = hello();
    {
        let animation = first_animation_mut(&mut project);
        animation.priority = -5;
        animation.blend = AnimationBlend::Additive;
        animation.weight = 0.25;
    }
    assert_eq!(project.validate(), Ok(()));
    let json = serde_json::to_string(&project).unwrap();
    assert!(json.contains("\"blend\":\"additive\""));
    let reparsed: Project = serde_json::from_str(&json).unwrap();
    assert_eq!(reparsed, project);

    let mut invalid = hello();
    first_animation_mut(&mut invalid).weight = 1.5;
    let issues = invalid.validate().unwrap_err();
    assert!(issues.iter().any(|issue| {
        issue.path == "story.nodes[0].sequence.frames[0].tracks[2].clips[0].weight"
    }));

    let mut invalid_blend = hello();
    first_animation_mut(&mut invalid_blend).blend = AnimationBlend::Weighted;
    first_animation_mut(&mut invalid_blend).weight = f32::NAN;
    let issues = invalid_blend.validate().unwrap_err();
    assert!(issues.iter().any(|issue| {
        issue.path == "story.nodes[0].sequence.frames[0].tracks[2].clips[0].weight"
    }));

    let unknown_blend = include_str!("../../../examples/hello/project.json")
        .replace("\"blend\": \"override\"", "\"blend\": \"nonsense\"");
    assert!(serde_json::from_str::<Project>(&unknown_blend).is_err());
}

#[test]
fn keyframe_values_are_range_checked_per_property() {
    let mut project = hello();
    {
        let animation = first_animation_mut(&mut project);
        animation.property = AnimatableProperty::Opacity;
        animation.keyframes = vec![Keyframe {
            at: Tick::ZERO,
            value: 1.25,
            easing: Easing::Linear,
        }];
    }
    let issues = project.validate().unwrap_err();
    assert!(issues.iter().any(|issue| {
        issue.path == "story.nodes[0].sequence.frames[0].tracks[2].clips[0].keyframes[0].value"
    }));

    let mut scale = hello();
    {
        let animation = first_animation_mut(&mut scale);
        animation.property = AnimatableProperty::Scale;
        animation.keyframes[0].value = -1.0;
    }
    let issues = scale.validate().unwrap_err();
    assert!(issues.iter().any(|issue| {
        issue.path == "story.nodes[0].sequence.frames[0].tracks[2].clips[0].keyframes[0].value"
    }));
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
