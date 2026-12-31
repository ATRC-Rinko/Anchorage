//! FrameCore Editor Bridge v0 process.
//!
//! Reads JSON-line requests on stdin and writes JSON-line responses on stdout.
//! Configuration is always loaded from the explicitly supplied TOML file; no
//! environment variables or behavior flags are used.

use std::fs;
use std::io;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use framecore_config::EngineConfig;
use framecore_core::Project;
use framecore_editor_bridge::{EditorBridge, read_font_file};

#[derive(Debug, Parser)]
#[command(
    name = "framecore-bridge",
    version,
    about = "FrameCore Editor Bridge v0 (JSON-lines over stdin/stdout)"
)]
struct Cli {
    /// Path to the TOML configuration file (for example config/editor.toml).
    #[arg(long, value_name = "FILE")]
    config: PathBuf,
    /// Path to the project.json to preview.
    #[arg(long, value_name = "FILE")]
    project: PathBuf,
    /// Frame identifier to preview.
    #[arg(long, value_name = "ID")]
    frame: String,
    /// Optional asset root directory (defaults to the project file's parent).
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Optional TTF/OTF font path used to render text samples.
    #[arg(long, value_name = "FILE")]
    font: Option<PathBuf>,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::from(1)
        }
    }
}

fn run(cli: Cli) -> Result<(), String> {
    let config =
        EngineConfig::load(&cli.config).map_err(|error| format!("configuration error: {error}"))?;
    let text = fs::read_to_string(&cli.project)
        .map_err(|error| format!("failed to read `{}`: {error}", cli.project.display()))?;
    let project: Project =
        serde_json::from_str(&text).map_err(|error| format!("failed to parse project: {error}"))?;
    project.validate().map_err(|issues| {
        let mut message = format!("project has {} validation issue(s):", issues.len());
        for issue in issues {
            message.push_str(&format!("\n  - {issue}"));
        }
        message
    })?;
    let root = cli.root.unwrap_or_else(|| {
        cli.project
            .parent()
            .unwrap_or_else(|| std::path::Path::new("."))
            .to_path_buf()
    });
    let font_bytes = match &cli.font {
        Some(path) => Some(read_font_file(path)?),
        None => None,
    };
    let mut bridge = EditorBridge::new(config, project, &cli.frame, root, font_bytes)?;
    let stdin = io::stdin();
    let stdout = io::stdout();
    bridge
        .serve(stdin.lock(), stdout.lock())
        .map_err(|error| format!("bridge I/O error: {error}"))
}
