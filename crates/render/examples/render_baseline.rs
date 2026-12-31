//! R1 baseline measurement for the Phase 1 acceptance fixture (T1.9).
//!
//! Usage (Release build, run from the repository root):
//!
//! ```powershell
//! cargo run --release -p framecore-render --example render_baseline -- `
//!   --project examples/acceptance/project.json `
//!   --frame frame.acceptance_main `
//!   --root examples/acceptance `
//!   --font assets/fonts/ZCOOLQingKeHuangYou-Regular.ttf `
//!   --iterations 240
//! ```
//!
//! Prints a JSON report with device creation, first render and steady-state
//! per-render statistics. No environment variables are read; all inputs come
//! from explicit command-line paths. Output is meant to be archived as G1
//! evidence (see `docs/planning/phase-1-t19-record.md`).

use std::path::PathBuf;
use std::time::Instant;

use framecore_asset::{AssetIndex, AssetLoader};
use framecore_core::{AssetKind, Project, Tick};
use framecore_render::{RenderBackend, RenderConfig, WgpuRenderer};
use framecore_runtime::FramePresentation;

#[derive(Debug, serde::Serialize)]
struct BaselineReport {
    adapter: String,
    resolution: [u32; 2],
    iterations: u32,
    warmup_iterations: u32,
    device_creation_ms: f64,
    asset_load_ms: f64,
    first_render_ms: f64,
    steady_mean_ms: f64,
    steady_p50_ms: f64,
    steady_p95_ms: f64,
    steady_min_ms: f64,
    steady_max_ms: f64,
    steady_fps_mean: f64,
}

fn percentile(sorted: &[f64], fraction: f64) -> f64 {
    let index = ((sorted.len() as f64 - 1.0) * fraction).round() as usize;
    sorted[index.min(sorted.len() - 1)]
}

fn main() {
    let mut project_path = PathBuf::from("examples/acceptance/project.json");
    let mut frame_id = String::from("frame.acceptance_main");
    let mut root: Option<PathBuf> = None;
    let mut font_path = PathBuf::from("assets/fonts/ZCOOLQingKeHuangYou-Regular.ttf");
    let mut iterations: u32 = 240;

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--project" => {
                project_path = PathBuf::from(args.next().expect("--project needs a value"))
            }
            "--frame" => frame_id = args.next().expect("--frame needs a value"),
            "--root" => root = Some(PathBuf::from(args.next().expect("--root needs a value"))),
            "--font" => font_path = PathBuf::from(args.next().expect("--font needs a value")),
            "--iterations" => {
                iterations = args
                    .next()
                    .expect("--iterations needs a value")
                    .parse()
                    .expect("--iterations must be an integer");
            }
            other => panic!("unknown argument `{other}`"),
        }
    }
    let warmup_iterations = iterations / 5;

    let text = std::fs::read_to_string(&project_path).expect("failed to read project");
    let project: Project = serde_json::from_str(&text).expect("failed to parse project");
    project.validate().expect("project validation failed");
    let frame = project
        .story
        .nodes
        .iter()
        .flat_map(|node| &node.sequence.frames)
        .find(|frame| frame.id.as_str() == frame_id)
        .cloned()
        .unwrap_or_else(|| panic!("frame `{frame_id}` does not exist"));

    let root = root.unwrap_or_else(|| {
        project_path
            .parent()
            .map(|parent| parent.to_path_buf())
            .unwrap_or_default()
    });

    let config = RenderConfig {
        width: project.settings.resolution.width,
        height: project.settings.resolution.height,
        ..RenderConfig::default()
    };

    let device_start = Instant::now();
    let font_bytes = std::fs::read(&font_path).expect("failed to read font");
    let mut renderer =
        WgpuRenderer::new(config.clone(), Some(&font_bytes)).expect("renderer init failed");
    let device_ms = device_start.elapsed().as_secs_f64() * 1000.0;

    let asset_start = Instant::now();
    let index = AssetIndex::from_project(&root, &project).expect("asset index failed");
    let loader = AssetLoader::new(index);
    for entry in loader.index().entries() {
        if entry.kind != AssetKind::Image {
            continue;
        }
        let asset = loader.load(&entry.id).expect("asset load failed");
        renderer
            .register_png(entry.id.clone(), &asset.bytes)
            .expect("asset registration failed");
    }
    let asset_ms = asset_start.elapsed().as_secs_f64() * 1000.0;

    let presentation = FramePresentation::new(frame, project.settings.timebase);
    let snapshot = presentation.snapshot_at(Tick::new(850));

    let first_start = Instant::now();
    let first_image = renderer.render_snapshot(&snapshot).expect("render failed");
    let first_ms = first_start.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(first_image.width, config.width);

    let mut samples = Vec::with_capacity(iterations as usize);
    for index in 0..iterations {
        let start = Instant::now();
        let image = renderer.render_snapshot(&snapshot).expect("render failed");
        let elapsed = start.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(image.width, config.width);
        if index >= warmup_iterations {
            samples.push(elapsed);
        }
    }
    samples.sort_by(|left, right| left.partial_cmp(right).unwrap());
    let steady_mean = samples.iter().sum::<f64>() / samples.len() as f64;

    let report = BaselineReport {
        adapter: renderer.adapter_name().to_string(),
        resolution: [config.width, config.height],
        iterations,
        warmup_iterations,
        device_creation_ms: device_ms,
        asset_load_ms: asset_ms,
        first_render_ms: first_ms,
        steady_mean_ms: steady_mean,
        steady_p50_ms: percentile(&samples, 0.50),
        steady_p95_ms: percentile(&samples, 0.95),
        steady_min_ms: *samples.first().unwrap(),
        steady_max_ms: *samples.last().unwrap(),
        steady_fps_mean: 1000.0 / steady_mean,
    };
    println!("{}", serde_json::to_string_pretty(&report).unwrap());
}
