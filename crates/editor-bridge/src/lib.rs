//! Editor Bridge v0 (task T1.8).
//!
//! A controlled JSON-lines bridge between the shared Rust runtime and a preview
//! shell (Qt 6). The preview shell must not implement its own animation, text
//! or scheduling logic: it sends commands such as `play`, `pause`, `step`,
//! `seek`, `snapshot` and `render` and displays the state/screenshot returned
//! by this bridge.
//!
//! The bridge is deliberately transport-thin and safe:
//! - no `unsafe` code, no environment variables, no wall-clock reads in the
//!   logical runtime;
//! - requests are typed JSON objects with an `op` tag; unknown operations and
//!   malformed JSON produce an error response instead of terminating;
//! - all state changes go through the same [`FrameSession`] / [`FrameScheduler`]
//!   and all snapshots come from the same [`FramePresentation`] used by the
//!   headless runtime;
//! - screenshots are rendered by the same [`WgpuRenderer`] used by CLI `render`.
//!
//! # Protocol
//!
//! One JSON object per line in both directions. Request variants:
//!
//! ```json
//! {"op":"info"}
//! {"op":"state"}
//! {"op":"snapshot"}
//! {"op":"render"}
//! {"op":"play"}
//! {"op":"pause"}
//! {"op":"step"}
//! {"op":"seek","tick":300}
//! {"op":"advance","ticks":10}
//! {"op":"confirm_input"}
//! {"op":"signal","name":"next"}
//! ```
//!
//! Every response contains `ok`, `tick`, `state`, and `events` (the complete
//! deterministic scheduler trace). `snapshot` is included for `snapshot`/`render`;
//! `png_base64` is included for successful `render`; `config` is included for
//! `info`.

#![forbid(unsafe_code)]

use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};

use framecore_asset::{AssetIndex, AssetLoader};
use framecore_config::EngineConfig;
use framecore_core::{AssetKind, Frame, Project, Tick};
use framecore_render::{RenderBackend, RenderConfig, WgpuRenderer};
use framecore_runtime::{
    ExitTrigger, FrameSession, PlaybackState, RuntimeSnapshot, SchedulerEvent,
};
use serde::{Deserialize, Serialize};

/// Runtime/debug information exposed to the preview shell.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeConfigInfo {
    /// Project display name.
    pub project_name: String,
    /// Evaluated frame identifier.
    pub frame_id: String,
    /// Frame duration in ticks.
    pub duration: u64,
    /// Project tick rate.
    pub ticks_per_second: u32,
    /// Ticks per logical project frame.
    pub ticks_per_frame: u32,
    /// Preview target frame rate from the configuration file.
    pub target_fps: u32,
    /// Design resolution width.
    pub width: u32,
    /// Design resolution height.
    pub height: u32,
    /// `debug.enabled` from the configuration file.
    pub debug_enabled: bool,
    /// `debug.show_frame_stats` from the configuration file.
    pub show_frame_stats: bool,
    /// `debug.show_safe_areas` from the configuration file.
    pub show_safe_areas: bool,
    /// Renderer backend name once the renderer has been initialized.
    pub backend: Option<String>,
    /// Selected GPU adapter name once the renderer has been initialized.
    pub adapter: Option<String>,
}

/// Typed bridge request.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum BridgeRequest {
    /// Return bridge/frame/config information.
    Info,
    /// Return tick, playback state and scheduler event trace.
    State,
    /// Return the current [`RuntimeSnapshot`] without rendering.
    Snapshot,
    /// Render the current snapshot via the shared wgpu backend.
    Render,
    /// Start or resume playback.
    Play,
    /// Pause active playback.
    Pause,
    /// Advance one configured project frame step while paused.
    Step,
    /// Seek to a frame-relative tick and leave the scheduler paused.
    Seek {
        /// Target tick in `[0, duration]`.
        tick: u64,
    },
    /// Advance logical time while playing.
    Advance {
        /// Non-negative tick delta.
        ticks: u64,
    },
    /// Confirm input while the frame waits for input at its end.
    ConfirmInput,
    /// Deliver a named signal to the scheduler.
    Signal {
        /// Signal name.
        name: String,
    },
}

/// Bridge response envelope.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BridgeResponse {
    /// Whether the request succeeded.
    pub ok: bool,
    /// Error message when `ok == false`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Scheduler tick after handling the request.
    pub tick: u64,
    /// Scheduler state after handling the request.
    pub state: PlaybackState,
    /// Complete deterministic scheduler event trace.
    pub events: Vec<SchedulerEvent>,
    /// Optional logical scene snapshot.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<RuntimeSnapshot>,
    /// Optional base64-encoded PNG screenshot.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub png_base64: Option<String>,
    /// Optional frame/config information (returned by `info`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub config: Option<BridgeConfigInfo>,
}

