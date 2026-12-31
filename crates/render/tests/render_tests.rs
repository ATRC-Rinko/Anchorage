//! Headless GPU tests for the wgpu renderer.
//!
//! Tests skip cleanly when no GPU adapter is available (for example on a CI
//! runner without a graphics device); the acceptance evidence for GPU pixel
//! goldens is collected separately on the R1 reference machine.

use framecore_core::{
    AssetId, Clip, ClipId, Frame, FrameId, TextClip, Tick, Timebase, Track, TrackId, TrackKind,
    Transform2D, VisualClip,
};
use framecore_render::{
    RenderBackend, RenderConfig, RenderError, RgbaImage, TextStyle, WgpuRenderer, decode_png,
};
use framecore_runtime::FramePresentation;
use std::sync::{Mutex, MutexGuard, OnceLock};

const FONT: &[u8] = include_bytes!("../../../assets/fonts/PressStart2P-Regular.ttf");

/// Serialize headless device creation across test threads to avoid driver-level
/// contention when several wgpu instances are created concurrently.
fn gpu_lock() -> MutexGuard<'static, ()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn renderer_or_skip(config: RenderConfig) -> Option<WgpuRenderer> {
    match WgpuRenderer::new(config, Some(FONT)) {
        Ok(renderer) => Some(renderer),
        Err(RenderError::NoAdapter(_)) => None,
        Err(error) => panic!("renderer initialization failed: {error}"),
    }
}

fn visual_frame(visuals: Vec<VisualClip>, text: Option<TextClip>) -> Frame {
    let mut tracks = vec![Track {
        id: TrackId::new("track.visual").unwrap(),
        name: "Visual".to_string(),
        kind: TrackKind::Visual,
        clips: visuals.into_iter().map(Clip::Visual).collect(),
    }];
    if let Some(text) = text {
        tracks.push(Track {
            id: TrackId::new("track.text").unwrap(),
            name: "Text".to_string(),
            kind: TrackKind::Text,
            clips: vec![Clip::Text(text)],
        });
    }
    Frame {
        id: FrameId::new("frame.render_test").unwrap(),
        name: "Render Test".to_string(),
        duration: Tick::new(100),
        tracks,
        markers: Vec::new(),
    }
}

fn visual(id: &str, asset: &str, start: u64, end: u64, layer: i32) -> VisualClip {
    VisualClip {
        id: ClipId::new(id).unwrap(),
        asset_id: AssetId::new(asset).unwrap(),
        start: Tick::new(start),
        end: Tick::new(end),
        layer,
        z_order: 0,
        opacity: 1.0,
        transform: Transform2D::default(),
        visible: true,
    }
}

fn solid_rgba(width: u32, height: u32, rgba: [u8; 4]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity((width * height * 4) as usize);
    for _ in 0..width * height {
        bytes.extend_from_slice(&rgba);
    }
    bytes
}

#[test]
fn clear_snapshot_produces_expected_background() {
    let _guard = gpu_lock();
    let config = RenderConfig {
        width: 8,
        height: 8,
        clear_color: [0.0, 0.0, 0.0, 1.0],
        ..RenderConfig::default()
    };
    let Some(mut renderer) = renderer_or_skip(config) else {
        return;
    };
    assert_eq!(renderer.backend_name(), "wgpu");
    let frame = visual_frame(Vec::new(), None);
    let presentation = FramePresentation::new(frame, Timebase::new(600, 60).unwrap());
    let image = renderer
        .render_snapshot(&presentation.snapshot_at(Tick::ZERO))
        .unwrap();
    assert_eq!(image.pixel(0, 0), Some([0, 0, 0, 255]));
    assert_eq!(image.pixel(7, 7), Some([0, 0, 0, 255]));
}

#[test]
fn renders_opaque_sprite_and_premultiplied_alpha() {
    let _guard = gpu_lock();
    let config = RenderConfig {
        width: 16,
        height: 16,
        clear_color: [0.0, 0.0, 0.0, 1.0],
        ..RenderConfig::default()
    };
    let Some(mut renderer) = renderer_or_skip(config) else {
        return;
    };
    let red = solid_rgba(16, 16, [255, 0, 0, 255]);
    renderer
        .register_image_srgb(AssetId::new("asset.red").unwrap(), 16, 16, &red)
        .unwrap();

    let frame = visual_frame(vec![visual("clip.red", "asset.red", 0, 100, 0)], None);
    let presentation = FramePresentation::new(frame, Timebase::new(600, 60).unwrap());
    let image = renderer
        .render_snapshot(&presentation.snapshot_at(Tick::ZERO))
        .unwrap();
    assert_eq!(image.pixel(8, 8), Some([255, 0, 0, 255]));

    // Half-opacity red over black: linear 0.5 -> sRGB ~188.
    let mut half_frame = visual_frame(vec![visual("clip.red", "asset.red", 0, 100, 0)], None);
    if let Clip::Visual(clip) = &mut half_frame.tracks[0].clips[0] {
        clip.opacity = 0.5;
    }
    let presentation = FramePresentation::new(half_frame, Timebase::new(600, 60).unwrap());
    let image = renderer
        .render_snapshot(&presentation.snapshot_at(Tick::ZERO))
        .unwrap();
    let pixel = image.pixel(8, 8).unwrap();
    assert!((180..=195).contains(&pixel[0]), "sRGB red was {}", pixel[0]);
    assert_eq!(pixel[1], 0);
    assert_eq!(pixel[2], 0);
    assert_eq!(pixel[3], 255);
}

