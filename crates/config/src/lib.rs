//! File-based configuration for FrameCore.
//!
//! Every runtime and debug switch is loaded from a TOML file. Environment
//! variables are never consulted for configuration. See
//! `docs/adr/0002-file-based-configuration.md`.

#![forbid(unsafe_code)]

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Config schema version understood by this build.
pub const CURRENT_CONFIG_SCHEMA_VERSION: u32 = 1;

/// Effective FrameCore configuration loaded from a TOML file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EngineConfig {
    /// Version of the configuration schema; must be present in the file.
    pub schema_version: u32,
    /// Logging configuration.
    #[serde(default)]
    pub logging: LoggingConfig,
    /// Runtime configuration.
    #[serde(default)]
    pub runtime: RuntimeConfig,
    /// Debug-helper switches. All default to off.
    #[serde(default)]
    pub debug: DebugConfig,
}

impl EngineConfig {
    /// Loads and validates a configuration file.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError`] when the file cannot be read, is not valid TOML
    /// for the schema, or fails semantic validation.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, ConfigError> {
        let path = path.as_ref();
        let text = fs::read_to_string(path).map_err(|source| ConfigError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        Self::from_text(&text, path.to_path_buf())
    }

    /// Parses and validates configuration text without touching the filesystem.
    ///
    /// `<memory>` is used as the source path in errors. Intended for tests and
    /// tools that embed configuration.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError`] for TOML syntax/schema errors or failed validation.
    pub fn parse_str(text: &str) -> Result<Self, ConfigError> {
        Self::from_text(text, PathBuf::from("<memory>"))
    }

    /// Checks semantic constraints, returning every problem found.
    ///
    /// # Errors
    ///
    /// Returns a list of human-readable validation messages.
    pub fn validate(&self) -> Result<(), Vec<String>> {
        let messages = self.validation_messages();
        if messages.is_empty() {
            Ok(())
        } else {
            Err(messages)
        }
    }

    fn from_text(text: &str, path: PathBuf) -> Result<Self, ConfigError> {
        let config: Self = toml::from_str(text).map_err(|source| ConfigError::Parse {
            path: path.clone(),
            source: Box::new(source),
        })?;
        let messages = config.validation_messages();
        if messages.is_empty() {
            Ok(config)
        } else {
            Err(ConfigError::Validation { path, messages })
        }
    }

    fn validation_messages(&self) -> Vec<String> {
        let mut messages = Vec::new();
        if self.schema_version != CURRENT_CONFIG_SCHEMA_VERSION {
            messages.push(format!(
                "unsupported schema_version {} (expected {})",
                self.schema_version, CURRENT_CONFIG_SCHEMA_VERSION
            ));
        }
        if self.logging.file.trim().is_empty() {
            messages.push("logging.file must not be empty".to_string());
        }
        if !(1..=1000).contains(&self.runtime.target_fps) {
            messages.push(format!(
                "runtime.target_fps must be within 1..=1000 (got {})",
                self.runtime.target_fps
            ));
        }
        messages
    }
}

/// Configuration failure with its source file.
#[derive(Debug)]
pub enum ConfigError {
    /// The file could not be read.
    Io {
        /// Source file path.
        path: PathBuf,
        /// Underlying I/O error.
        source: std::io::Error,
    },
    /// The file is not valid TOML for the configuration schema.
    Parse {
        /// Source file path.
        path: PathBuf,
        /// Underlying TOML error.
        source: Box<toml::de::Error>,
    },
    /// The file parsed but violated semantic constraints.
    Validation {
        /// Source file path.
        path: PathBuf,
        /// Every semantic problem found.
        messages: Vec<String>,
    },
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => {
                write!(f, "failed to read config `{}`: {source}", path.display())
            }
            Self::Parse { path, source } => {
                write!(f, "failed to parse config `{}`: {source}", path.display())
            }
            Self::Validation { path, messages } => {
                write!(
                    f,
                    "invalid config `{}`: {}",
                    path.display(),
                    messages.join("; ")
                )
            }
        }
    }
}

impl std::error::Error for ConfigError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::Parse { source, .. } => Some(source),
            Self::Validation { .. } => None,
        }
    }
}

/// Logging configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LoggingConfig {
    /// Minimum level written to the log.
    pub level: LogLevel,
    /// Log file path, relative to the process working directory.
    pub file: String,
}

impl Default for LoggingConfig {
    fn default() -> Self {
        Self {
            level: LogLevel::Info,
            file: "logs/framecore.log".to_string(),
        }
    }
}

/// Log verbosity.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    /// Only errors.
    Error,
    /// Warnings and errors.
    Warn,
    /// Informational messages and above.
    #[default]
    Info,
    /// Debug diagnostics and above.
    Debug,
    /// Everything, including traces.
    Trace,
}

impl fmt::Display for LogLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Error => "error",
            Self::Warn => "warn",
            Self::Info => "info",
            Self::Debug => "debug",
            Self::Trace => "trace",
        })
    }
}

