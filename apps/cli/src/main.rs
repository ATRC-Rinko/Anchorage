//! FrameCore developer CLI: validate projects and inspect file-based configuration.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use framecore_asset::{AssetIndex, AssetLoader};
use framecore_config::EngineConfig;
use framecore_core::{AssetKind, Project, Tick, migrate_project_str};
use framecore_render::{RenderBackend, RenderConfig, WgpuRenderer};
use framecore_runtime::{
    ExitTrigger, FramePresentation, FrameSession, PlaybackState, SchedulerEvent,
};

#[derive(Debug, Parser)]
#[command(
    name = "framecore",
    version,
    about = "FrameCore developer CLI (config inspection, project validation and schema migration)"
)]
struct Cli {
    /// Path to the TOML configuration file. Runtime and debug switches are read
    /// only from configuration files, never from environment variables.
    #[arg(
        long,
        global = true,
        value_name = "FILE",
        default_value = "config/framecore.toml"
    )]
    config: PathBuf,

    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Load a FrameCore project file, validate it and print a summary.
    Check {
        /// Path to a project.json file.
        path: PathBuf,
    },
    /// Migrate a project file to the current schema version.
    Migrate {
        /// Path to the source project.json file.
        input: PathBuf,
        /// Path where the migrated project.json is written.
        output: PathBuf,
    },
    /// Evaluate the logical scene snapshot of a frame at a tick without a GPU.
    Snapshot {
        /// Path to a project.json file.
        path: PathBuf,
        /// Frame identifier to evaluate.
        frame: String,
        /// Frame-relative tick in the project timebase.
        tick: u64,
    },
    /// Index and load every asset listed by a project, reporting diagnostics.
    Assets {
        /// Path to a project.json file; asset paths resolve relative to its parent directory.
        path: PathBuf,
        /// Optional explicit asset root directory (overrides the project file's parent).
        #[arg(long, value_name = "DIR")]
        root: Option<PathBuf>,
    },
    /// Validate a project file and run a deterministic headless playback to the end.
    Play {
        /// Path to a project.json file.
        path: PathBuf,
        /// Frame identifier to play.
        frame: String,
    },
    /// Render a logical frame snapshot to a PNG screenshot using the wgpu backend.
    Render {
        /// Path to a project.json file; asset paths resolve relative to its parent directory.
        path: PathBuf,
        /// Frame identifier to render.
        frame: String,
        /// Frame-relative tick in the project timebase.
        tick: u64,
        /// Output PNG file path.
        output: PathBuf,
        /// Optional explicit asset root directory (overrides the project file's parent).
        #[arg(long, value_name = "DIR")]
        root: Option<PathBuf>,
        /// Optional TTF/OTF font path used to render text samples.
        #[arg(long, value_name = "FILE")]
        font: Option<PathBuf>,
    },
    /// Inspect configuration loaded from a TOML file.
    Config {
        #[command(subcommand)]
        command: ConfigCommand,
    },
}

#[derive(Debug, Subcommand)]
enum ConfigCommand {
    /// Print the effective configuration values.
    Show,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let config = match EngineConfig::load(&cli.config) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(1);
        }
    };

    match cli.command {
        Command::Check { path } => match check_project_file(&path) {
            Ok(summary) => {
                println!("{summary}");
                ExitCode::SUCCESS
            }
            Err(message) => {
                eprintln!("{message}");
                ExitCode::from(1)
            }
        },
        Command::Migrate { input, output } => match migrate_project_file(&input, &output) {
            Ok(summary) => {
                println!("{summary}");
                ExitCode::SUCCESS
            }
            Err(message) => {
                eprintln!("{message}");
                ExitCode::from(1)
            }
        },
        Command::Snapshot { path, frame, tick } => match snapshot_project_file(&path, &frame, tick)
        {
            Ok(json) => {
                println!("{json}");
                ExitCode::SUCCESS
            }
            Err(message) => {
                eprintln!("{message}");
                ExitCode::from(1)
            }
        },
        Command::Assets { path, root } => match check_assets_file(&path, root.as_deref()) {
            Ok(summary) => {
                println!("{summary}");
                ExitCode::SUCCESS
            }
            Err(message) => {
                eprintln!("{message}");
                ExitCode::from(1)
            }
        },
        Command::Play { path, frame } => match play_project_file(&path, &frame) {
            Ok(summary) => {
                println!("{summary}");
                ExitCode::SUCCESS
            }
            Err(message) => {
                eprintln!("{message}");
                ExitCode::from(1)
            }
        },
        Command::Render {
            path,
            frame,
            tick,
            output,
            root,
            font,
        } => match render_project_file(
            &path,
            &frame,
            tick,
            &output,
            root.as_deref(),
            font.as_deref(),
        ) {
            Ok(summary) => {
                println!("{summary}");
                ExitCode::SUCCESS
            }
            Err(message) => {
                eprintln!("{message}");
                ExitCode::from(1)
            }
        },
        Command::Config {
            command: ConfigCommand::Show,
        } => {
            print_config(&cli.config, &config);
            ExitCode::SUCCESS
        }
    }
}