#[test]
fn later_visual_in_snapshot_order_draws_on_top() {
    let _guard = gpu_lock();
    let config = RenderConfig {
        width: 16,
        height: 16,
        clear_color: [0.0, 0.0, 0.0, 1.0],
        ..RenderConfig::default()
    };
    let Some(mut renderer) = renderer_or_skip(config) else {
        return;
    };
    let red = solid_rgba(16, 16, [255, 0, 0, 255]);
    let blue = solid_rgba(16, 16, [0, 0, 255, 255]);
    renderer
        .register_image_srgb(AssetId::new("asset.red").unwrap(), 16, 16, &red)
        .unwrap();
    renderer
        .register_image_srgb(AssetId::new("asset.blue").unwrap(), 16, 16, &blue)
        .unwrap();

    let frame = visual_frame(
        vec![
            visual("clip.blue", "asset.blue", 0, 100, 5),
            visual("clip.red", "asset.red", 0, 100, 1),
        ],
        None,
    );
    let presentation = FramePresentation::new(frame, Timebase::new(600, 60).unwrap());
    let image = renderer
        .render_snapshot(&presentation.snapshot_at(Tick::ZERO))
        .unwrap();
    assert_eq!(image.pixel(8, 8), Some([0, 0, 255, 255]));
}

#[test]
fn scale_transform_and_missing_image_are_handled() {
    let _guard = gpu_lock();
    let config = RenderConfig {
        width: 16,
        height: 16,
        clear_color: [0.0, 0.0, 0.0, 1.0],
        ..RenderConfig::default()
    };
    let Some(mut renderer) = renderer_or_skip(config) else {
        return;
    };
    let red = solid_rgba(16, 16, [255, 0, 0, 255]);
    renderer
        .register_image_srgb(AssetId::new("asset.red").unwrap(), 16, 16, &red)
        .unwrap();

    let mut clip = visual("clip.red", "asset.red", 0, 100, 0);
    clip.transform.scale_x = 0.5;
    clip.transform.scale_y = 0.5;
    let frame = visual_frame(vec![clip], None);
    let presentation = FramePresentation::new(frame, Timebase::new(600, 60).unwrap());
    let image = renderer
        .render_snapshot(&presentation.snapshot_at(Tick::ZERO))
        .unwrap();
    assert_eq!(image.pixel(8, 8), Some([255, 0, 0, 255]));
    assert_eq!(image.pixel(1, 1), Some([0, 0, 0, 255]));

    let missing_frame = visual_frame(
        vec![visual("clip.missing", "asset.missing", 0, 100, 0)],
        None,
    );
    let presentation = FramePresentation::new(missing_frame, Timebase::new(600, 60).unwrap());
    let image = renderer
        .render_snapshot(&presentation.snapshot_at(Tick::ZERO))
        .unwrap();
    assert_eq!(image.pixel(8, 8), Some([0, 0, 0, 255]));
}

#[test]
fn renders_text_glyphs_into_the_atlas() {
    let _guard = gpu_lock();
    let config = RenderConfig {
        width: 64,
        height: 32,
        clear_color: [0.0, 0.0, 0.0, 1.0],
        text_style: TextStyle {
            font_size: 16.0,
            color: [1.0, 1.0, 1.0],
            origin_x: 4.0,
            origin_y: 4.0,
            line_height: 20.0,
        },
    };
    let Some(mut renderer) = renderer_or_skip(config) else {
        return;
    };
    let text = TextClip {
        id: ClipId::new("clip.text").unwrap(),
        start: Tick::ZERO,
        end: Tick::new(100),
        speaker: None,
        content: "A".to_string(),
        chars_per_second: 120.0,
    };
    let frame = visual_frame(Vec::new(), Some(text));
    let presentation = FramePresentation::new(frame, Timebase::new(120, 60).unwrap());
    // Timebase 120 ticks/s: typing_ticks = ceil(1 * 120 / 120) = 1; completed at tick 2.
    let snapshot = presentation.snapshot_at(Tick::new(3));
    assert_eq!(snapshot.texts[0].visible_text, "A");
    let image = renderer.render_snapshot(&snapshot).unwrap();
    let lit = image
        .pixels
        .chunks_exact(4)
        .filter(|pixel| pixel[0] > 0 || pixel[1] > 0 || pixel[2] > 0)
        .count();
    assert!(lit > 0, "text glyph should produce visible pixels");
}

#[test]
fn png_roundtrip_and_png_registration() {
    let _guard = gpu_lock();
    let source = RgbaImage::new(
        2,
        2,
        vec![255, 0, 0, 255, 0, 255, 0, 128, 0, 0, 255, 255, 9, 8, 7, 0],
    )
    .unwrap();
    let encoded = source.to_png_bytes().unwrap();
    assert!(encoded.starts_with(&[0x89, b'P', b'N', b'G']));
    let decoded = decode_png(&encoded).unwrap();
    assert_eq!(decoded, source);

    let config = RenderConfig {
        width: 16,
        height: 16,
        ..RenderConfig::default()
    };
    let Some(mut renderer) = renderer_or_skip(config) else {
        return;
    };
    let png16 = RgbaImage::new(16, 16, solid_rgba(16, 16, [0, 255, 0, 255]))
        .unwrap()
        .to_png_bytes()
        .unwrap();
    renderer
        .register_png(AssetId::new("asset.green").unwrap(), &png16)
        .unwrap();
}