/// Runtime configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RuntimeConfig {
    /// Graphics backend preference. `Auto` lets the runtime choose.
    pub renderer_backend: RendererBackend,
    /// Target logical frame rate; must be within `1..=1000`.
    pub target_fps: u32,
    /// Whether presentation synchronizes to the display refresh.
    pub vsync: bool,
}

impl Default for RuntimeConfig {
    fn default() -> Self {
        Self {
            renderer_backend: RendererBackend::Auto,
            target_fps: 60,
            vsync: true,
        }
    }
}

/// Graphics backend preference. Backend implementations arrive in later phases.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RendererBackend {
    /// Let the runtime select the best available backend.
    #[default]
    #[serde(rename = "auto")]
    Auto,
    /// Vulkan.
    #[serde(rename = "vulkan")]
    Vulkan,
    /// Direct3D 12.
    #[serde(rename = "direct3d12")]
    Direct3D12,
    /// OpenGL 4.5 / OpenGL ES compatibility path.
    #[serde(rename = "opengl")]
    OpenGl,
    /// Metal (macOS).
    #[serde(rename = "metal")]
    Metal,
}

impl fmt::Display for RendererBackend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Auto => "auto",
            Self::Vulkan => "vulkan",
            Self::Direct3D12 => "direct3d12",
            Self::OpenGl => "opengl",
            Self::Metal => "metal",
        })
    }
}

/// Debug-helper switches. Prefer file-based debug overlays over code edits.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DebugConfig {
    /// Master switch for debug helpers.
    pub enabled: bool,
    /// Display frame timing and statistics.
    pub show_frame_stats: bool,
    /// Display title-safe and action-safe guides in the preview.
    pub show_safe_areas: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repository_config_is_valid() {
        let config = EngineConfig::parse_str(include_str!("../../../config/framecore.toml"))
            .expect("config/framecore.toml must stay valid");
        assert_eq!(config.schema_version, CURRENT_CONFIG_SCHEMA_VERSION);
        assert_eq!(config.logging.level, LogLevel::Info);
        assert_eq!(config.runtime.renderer_backend, RendererBackend::Auto);
        assert_eq!(config.runtime.target_fps, 60);
        assert!(config.runtime.vsync);
        assert!(!config.debug.enabled);
    }

    #[test]
    fn debug_profile_is_an_explicit_config_file() {
        let config = EngineConfig::parse_str(include_str!("../../../config/framecore.debug.toml"))
            .expect("config/framecore.debug.toml must stay valid");
        assert_eq!(config.logging.level, LogLevel::Debug);
        assert!(config.debug.enabled);
        assert!(config.debug.show_frame_stats);
        assert!(config.debug.show_safe_areas);
    }

    #[test]
    fn editor_profile_is_an_explicit_config_file() {
        let config = EngineConfig::parse_str(include_str!("../../../config/editor.toml"))
            .expect("config/editor.toml must stay valid");
        assert_eq!(config.schema_version, CURRENT_CONFIG_SCHEMA_VERSION);
        assert_eq!(config.runtime.target_fps, 60);
        assert!(config.debug.enabled);
        assert!(config.debug.show_frame_stats);
        assert!(config.debug.show_safe_areas);
    }

    #[test]
    fn partial_config_uses_documented_defaults() {
        let config = EngineConfig::parse_str("schema_version = 1\n").unwrap();
        assert_eq!(config.logging, LoggingConfig::default());
        assert_eq!(config.runtime, RuntimeConfig::default());
        assert_eq!(config.debug, DebugConfig::default());
    }

    #[test]
    fn unknown_keys_are_rejected() {
        let result =
            EngineConfig::parse_str("schema_version = 1\n[runtime]\nmystery_switch = true\n");
        assert!(matches!(result, Err(ConfigError::Parse { .. })));
    }

    #[test]
    fn missing_schema_version_is_rejected() {
        assert!(matches!(
            EngineConfig::parse_str("[runtime]\ntarget_fps = 60\n"),
            Err(ConfigError::Parse { .. })
        ));
    }

    #[test]
    fn invalid_values_are_rejected_with_all_messages() {
        let result = EngineConfig::parse_str(
            "schema_version = 2\n[logging]\nfile = \"  \"\n[runtime]\ntarget_fps = 0\n",
        );
        match result {
            Err(ConfigError::Validation { messages, .. }) => {
                assert_eq!(messages.len(), 3, "messages: {messages:?}");
                assert!(messages.iter().any(|m| m.contains("schema_version")));
                assert!(messages.iter().any(|m| m.contains("logging.file")));
                assert!(messages.iter().any(|m| m.contains("target_fps")));
            }
            other => panic!("expected validation error, got {other:?}"),
        }
    }

    #[test]
    fn unknown_enum_variant_is_a_parse_error() {
        let result = EngineConfig::parse_str(
            "schema_version = 1\n[runtime]\nrenderer_backend = \"webgpu\"\n",
        );
        assert!(matches!(result, Err(ConfigError::Parse { .. })));
    }
}