fn parse_project_text(text: &str) -> Result<Project, String> {
    let project: Project =
        serde_json::from_str(text).map_err(|error| format!("failed to parse project: {error}"))?;
    project.validate().map_err(|issues| {
        let mut message = format!("project has {} validation issue(s):", issues.len());
        for issue in issues {
            message.push_str(&format!("\n  - {issue}"));
        }
        message
    })?;
    Ok(project)
}

fn check_project_file(path: &Path) -> Result<String, String> {
    let text = fs::read_to_string(path)
        .map_err(|error| format!("failed to read `{}`: {error}", path.display()))?;
    let project = parse_project_text(&text)
        .map_err(|message| format!("INVALID: `{}`\n{message}", path.display()))?;
    Ok(summarize_project(&project))
}

fn migrate_project_file(input: &Path, output: &Path) -> Result<String, String> {
    let text = fs::read_to_string(input)
        .map_err(|error| format!("failed to read `{}`: {error}", input.display()))?;
    let project = migrate_project_str(&text)
        .map_err(|error| format!("INVALID: `{}`\n{error}", input.display()))?;
    let mut json = serde_json::to_string_pretty(&project)
        .map_err(|error| format!("failed to serialize migrated project: {error}"))?;
    json.push('\n');
    fs::write(output, json)
        .map_err(|error| format!("failed to write `{}`: {error}", output.display()))?;
    Ok(summarize_project(&project))
}

fn summarize_project(project: &Project) -> String {
    let frame_count: usize = project
        .story
        .nodes
        .iter()
        .map(|node| node.sequence.frames.len())
        .sum();
    let clip_count: usize = project
        .story
        .nodes
        .iter()
        .flat_map(|node| &node.sequence.frames)
        .flat_map(|frame| &frame.tracks)
        .map(|track| track.clips.len())
        .sum();
    let timebase = project.settings.timebase;

    format!(
        "OK\n  project : {} ({})\n  schema  : v{}\n  timebase: {} ({} ticks/frame)\n  size    : {}x{}\n  content : {} node(s), {} frame(s), {} clip(s), {} asset(s)",
        project.name,
        project.version,
        project.schema_version,
        timebase,
        timebase.ticks_per_frame(),
        project.settings.resolution.width,
        project.settings.resolution.height,
        project.story.nodes.len(),
        frame_count,
        clip_count,
        project.assets.len()
    )
}

fn snapshot_project_file(path: &Path, frame_id: &str, tick: u64) -> Result<String, String> {
    let text = fs::read_to_string(path)
        .map_err(|error| format!("failed to read `{}`: {error}", path.display()))?;
    let project = parse_project_text(&text)
        .map_err(|message| format!("INVALID: `{}`\n{message}", path.display()))?;
    let frame = project
        .story
        .nodes
        .iter()
        .flat_map(|node| &node.sequence.frames)
        .find(|frame| frame.id.as_str() == frame_id)
        .ok_or_else(|| format!("frame `{frame_id}` does not exist in `{}`", path.display()))?;
    if tick > frame.duration.get() {
        return Err(format!(
            "tick {tick} is outside frame `{frame_id}` range [0, {}]",
            frame.duration.get()
        ));
    }
    let presentation = FramePresentation::new(frame.clone(), project.settings.timebase);
    let snapshot = presentation.snapshot_at(Tick::new(tick));
    serde_json::to_string_pretty(&snapshot)
        .map_err(|error| format!("failed to serialize snapshot: {error}"))
}

