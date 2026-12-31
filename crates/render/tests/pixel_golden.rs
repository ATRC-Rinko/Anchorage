//! T1.9 GPU pixel golden tests, frozen on R1 (NVIDIA RTX 5080, Vulkan,
//! driver 32.0.16.2124 — see ADR-0007).
//!
//! Each test renders the acceptance fixture at a frozen tick and compares the
//! result against a golden PNG committed under `tests/golden/`. Tolerance
//! follows acceptance rule 5: per-channel absolute error ≤ 2/255 and failing
//! pixels ≤ 0.5% of the image.
//!
//! On machines without a GPU adapter, tests print a clear skip message instead
//! of failing. On other GPUs, small driver-level differences are allowed by the
//! tolerance but a failure here may also mean the machine is not R1.

use std::path::{Path, PathBuf};

use framecore_core::{Project, Tick, Timebase};
use framecore_render::{RenderBackend, RenderConfig, RenderError, WgpuRenderer};
use framecore_runtime::FramePresentation;

const ACCEPTANCE: &str = include_str!("../../../examples/acceptance/project.json");
const FONT: &[u8] = include_bytes!("../../../assets/fonts/ZCOOLQingKeHuangYou-Regular.ttf");

const GOLDEN_TICKS: [u64; 5] = [250, 550, 850, 950, 1075];

/// Fixture paths are relative to the package root (`crates/render`), which is
/// the working directory cargo uses when running integration tests. No build
/// or runtime environment macros are used anywhere in this crate.
fn golden_path(tick: u64) -> PathBuf {
    Path::new("tests/golden").join(format!("acceptance-{tick}.png"))
}

fn decode_png_rgba(bytes: &[u8]) -> framecore_render::RgbaImage {
    framecore_render::decode_png(bytes).expect("golden PNG must decode")
}

fn compare_with_tolerance(
    rendered: &framecore_render::RgbaImage,
    golden: &framecore_render::RgbaImage,
) -> (usize, usize) {
    assert_eq!(rendered.width, golden.width, "width mismatch");
    assert_eq!(rendered.height, golden.height, "height mismatch");
    let total = (rendered.width as usize) * (rendered.height as usize);
    let mut failing = 0usize;
    for (left, right) in rendered
        .pixels
        .chunks_exact(4)
        .zip(golden.pixels.chunks_exact(4))
    {
        if left.iter().zip(right.iter()).any(|(l, r)| {
            let diff = i32::from(*l) - i32::from(*r);
            diff.abs() > 2
        }) {
            failing += 1;
        }
    }
    (total, failing)
}

#[test]
fn acceptance_pixels_match_goldens_on_r1() {
    let _guard = gpu_lock();
    let project: Project = serde_json::from_str(ACCEPTANCE).unwrap();
    let frame = project.story.nodes[0].sequence.frames[0].clone();
    let presentation = FramePresentation::new(frame.clone(), Timebase::new(600, 60).unwrap());

    let config = RenderConfig {
        width: project.settings.resolution.width,
        height: project.settings.resolution.height,
        ..RenderConfig::default()
    };
    let mut renderer = match WgpuRenderer::new(config, Some(FONT)) {
        Ok(renderer) => renderer,
        Err(RenderError::NoAdapter(message)) => {
            println!("skipping pixel goldens: no GPU adapter ({message})");
            return;
        }
        Err(error) => panic!("renderer initialization failed: {error}"),
    };

    for (asset_kind, id, path) in [
        (
            "background",
            "asset.bg.classroom",
            "../../examples/acceptance/assets/backgrounds/classroom.png",
        ),
        (
            "character",
            "asset.char.heroine",
            "../../examples/acceptance/assets/characters/heroine.png",
        ),
        (
            "character",
            "asset.char.classmate",
            "../../examples/acceptance/assets/characters/classmate.png",
        ),
        (
            "cg",
            "asset.cg.flashback",
            "../../examples/acceptance/assets/cg/flashback_frame.png",
        ),
    ] {
        let _ = asset_kind;
        let png = std::fs::read(Path::new(path))
            .unwrap_or_else(|error| panic!("failed to read fixture asset {id}: {error}"));
        renderer
            .register_png(framecore_core::AssetId::new(id).unwrap(), &png)
            .unwrap_or_else(|error| panic!("failed to register {id}: {error}"));
    }

    for tick in GOLDEN_TICKS {
        let snapshot = presentation.snapshot_at(Tick::new(tick));
        let rendered = renderer
            .render_snapshot(&snapshot)
            .unwrap_or_else(|error| panic!("render at tick {tick} failed: {error}"));
        let golden_bytes = std::fs::read(golden_path(tick))
            .unwrap_or_else(|error| panic!("failed to read golden for tick {tick}: {error}"));
        let golden = decode_png_rgba(&golden_bytes);
        let (total, failing) = compare_with_tolerance(&rendered, &golden);
        let ratio = failing as f64 / total as f64;
        assert!(
            ratio <= 0.005,
            "tick {tick}: {failing}/{total} pixels ({:.3}%) exceed tolerance 2/255",
            ratio * 100.0
        );
    }
}

fn gpu_lock() -> std::sync::MutexGuard<'static, ()> {
    use std::sync::{Mutex, OnceLock};
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}
