//! FrameCore developer CLI: validate projects and inspect file-based configuration.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use framecore_config::EngineConfig;
use framecore_core::Project;

#[derive(Debug, Parser)]
#[command(
    name = "framecore",
    version,
    about = "FrameCore developer CLI (Phase 0: config inspection and project validation)"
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
        assert!(summary.contains("5 clip(s)"));
        assert!(summary.contains("600 ticks/s @ 60 fps"));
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
}