fn check_assets_file(path: &Path, root: Option<&Path>) -> Result<String, String> {
    let text = fs::read_to_string(path)
        .map_err(|error| format!("failed to read `{}`: {error}", path.display()))?;
    let project = parse_project_text(&text)
        .map_err(|message| format!("INVALID: `{}`\n{message}", path.display()))?;
    let default_root = path.parent().unwrap_or_else(|| Path::new("."));
    let asset_root = root.unwrap_or(default_root);
    let index = AssetIndex::from_project(asset_root, &project).map_err(|errors| {
        let mut message = format!("asset library has {} issue(s):", errors.len());
        for error in errors {
            message.push_str(&format!("\n  - {error}"));
        }
        message
    })?;
    let loader = AssetLoader::new(index);
    let report = loader.load_all();
    if report.is_ok() {
        Ok(format!(
            "OK\n  assets  : {} loaded, 0 failed",
            report.loaded.len()
        ))
    } else {
        let mut message = format!(
            "ASSET ISSUES ({} loaded, {} failed):",
            report.loaded.len(),
            report.failures.len()
        );
        for failure in &report.failures {
            message.push_str(&format!("\n  - {failure}"));
        }
        Err(message)
    }
}

fn render_project_file(
    path: &Path,
    frame_id: &str,
    tick: u64,
    output: &Path,
    root: Option<&Path>,
    font: Option<&Path>,
) -> Result<String, String> {
    let text = fs::read_to_string(path)
        .map_err(|error| format!("failed to read `{}`: {error}", path.display()))?;
    let project = parse_project_text(&text)
        .map_err(|message| format!("INVALID: `{}`\n{message}", path.display()))?;
    let frame = project
        .story
        .nodes
        .iter()
        .flat_map(|node| &node.sequence.frames)
        .find(|frame| frame.id.as_str() == frame_id)
        .ok_or_else(|| format!("frame `{frame_id}` does not exist in `{}`", path.display()))?;
    if tick > frame.duration.get() {
        return Err(format!(
            "tick {tick} is outside frame `{frame_id}` range [0, {}]",
            frame.duration.get()
        ));
    }

    let presentation = FramePresentation::new(frame.clone(), project.settings.timebase);
    let snapshot = presentation.snapshot_at(Tick::new(tick));
    let config = RenderConfig {
        width: project.settings.resolution.width,
        height: project.settings.resolution.height,
        ..RenderConfig::default()
    };
    let font_bytes =
        match font {
            Some(font_path) => Some(fs::read(font_path).map_err(|error| {
                format!("failed to read font `{}`: {error}", font_path.display())
            })?),
            None => None,
        };
    let mut renderer = WgpuRenderer::new(config, font_bytes.as_deref())
        .map_err(|error| format!("renderer initialization failed: {error}"))?;

    let default_root = path.parent().unwrap_or_else(|| Path::new("."));
    let asset_root = root.unwrap_or(default_root);
    let index = AssetIndex::from_project(asset_root, &project).map_err(|errors| {
        let mut message = format!("asset library has {} issue(s):", errors.len());
        for error in errors {
            message.push_str(&format!("\n  - {error}"));
        }
        message
    })?;
    let loader = AssetLoader::new(index);
    let mut warnings = Vec::new();
    for entry in loader.index().entries() {
        if entry.kind != AssetKind::Image {
            continue;
        }
        match loader.load(&entry.id) {
            Ok(asset) => renderer
                .register_png(entry.id.clone(), &asset.bytes)
                .map_err(|error| format!("failed to register `{}`: {error}", entry.id))?,
            Err(error) => warnings.push(error.to_string()),
        }
    }

    let image = renderer
        .render_snapshot(&snapshot)
        .map_err(|error| format!("render failed: {error}"))?;
    let png_bytes = image
        .to_png_bytes()
        .map_err(|error| format!("screenshot encoding failed: {error}"))?;
    if let Some(parent) = output.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|error| {
                format!(
                    "failed to create output directory `{}`: {error}",
                    parent.display()
                )
            })?;
        }
    }
    fs::write(output, png_bytes)
        .map_err(|error| format!("failed to write `{}`: {error}", output.display()))?;

    let mut summary = format!(
        "OK\n  backend : {} ({})\n  output  : {} ({}x{})\n  content : {} visual(s), {} text(s)",
        renderer.backend_name(),
        renderer.adapter_name(),
        output.display(),
        image.width,
        image.height,
        snapshot.visuals.len(),
        snapshot.texts.len()
    );
    for warning in warnings {
        summary.push_str(&format!("\n  warning : {warning}"));
    }
    Ok(summary)
}