/// Loaded bridge with one active frame session.
pub struct EditorBridge {
    project: Project,
    root: PathBuf,
    font_bytes: Option<Vec<u8>>,
    session: FrameSession,
    renderer: Option<WgpuRenderer>,
    renderer_error: Option<String>,
    base_config: BridgeConfigInfo,
}

impl EditorBridge {
    /// Creates a bridge for `frame_id` in `project`.
    ///
    /// `root` is the asset root directory (usually the project file's parent).
    /// `font_bytes` is an optional TTF/OTF font used by the renderer.
    ///
    /// # Errors
    ///
    /// Returns a message when the frame does not exist.
    pub fn new(
        config: EngineConfig,
        project: Project,
        frame_id: &str,
        root: impl Into<PathBuf>,
        font_bytes: Option<Vec<u8>>,
    ) -> Result<Self, String> {
        let frame = project
            .story
            .nodes
            .iter()
            .flat_map(|node| &node.sequence.frames)
            .find(|frame| frame.id.as_str() == frame_id)
            .cloned()
            .ok_or_else(|| format!("frame `{frame_id}` does not exist in project"))?;
        let timebase = project.settings.timebase;
        let base_config = BridgeConfigInfo {
            project_name: project.name.clone(),
            frame_id: frame_id.to_string(),
            duration: frame.duration.get(),
            ticks_per_second: timebase.ticks_per_second(),
            ticks_per_frame: timebase.ticks_per_frame(),
            target_fps: config.runtime.target_fps,
            width: project.settings.resolution.width,
            height: project.settings.resolution.height,
            debug_enabled: config.debug.enabled,
            show_frame_stats: config.debug.show_frame_stats,
            show_safe_areas: config.debug.show_safe_areas,
            backend: None,
            adapter: None,
        };
        let session = FrameSession::new(frame, timebase, ExitTrigger::Time);
        Ok(Self {
            project,
            root: root.into(),
            font_bytes,
            session,
            renderer: None,
            renderer_error: None,
            base_config,
        })
    }

    /// Returns the frame being previewed.
    pub fn frame(&self) -> &Frame {
        self.session.presentation().frame()
    }

    /// Returns the projected configuration information.
    pub fn config_info(&self) -> BridgeConfigInfo {
        self.base_config.clone()
    }

    /// Handles one typed request.
    pub fn handle(&mut self, request: BridgeRequest) -> BridgeResponse {
        let mut response = self.base_response();
        match request {
            BridgeRequest::Info => {
                response.config = Some(self.current_config_info());
            }
            BridgeRequest::State => {}
            BridgeRequest::Snapshot => {
                response.snapshot = Some(self.session.snapshot());
            }
            BridgeRequest::Render => match self.render_current() {
                Ok((snapshot, png)) => {
                    response.snapshot = Some(snapshot);
                    response.png_base64 = Some(base64_encode(&png));
                }
                Err(message) => {
                    response.ok = false;
                    response.error = Some(message);
                }
            },
            BridgeRequest::Play => {
                if let Err(error) = self.session.play() {
                    response.ok = false;
                    response.error = Some(error.to_string());
                }
            }
            BridgeRequest::Pause => {
                if let Err(error) = self.session.pause() {
                    response.ok = false;
                    response.error = Some(error.to_string());
                }
            }
            BridgeRequest::Step => {
                if let Err(error) = self.session.step_frame() {
                    response.ok = false;
                    response.error = Some(error.to_string());
                }
            }
            BridgeRequest::Seek { tick } => {
                if let Err(error) = self.session.seek(Tick::new(tick)) {
                    response.ok = false;
                    response.error = Some(error.to_string());
                }
            }
            BridgeRequest::Advance { ticks } => {
                self.session.advance_ticks(ticks);
            }
            BridgeRequest::ConfirmInput => {
                if let Err(error) = self.session.confirm_input() {
                    response.ok = false;
                    response.error = Some(error.to_string());
                }
            }
            BridgeRequest::Signal { name } => {
                self.session.signal(name);
            }
        }
        response.tick = self.session.tick().get();
        response.state = self.session.state();
        response.events = self.session.events().to_vec();
        response
    }