fn play_project_file(path: &Path, frame_id: &str) -> Result<String, String> {
    let text = fs::read_to_string(path)
        .map_err(|error| format!("failed to read `{}`: {error}", path.display()))?;
    let project = parse_project_text(&text)
        .map_err(|message| format!("INVALID: `{}`\n{message}", path.display()))?;
    let frame = project
        .story
        .nodes
        .iter()
        .flat_map(|node| &node.sequence.frames)
        .find(|frame| frame.id.as_str() == frame_id)
        .ok_or_else(|| format!("frame `{frame_id}` does not exist in `{}`", path.display()))?
        .clone();
    let duration = frame.duration.get();
    let step = u64::from(project.settings.timebase.ticks_per_frame());

    let mut session = FrameSession::new(frame, project.settings.timebase, ExitTrigger::Time);
    let mut played_ticks = 0u64;
    session.play().map_err(|error| error.to_string())?;
    while session.state() == PlaybackState::Playing && played_ticks < duration {
        let target = (played_ticks + step).min(duration);
        session.advance_ticks(target - played_ticks);
        played_ticks = session.tick().get();
        if target >= duration {
            break;
        }
    }

    let state = session.state();
    if state != PlaybackState::Completed {
        return Err(format!(
            "playback did not complete: state={state:?} at tick {played_ticks}/{duration}"
        ));
    }
    let marker_count = session
        .events()
        .iter()
        .filter(|event| matches!(event, SchedulerEvent::MarkerTriggered { .. }))
        .count();
    Ok(format!(
        "OK\n  played  : {played_ticks}/{duration} ticks\n  markers : {marker_count} triggered\n  events  : {} total",
        session.events().len()
    ))
}

fn print_config(path: &Path, config: &EngineConfig) {
    println!("config file: {}", path.display());
    println!("schema_version: {}", config.schema_version);
    println!("logging.level: {}", config.logging.level);
    println!("logging.file: {}", config.logging.file);
    println!(
        "runtime.renderer_backend: {}",
        config.runtime.renderer_backend
    );
    println!("runtime.target_fps: {}", config.runtime.target_fps);
    println!("runtime.vsync: {}", config.runtime.vsync);
    println!("debug.enabled: {}", config.debug.enabled);
    println!("debug.show_frame_stats: {}", config.debug.show_frame_stats);
    println!("debug.show_safe_areas: {}", config.debug.show_safe_areas);
}

#[cfg(test)]
mod tests {
    use super::*;

    const HELLO_PROJECT: &str = include_str!("../../../examples/hello/project.json");

    #[test]
    fn validates_and_summarizes_the_hello_fixture() {
        let project = parse_project_text(HELLO_PROJECT).unwrap();
        let summary = summarize_project(&project);
        assert!(summary.starts_with("OK\n"));
        assert!(summary.contains("Hello FrameCore"));
        assert!(summary.contains("schema  : v1"));
        assert!(summary.contains("5 clip(s)"));
        assert!(summary.contains("600 ticks/s @ 60 fps"));
    }

    #[test]
    fn migrates_the_fixed_v0_fixture() {
        let v0 = include_str!("../../../examples/hello/project.v0.json");
        let migrated = migrate_project_str(v0).unwrap();
        assert_eq!(migrated.schema_version, 1);
        assert_eq!(migrated.validate(), Ok(()));
    }

    #[test]
    fn reports_invalid_project_text() {
        let invalid = HELLO_PROJECT.replace("\"end\": 1800,", "\"end\": 999999,");
        let message = parse_project_text(&invalid).unwrap_err();
        assert!(message.contains("validation issue"));
        assert!(message.contains("clip end must not exceed the frame duration"));
    }

    #[test]
    fn reports_malformed_json() {
        let message = parse_project_text("{ not json").unwrap_err();
        assert!(message.contains("failed to parse project"));
    }