    /// Parses one JSON line, handles it and returns one JSON response line.
    pub fn handle_line(&mut self, line: &str) -> String {
        let response = match serde_json::from_str::<BridgeRequest>(line) {
            Ok(request) => self.handle(request),
            Err(error) => {
                let mut response = self.base_response();
                response.ok = false;
                response.error = Some(format!("invalid bridge request: {error}"));
                response
            }
        };
        serde_json::to_string(&response).unwrap_or_else(|error| {
            format!(
                "{{\"ok\":false,\"error\":\"failed to serialize response: {error}\",\"tick\":0,\"state\":\"paused\",\"events\":[]}}"
            )
        })
    }

    /// Serves requests from `reader` and writes one JSON line per request to
    /// `writer` until EOF.
    ///
    /// # Errors
    ///
    /// Returns I/O errors from reading or writing or flushing.
    pub fn serve<R: BufRead, W: Write>(&mut self, mut reader: R, mut writer: W) -> io::Result<()> {
        let mut line = String::new();
        loop {
            line.clear();
            let bytes = reader.read_line(&mut line)?;
            if bytes == 0 {
                break;
            }
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let response = self.handle_line(trimmed);
            writeln!(writer, "{response}")?;
            writer.flush()?;
        }
        Ok(())
    }

    fn base_response(&self) -> BridgeResponse {
        BridgeResponse {
            ok: true,
            error: None,
            tick: self.session.tick().get(),
            state: self.session.state(),
            events: self.session.events().to_vec(),
            snapshot: None,
            png_base64: None,
            config: None,
        }
    }

    fn current_config_info(&self) -> BridgeConfigInfo {
        let mut info = self.base_config.clone();
        if let Some(renderer) = &self.renderer {
            info.backend = Some(renderer.backend_name().to_string());
            info.adapter = Some(renderer.adapter_name().to_string());
        }
        info
    }

    fn render_current(&mut self) -> Result<(RuntimeSnapshot, Vec<u8>), String> {
        if self.renderer.is_none() && self.renderer_error.is_none() {
            match self.init_renderer() {
                Ok(renderer) => self.renderer = Some(renderer),
                Err(message) => self.renderer_error = Some(message),
            }
        }
        if let Some(message) = &self.renderer_error {
            return Err(message.clone());
        }
        let renderer = self
            .renderer
            .as_mut()
            .ok_or_else(|| "renderer is not initialized".to_string())?;
        let snapshot = self.session.snapshot();
        let image = renderer
            .render_snapshot(&snapshot)
            .map_err(|error| format!("render failed: {error}"))?;
        let png = image
            .to_png_bytes()
            .map_err(|error| format!("screenshot encoding failed: {error}"))?;
        Ok((snapshot, png))
    }

    fn init_renderer(&self) -> Result<WgpuRenderer, String> {
        let config = RenderConfig {
            width: self.project.settings.resolution.width,
            height: self.project.settings.resolution.height,
            ..RenderConfig::default()
        };
        let mut renderer = WgpuRenderer::new(config, self.font_bytes.as_deref())
            .map_err(|error| format!("renderer initialization failed: {error}"))?;
        let index = AssetIndex::from_project(&self.root, &self.project).map_err(|errors| {
            let mut message = format!("asset library has {} issue(s):", errors.len());
            for error in errors {
                message.push_str(&format!("\n  - {error}"));
            }
            message
        })?;
        let loader = AssetLoader::new(index);
        for entry in loader.index().entries() {
            if entry.kind != AssetKind::Image {
                continue;
            }
            if let Ok(asset) = loader.load(&entry.id) {
                renderer
                    .register_png(entry.id.clone(), &asset.bytes)
                    .map_err(|error| format!("failed to register `{}`: {error}", entry.id))?;
            }
        }
        Ok(renderer)
    }
}

/// Reads a font file for [`EditorBridge::new`].
///
/// # Errors
///
/// Returns a message when the file cannot be read.
pub fn read_font_file(path: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(path)
        .map_err(|error| format!("failed to read font `{}`: {error}", path.display()))
}

fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut output = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = if chunk.len() > 1 {
            u32::from(chunk[1])
        } else {
            0
        };
        let b2 = if chunk.len() > 2 {
            u32::from(chunk[2])
        } else {
            0
        };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        output.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        output.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            output.push(TABLE[((triple >> 6) & 0x3F) as usize] as char);
        } else {
            output.push('=');
        }
        if chunk.len() > 2 {
            output.push(TABLE[(triple & 0x3F) as usize] as char);
        } else {
            output.push('=');
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use framecore_core::Timebase;
    use framecore_runtime::FramePresentation;

    const HELLO_PROJECT: &str = include_str!("../../../examples/hello/project.json");
    const EDITOR_CONFIG: &str = include_str!("../../../config/editor.toml");

    fn bridge() -> EditorBridge {
        let config = EngineConfig::parse_str(EDITOR_CONFIG).unwrap();
        let project: Project = serde_json::from_str(HELLO_PROJECT).unwrap();
        EditorBridge::new(
            config,
            project,
            "frame.heroine_entrance",
            PathBuf::from("../../../examples/hello"),
            None,
        )
        .unwrap()
    }

    fn request(bridge: &mut EditorBridge, request: BridgeRequest) -> BridgeResponse {
        bridge.handle(request)
    }

    #[test]
    fn info_exposes_config_debug_flags_from_file() {
        let mut bridge = bridge();
        let response = request(&mut bridge, BridgeRequest::Info);
        assert!(response.ok);
        let info = response.config.unwrap();
        assert!(info.debug_enabled);
        assert!(info.show_frame_stats);
        assert!(info.show_safe_areas);
        assert_eq!(info.target_fps, 60);
        assert_eq!(info.ticks_per_second, 600);
        assert_eq!(info.ticks_per_frame, 10);
        assert_eq!(info.duration, 1800);
        assert_eq!(info.width, 1920);
        assert_eq!(info.height, 1080);
    }

    #[test]
    fn playback_controls_go_through_shared_scheduler() {
        let mut bridge = bridge();
        let play = request(&mut bridge, BridgeRequest::Play);
        assert!(play.ok);
        assert_eq!(play.state, PlaybackState::Playing);

        let advanced = request(&mut bridge, BridgeRequest::Advance { ticks: 35 });
        assert_eq!(advanced.tick, 35);
        assert_eq!(advanced.state, PlaybackState::Playing);

        let paused = request(&mut bridge, BridgeRequest::Pause);
        assert_eq!(paused.state, PlaybackState::Paused);
        let frozen = request(&mut bridge, BridgeRequest::Advance { ticks: 50 });
        assert_eq!(frozen.tick, 35);

        let stepped = request(&mut bridge, BridgeRequest::Step);
        assert_eq!(stepped.tick, 45);
        assert_eq!(stepped.state, PlaybackState::Paused);

        let sought = request(&mut bridge, BridgeRequest::Seek { tick: 651 });
        assert_eq!(sought.tick, 651);
        assert_eq!(sought.state, PlaybackState::Paused);

        let out_of_range = request(&mut bridge, BridgeRequest::Seek { tick: 9999 });
        assert!(!out_of_range.ok);
        assert!(out_of_range.error.unwrap().contains("outside"));
    }

    #[test]
    fn bridge_snapshot_matches_direct_headless_snapshot() {
        let mut bridge = bridge();
        for tick in [0, 120, 300, 479, 480, 600, 651, 1200, 1490] {
            let _ = request(&mut bridge, BridgeRequest::Seek { tick });
            let bridged = request(&mut bridge, BridgeRequest::Snapshot)
                .snapshot
                .unwrap();
            let project: Project = serde_json::from_str(HELLO_PROJECT).unwrap();
            let frame = &project.story.nodes[0].sequence.frames[0];
            let presentation =
                FramePresentation::new(frame.clone(), Timebase::new(600, 60).unwrap());
            let direct = presentation.snapshot_at(Tick::new(tick));
            assert_eq!(bridged, direct, "snapshot mismatch at tick {tick}");
        }
    }

    #[test]
    fn render_returns_png_base64_or_reports_no_adapter() {
        let mut bridge = bridge();
        let response = request(&mut bridge, BridgeRequest::Render);
        if response.ok {
            let encoded = response.png_base64.unwrap();
            assert!(encoded.starts_with("iVBORw0KGgo"));
            assert!(response.snapshot.is_some());
        } else {
            assert!(
                response
                    .error
                    .as_deref()
                    .is_some_and(|message| message.contains("no suitable GPU adapter"))
            );
        }
    }

    #[test]
    fn malformed_and_unknown_requests_return_errors() {
        let mut bridge = bridge();
        let malformed: BridgeResponse = serde_json::from_str(&bridge.handle_line("{oops")).unwrap();
        assert!(!malformed.ok);

        let unknown: BridgeResponse =
            serde_json::from_str(&bridge.handle_line("{\"op\":\"teleport\"}")).unwrap();
        assert!(!unknown.ok);
        assert!(unknown.error.unwrap().contains("invalid bridge request"));
    }

    #[test]
    fn base64_matches_known_vectors() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"hello"), "aGVsbG8=");
    }
}