    #[test]
    fn snapshot_command_evaluates_visuals_and_text_at_tick() {
        let json = snapshot_project_file(
            Path::new("../../examples/hello/project.json"),
            "frame.heroine_entrance",
            651,
        )
        .unwrap();
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["tick"], 651);
        let visuals = value["visuals"].as_array().unwrap();
        assert_eq!(visuals.len(), 2);
        assert_eq!(visuals[0]["clip_id"], "clip.bg");
        assert_eq!(visuals[1]["clip_id"], "clip.heroine");
        let text = &value["texts"][0];
        assert_eq!(text["state"], "typing");
        assert_eq!(text["visible_text"], "你");
    }

    #[test]
    fn snapshot_command_covers_fade_midpoint_and_text_phases() {
        let path = Path::new("../../examples/hello/project.json");

        let at_midpoint: serde_json::Value = serde_json::from_str(
            &snapshot_project_file(path, "frame.heroine_entrance", 300).unwrap(),
        )
        .unwrap();
        let heroine = &at_midpoint["visuals"][1];
        assert_eq!(heroine["clip_id"], "clip.heroine");
        let opacity = heroine["opacity"].as_f64().unwrap();
        assert!((opacity - 0.75).abs() < 1e-6);
        assert_eq!(at_midpoint["texts"][0]["state"], "hidden");

        let completed: serde_json::Value = serde_json::from_str(
            &snapshot_project_file(path, "frame.heroine_entrance", 1200).unwrap(),
        )
        .unwrap();
        assert_eq!(completed["texts"][0]["state"], "completed");
        assert_eq!(completed["texts"][0]["visible_text"], "你终于来了。");

        let leaving: serde_json::Value = serde_json::from_str(
            &snapshot_project_file(path, "frame.heroine_entrance", 1490).unwrap(),
        )
        .unwrap();
        assert_eq!(leaving["texts"][0]["state"], "leaving");
        assert_eq!(leaving["texts"][0]["visible_chars"], 6);
    }

    #[test]
    fn snapshot_command_reports_unknown_frame_and_out_of_range_tick() {
        let path = Path::new("../../examples/hello/project.json");
        assert!(
            snapshot_project_file(path, "frame.missing", 0)
                .unwrap_err()
                .contains("does not exist")
        );
        assert!(
            snapshot_project_file(path, "frame.heroine_entrance", 1801)
                .unwrap_err()
                .contains("outside")
        );
    }

    #[test]
    fn assets_command_reports_missing_files_with_locations() {
        let path = Path::new("../../examples/hello/project.json");
        let message = check_assets_file(path, None).unwrap_err();
        assert!(message.contains("2 loaded, 1 failed"));
        assert!(message.contains("asset.audio.opening"));
        assert!(!message.contains("asset.bg.classroom"));
    }

    #[test]
    fn play_command_completes_the_acceptance_fixture() {
        let summary = play_project_file(
            Path::new("../../examples/acceptance/project.json"),
            "frame.acceptance_main",
        )
        .unwrap();
        assert!(summary.contains("1200/1200"));
        assert!(summary.contains("markers : 3 triggered"));
    }

    #[test]
    fn play_command_rejects_unknown_frames() {
        let message = play_project_file(
            Path::new("../../examples/acceptance/project.json"),
            "frame.missing",
        )
        .unwrap_err();
        assert!(message.contains("does not exist"));
    }

    #[test]
    fn render_command_writes_png_when_a_gpu_is_available() {
        let output =
            std::env::temp_dir().join(format!("framecore-render-cli-{}.png", std::process::id()));
        let result = render_project_file(
            Path::new("../../examples/hello/project.json"),
            "frame.heroine_entrance",
            300,
            &output,
            None,
            Some(Path::new(
                "../../assets/fonts/ZCOOLQingKeHuangYou-Regular.ttf",
            )),
        );
        match result {
            Ok(summary) => {
                assert!(summary.contains("backend : wgpu"));
                assert!(summary.contains("2 visual(s), 1 text(s)"));
                let bytes = fs::read(&output).unwrap();
                assert!(bytes.starts_with(&[0x89, b'P', b'N', b'G']));
                assert!(bytes.len() > 1000);
                let _ = fs::remove_file(&output);
            }
            Err(message) if message.contains("no suitable GPU adapter") => {}
            Err(message) => panic!("render failed: {message}"),
        }
    }
}
