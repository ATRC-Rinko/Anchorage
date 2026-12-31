//! 2D GPU rendering v0 (task T1.7).
//!
//! This crate defines the backend-agnostic [`RenderBackend`] boundary and a
//! headless wgpu backend. The backend consumes only the shared
//! [`RuntimeSnapshot`](framecore_runtime::RuntimeSnapshot) — it never advances
//! time or evaluates animations itself.
//!
//! # Frozen v0 semantics (ADR-0005)
//! - Design space: top-left origin, x right, y down, units are design pixels.
//!   A sprite's natural size is its decoded image size in pixels; its center is
//!   placed at `(resolution.width / 2 + x, resolution.height / 2 + y)`, scaled
//!   by `(scale_x, scale_y)` and rotated clockwise by `rotation_degrees`.
//! - Color: images are decoded as sRGB RGBA8, converted to linear RGB and
//!   premultiplied by alpha before upload (`Rgba8Unorm`, linear premultiplied).
//!   Blending is linear `src = One`, `dst = OneMinusSrcAlpha`; the offscreen
//!   target is `Rgba8UnormSrgb`, so readback bytes are sRGB-encoded.
//! - Text: glyph coverage is stored as premultiplied white in the same atlas;
//!   the tint color is linear RGB converted to premultiplied tint at vertex
//!   build time.
//! - Batching: all images and glyphs needed by a snapshot are shelf-packed into
//!   one atlas and drawn with one vertex buffer and one draw call. The atlas is
//!   rebuilt per snapshot in v0 (deterministic and simple); caching is a later
//!   optimization.
//!
//! The crate is `#![forbid(unsafe_code)]`; wgpu is a safe Rust API. It does not
//! read environment variables or wall-clock time.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::fmt;

use fontdue::{Font, FontSettings};
use framecore_core::AssetId;
use framecore_runtime::RuntimeSnapshot;

/// Default atlas edge used by the v0 batcher, in pixels.
pub const ATLAS_SIZE: u32 = 1024;

/// Maximum atlas edge supported when growing the atlas for large images.
const MAX_ATLAS_SIZE: u32 = 4096;

const SHADER: &str = include_str!("shader.wgsl");

/// Errors returned by the rendering backend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenderError {
    /// No suitable GPU adapter was found.
    NoAdapter(String),
    /// Creating the logical device failed.
    Device(String),
    /// An image buffer length did not match `width * height * 4`.
    InvalidImageBuffer {
        /// Expected byte length.
        expected: usize,
        /// Actual byte length.
        actual: usize,
    },
    /// PNG decoding failed.
    ImageDecode(String),
    /// PNG encoding of a readback screenshot failed.
    ImageEncode(String),
    /// The font could not be parsed.
    Font(String),
    /// The per-frame atlas ran out of space.
    AtlasFull {
        /// Requested rectangle width.
        width: u32,
        /// Requested rectangle height.
        height: u32,
    },
    /// GPU readback failed.
    Readback(String),
}

impl fmt::Display for RenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoAdapter(message) => write!(f, "no suitable GPU adapter: {message}"),
            Self::Device(message) => write!(f, "GPU device creation failed: {message}"),
            Self::InvalidImageBuffer { expected, actual } => write!(
                f,
                "image buffer length mismatch: expected {expected} bytes, got {actual}"
            ),
            Self::ImageDecode(message) => write!(f, "image decode failed: {message}"),
            Self::ImageEncode(message) => write!(f, "image encode failed: {message}"),
            Self::Font(message) => write!(f, "font parse failed: {message}"),
            Self::AtlasFull { width, height } => {
                write!(f, "texture atlas full while allocating {width}x{height}")
            }
            Self::Readback(message) => write!(f, "GPU readback failed: {message}"),
        }
    }
}

impl std::error::Error for RenderError {}

/// Backend-agnostic renderer interface.
pub trait RenderBackend {
    /// Human-readable backend name.
    fn backend_name(&self) -> &str;

    /// Renders one shared logical snapshot to an RGBA8 sRGB screenshot.
    ///
    /// Missing images are skipped without failing; deterministic output depends
    /// only on the renderer configuration, registered images and snapshot.
    ///
    /// # Errors
    ///
    /// Returns [`RenderError`] for GPU device/readback failures, atlas overflow,
    /// invalid images or text layout failures.
    fn render_snapshot(&mut self, snapshot: &RuntimeSnapshot) -> Result<RgbaImage, RenderError>;
}

/// CPU RGBA8 image, sRGB encoded (the form returned by readback and written to PNG).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbaImage {
    /// Image width in pixels.
    pub width: u32,
    /// Image height in pixels.
    pub height: u32,
    /// Row-major RGBA8 bytes.
    pub pixels: Vec<u8>,
}

impl RgbaImage {
    /// Creates an image, validating the buffer length.
    ///
    /// # Errors
    ///
    /// Returns [`RenderError::InvalidImageBuffer`] when the buffer is too short
    /// or too long.
    pub fn new(width: u32, height: u32, pixels: Vec<u8>) -> Result<Self, RenderError> {
        let expected = width as usize * height as usize * 4;
        if pixels.len() != expected {
            return Err(RenderError::InvalidImageBuffer {
                expected,
                actual: pixels.len(),
            });
        }
        Ok(Self {
            width,
            height,
            pixels,
        })
    }

    /// Returns the RGBA pixel at `(x, y)`, or `None` when out of bounds.
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let index = (y as usize * self.width as usize + x as usize) * 4;
        Some([
            self.pixels[index],
            self.pixels[index + 1],
            self.pixels[index + 2],
            self.pixels[index + 3],
        ])
    }

    /// Encodes this image as PNG bytes.
    ///
    /// # Errors
    ///
    /// Returns [`RenderError::ImageEncode`] when PNG encoding fails.
    pub fn to_png_bytes(&self) -> Result<Vec<u8>, RenderError> {
        let mut output = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut output, self.width, self.height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder
                .write_header()
                .map_err(|error| RenderError::ImageEncode(error.to_string()))?;
            writer
                .write_image_data(&self.pixels)
                .map_err(|error| RenderError::ImageEncode(error.to_string()))?;
        }
        Ok(output)
    }
}

/// Text layout and color configuration for v0 rendering.
#[derive(Debug, Clone, PartialEq)]
pub struct TextStyle {
    /// Font size in design pixels.
    pub font_size: f32,
    /// Text color as linear RGB (`0.0..=1.0`).
    pub color: [f32; 3],
    /// Left origin of the text block in design pixels.
    pub origin_x: f32,
    /// Top origin of the first line in design pixels.
    pub origin_y: f32,
    /// Baseline-to-baseline distance in design pixels.
    pub line_height: f32,
}

impl Default for TextStyle {
    fn default() -> Self {
        Self {
            font_size: 32.0,
            color: [1.0, 1.0, 1.0],
            origin_x: 24.0,
            origin_y: 24.0,
            line_height: 40.0,
        }
    }
}

/// Renderer configuration frozen at construction time.
#[derive(Debug, Clone, PartialEq)]
pub struct RenderConfig {
    /// Offscreen target width in pixels (design width).
    pub width: u32,
    /// Offscreen target height in pixels (design height).
    pub height: u32,
    /// Clear color in linear premultiplied RGBA.
    pub clear_color: [f32; 4],
    /// Default style applied to all text samples.
    pub text_style: TextStyle,
}

impl Default for RenderConfig {
    fn default() -> Self {
        Self {
            width: 1920,
            height: 1080,
            clear_color: [0.0, 0.0, 0.0, 1.0],
            text_style: TextStyle::default(),
        }
    }
}

#[derive(Debug, Clone)]
struct CpuImage {
    width: u32,
    height: u32,
    /// Linear premultiplied RGBA8.
    pixels: Vec<u8>,
}

impl CpuImage {
    fn from_srgb(width: u32, height: u32, rgba: &[u8]) -> Result<Self, RenderError> {
        let expected = width as usize * height as usize * 4;
        if rgba.len() != expected {
            return Err(RenderError::InvalidImageBuffer {
                expected,
                actual: rgba.len(),
            });
        }
        let mut pixels = Vec::with_capacity(expected);
        for pixel in rgba.chunks_exact(4) {
            let alpha = f32::from(pixel[3]) / 255.0;
            let r = srgb_to_linear(pixel[0]) * alpha;
            let g = srgb_to_linear(pixel[1]) * alpha;
            let b = srgb_to_linear(pixel[2]) * alpha;
            pixels.push(linear_to_u8(r));
            pixels.push(linear_to_u8(g));
            pixels.push(linear_to_u8(b));
            pixels.push(pixel[3]);
        }
        Ok(Self {
            width,
            height,
            pixels,
        })
    }
}

fn srgb_to_linear(value: u8) -> f32 {
    let c = f32::from(value) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_u8(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// Decodes PNG bytes into straight-alpha sRGB RGBA8.
///
/// Only 8-bit RGB/RGBA/grayscale/grayscale-alpha images are accepted in v0.
///
/// # Errors
///
/// Returns [`RenderError::ImageDecode`] for malformed or unsupported PNGs.
pub fn decode_png(bytes: &[u8]) -> Result<RgbaImage, RenderError> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder
        .read_info()
        .map_err(|error| RenderError::ImageDecode(error.to_string()))?;
    let mut buffer = vec![0; reader.output_buffer_size().unwrap_or(0)];
    let info = reader
        .next_frame(&mut buffer)
        .map_err(|error| RenderError::ImageDecode(error.to_string()))?;
    let bytes = &buffer[..info.buffer_size()];
    if info.bit_depth != png::BitDepth::Eight {
        return Err(RenderError::ImageDecode(format!(
            "unsupported PNG bit depth {:?} (only 8-bit is supported)",
            info.bit_depth
        )));
    }
    let pixel_count = info.width as usize * info.height as usize;
    let pixels = match info.color_type {
        png::ColorType::Rgba => {
            if bytes.len() != pixel_count * 4 {
                return Err(RenderError::ImageDecode("truncated RGBA PNG".to_string()));
            }
            bytes.to_vec()
        }
        png::ColorType::Rgb => {
            if bytes.len() != pixel_count * 3 {
                return Err(RenderError::ImageDecode("truncated RGB PNG".to_string()));
            }
            let mut out = Vec::with_capacity(pixel_count * 4);
            for pixel in bytes.chunks_exact(3) {
                out.extend_from_slice(&[pixel[0], pixel[1], pixel[2], 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity(pixel_count * 4);
            for pixel in bytes.chunks_exact(2) {
                out.extend_from_slice(&[pixel[0], pixel[0], pixel[0], pixel[1]]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity(pixel_count * 4);
            for &value in bytes {
                out.extend_from_slice(&[value, value, value, 255]);
            }
            out
        }
        png::ColorType::Indexed => {
            return Err(RenderError::ImageDecode(
                "indexed PNG was not expanded".to_string(),
            ));
        }
    };
    RgbaImage::new(info.width, info.height, pixels)
}

#[derive(Debug, Clone, Copy)]
struct AtlasRect {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

struct Atlas {
    size: u32,
    pixels: Vec<u8>,
    cursor_x: u32,
    cursor_y: u32,
    row_height: u32,
}

impl Atlas {
    fn new(size: u32) -> Self {
        Self {
            size,
            pixels: vec![0; (size * size * 4) as usize],
            cursor_x: 0,
            cursor_y: 0,
            row_height: 0,
        }
    }

    fn alloc(&mut self, width: u32, height: u32, source: &[u8]) -> Result<AtlasRect, RenderError> {
        if width == 0 || height == 0 {
            return Ok(AtlasRect {
                x: 0,
                y: 0,
                width,
                height,
            });
        }
        if width + 1 > self.size || height + 1 > self.size {
            return Err(RenderError::AtlasFull { width, height });
        }
        if self.cursor_x + width + 1 > self.size {
            self.cursor_y += self.row_height + 1;
            self.cursor_x = 0;
            self.row_height = 0;
        }
        if self.cursor_y + height + 1 > self.size {
            return Err(RenderError::AtlasFull { width, height });
        }
        let rect = AtlasRect {
            x: self.cursor_x,
            y: self.cursor_y,
            width,
            height,
        };
        for row in 0..height {
            let source_start = (row * width * 4) as usize;
            let dest_start = (((rect.y + row) * self.size + rect.x) * 4) as usize;
            let row_bytes = (width * 4) as usize;
            self.pixels[dest_start..dest_start + row_bytes]
                .copy_from_slice(&source[source_start..source_start + row_bytes]);
        }
        self.cursor_x += width + 1;
        self.row_height = self.row_height.max(height);
        Ok(rect)
    }

    fn uv_rect(&self, rect: AtlasRect) -> [f32; 4] {
        let size = self.size as f32;
        [
            rect.x as f32 / size,
            rect.y as f32 / size,
            (rect.x + rect.width) as f32 / size,
            (rect.y + rect.height) as f32 / size,
        ]
    }
}

fn push_quad(
    vertices: &mut Vec<[f32; 8]>,
    positions: [[f32; 2]; 4],
    uv: [[f32; 2]; 4],
    tint_premultiplied: [f32; 4],
) {
    let order = [0usize, 1, 2, 0, 2, 3];
    for index in order {
        let [px, py] = positions[index];
        let [u, v] = uv[index];
        vertices.push([
            px,
            py,
            u,
            v,
            tint_premultiplied[0],
            tint_premultiplied[1],
            tint_premultiplied[2],
            tint_premultiplied[3],
        ]);
    }
}

fn design_to_ndc(x: f32, y: f32, width: f32, height: f32) -> [f32; 2] {
    [x / width * 2.0 - 1.0, 1.0 - y / height * 2.0]
}

/// Headless wgpu renderer. It renders to an offscreen sRGB RGBA8 texture and
/// reads back bytes; no window or swapchain is required.
pub struct WgpuRenderer {
    config: RenderConfig,
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    font: Option<Font>,
    images: BTreeMap<AssetId, CpuImage>,
    adapter_name: String,
}

impl WgpuRenderer {
    /// Creates a headless wgpu renderer.
    ///
    /// `font_bytes` is an optional TTF/OTF/TTC font used for all text samples.
    ///
    /// # Errors
    ///
    /// Returns [`RenderError::NoAdapter`], [`RenderError::Device`] or
    /// [`RenderError::Font`].
    pub fn new(config: RenderConfig, font_bytes: Option<&[u8]>) -> Result<Self, RenderError> {
        let font = match font_bytes {
            Some(bytes) => Some(
                Font::from_bytes(bytes, FontSettings::default())
                    .map_err(|error| RenderError::Font(error.to_string()))?,
            ),
            None => None,
        };

        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::default());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
        }))
        .map_err(|error| RenderError::NoAdapter(error.to_string()))?;
        let adapter_info = adapter.get_info();
        let adapter_name = format!("{} ({:?})", adapter_info.name, adapter_info.backend);

        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("framecore-render-device"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::default(),
            memory_hints: wgpu::MemoryHints::default(),
            trace: wgpu::Trace::Off,
        }))
        .map_err(|error| RenderError::Device(error.to_string()))?;

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("framecore-sprite-shader"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("framecore-atlas-bind-group-layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("framecore-pipeline-layout"),
            bind_group_layouts: &[&bind_group_layout],
            push_constant_ranges: &[],
        });

        let vertex_attributes = [
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x2,
                offset: 0,
                shader_location: 0,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x2,
                offset: 8,
                shader_location: 1,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x4,
                offset: 16,
                shader_location: 2,
            },
        ];
        let vertex_layout = wgpu::VertexBufferLayout {
            array_stride: 32,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &vertex_attributes,
        };

        let premultiplied_blend = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
        };

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("framecore-sprite-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[vertex_layout],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8UnormSrgb,
                    blend: Some(premultiplied_blend),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                unclipped_depth: false,
                polygon_mode: wgpu::PolygonMode::Fill,
                conservative: false,
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("framecore-atlas-sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        Ok(Self {
            config,
            device,
            queue,
            pipeline,
            bind_group_layout,
            sampler,
            font,
            images: BTreeMap::new(),
            adapter_name,
        })
    }

    /// Returns the adapter description selected for this renderer.
    pub fn adapter_name(&self) -> &str {
        &self.adapter_name
    }

    /// Registers straight-alpha sRGB RGBA8 pixels for `id`.
    ///
    /// # Errors
    ///
    /// Returns [`RenderError::InvalidImageBuffer`] when the pixel buffer length
    /// does not equal `width * height * 4`.
    pub fn register_image_srgb(
        &mut self,
        id: AssetId,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<(), RenderError> {
        let image = CpuImage::from_srgb(width, height, rgba)?;
        self.images.insert(id, image);
        Ok(())
    }

    /// Decodes PNG bytes and registers them under `id`.
    ///
    /// # Errors
    ///
    /// Propagates [`RenderError::ImageDecode`] or
    /// [`RenderError::InvalidImageBuffer`].
    pub fn register_png(&mut self, id: AssetId, png_bytes: &[u8]) -> Result<(), RenderError> {
        let image = decode_png(png_bytes)?;
        self.register_image_srgb(id, image.width, image.height, &image.pixels)
    }

    fn build_vertices(
        &self,
        snapshot: &RuntimeSnapshot,
        atlas: &mut Atlas,
    ) -> Result<Vec<[f32; 8]>, RenderError> {
        let width = self.config.width as f32;
        let height = self.config.height as f32;

        let mut image_rects: BTreeMap<&AssetId, AtlasRect> = BTreeMap::new();
        for (id, image) in &self.images {
            let rect = atlas.alloc(image.width, image.height, &image.pixels)?;
            image_rects.insert(id, rect);
        }

        let mut vertices: Vec<[f32; 8]> = Vec::new();
        for visual in &snapshot.visuals {
            if !visual.visible {
                continue;
            }
            let Some(image) = self.images.get(&visual.asset_id) else {
                continue;
            };
            let Some(rect) = image_rects.get(&visual.asset_id).copied() else {
                continue;
            };
            let uv_rect = atlas.uv_rect(rect);
            let half_w = image.width as f32 * 0.5 * visual.scale_x.abs();
            let half_h = image.height as f32 * 0.5 * visual.scale_y.abs();
            let center_x = width * 0.5 + visual.x;
            let center_y = height * 0.5 + visual.y;
            let angle = visual.rotation_degrees.to_radians();
            let cos = angle.cos();
            let sin = angle.sin();
            let corners = [
                (-half_w, -half_h),
                (half_w, -half_h),
                (half_w, half_h),
                (-half_w, half_h),
            ];
            let mut design_positions = [[0.0_f32; 2]; 4];
            for (index, (local_x, local_y)) in corners.into_iter().enumerate() {
                let rotated_x = local_x * cos - local_y * sin;
                let rotated_y = local_x * sin + local_y * cos;
                design_positions[index] =
                    design_to_ndc(center_x + rotated_x, center_y + rotated_y, width, height);
            }
            let uvs = [
                [uv_rect[0], uv_rect[1]],
                [uv_rect[2], uv_rect[1]],
                [uv_rect[2], uv_rect[3]],
                [uv_rect[0], uv_rect[3]],
            ];
            let opacity = visual.opacity.clamp(0.0, 1.0);
            push_quad(
                &mut vertices,
                design_positions,
                uvs,
                [opacity, opacity, opacity, opacity],
            );
        }

        if let Some(font) = &self.font {
            let style = &self.config.text_style;
            let color_premultiplied = [
                style.color[0].clamp(0.0, 1.0),
                style.color[1].clamp(0.0, 1.0),
                style.color[2].clamp(0.0, 1.0),
                1.0,
            ];
            for text in &snapshot.texts {
                if text.visible_text.is_empty() {
                    continue;
                }
                let mut pen_x = style.origin_x;
                let mut baseline = style.origin_y + style.font_size;
                for ch in text.visible_text.chars() {
                    if ch == '\n' {
                        pen_x = style.origin_x;
                        baseline += style.line_height;
                        continue;
                    }
                    if ch == '\r' {
                        continue;
                    }
                    let (metrics, bitmap) = font.rasterize(ch, style.font_size);
                    if metrics.width > 0 && metrics.height > 0 {
                        let mut glyph = Vec::with_capacity(metrics.width * metrics.height * 4);
                        for &coverage in &bitmap {
                            glyph.extend_from_slice(&[coverage, coverage, coverage, coverage]);
                        }
                        let rect =
                            atlas.alloc(metrics.width as u32, metrics.height as u32, &glyph)?;
                        let uv_rect = atlas.uv_rect(rect);
                        let x0 = pen_x + metrics.xmin as f32;
                        let y0 = baseline - (metrics.ymin + metrics.height as i32) as f32;
                        let x1 = x0 + metrics.width as f32;
                        let y1 = y0 + metrics.height as f32;
                        let positions = [
                            design_to_ndc(x0, y0, width, height),
                            design_to_ndc(x1, y0, width, height),
                            design_to_ndc(x1, y1, width, height),
                            design_to_ndc(x0, y1, width, height),
                        ];
                        let uvs = [
                            [uv_rect[0], uv_rect[1]],
                            [uv_rect[2], uv_rect[1]],
                            [uv_rect[2], uv_rect[3]],
                            [uv_rect[0], uv_rect[3]],
                        ];
                        push_quad(&mut vertices, positions, uvs, color_premultiplied);
                    }
                    pen_x += metrics.advance_width;
                }
            }
        }

        Ok(vertices)
    }
}

impl RenderBackend for WgpuRenderer {
    fn backend_name(&self) -> &str {
        "wgpu"
    }

    fn render_snapshot(&mut self, snapshot: &RuntimeSnapshot) -> Result<RgbaImage, RenderError> {
        let mut atlas_size = 64;
        let (vertices, atlas) = loop {
            let mut atlas = Atlas::new(atlas_size);
            match self.build_vertices(snapshot, &mut atlas) {
                Ok(vertices) => break (vertices, atlas),
                Err(RenderError::AtlasFull { .. }) if atlas_size < MAX_ATLAS_SIZE => {
                    atlas_size *= 2;
                }
                Err(error) => return Err(error),
            }
        };
        let vertex_bytes: Vec<u8> = vertices
            .iter()
            .flat_map(|vertex| vertex.iter().flat_map(|value| value.to_le_bytes()))
            .collect();

        let atlas_texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("framecore-atlas-texture"),
            size: wgpu::Extent3d {
                width: atlas.size,
                height: atlas.size,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &atlas_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &atlas.pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(atlas.size * 4),
                rows_per_image: Some(atlas.size),
            },
            wgpu::Extent3d {
                width: atlas.size,
                height: atlas.size,
                depth_or_array_layers: 1,
            },
        );
        let atlas_view = atlas_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("framecore-atlas-bind-group"),
            layout: &self.bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&atlas_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });

        let target = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("framecore-render-target"),
            size: wgpu::Extent3d {
                width: self.config.width,
                height: self.config.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let target_view = target.create_view(&wgpu::TextureViewDescriptor::default());

        let vertex_buffer = if vertex_bytes.is_empty() {
            None
        } else {
            let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("framecore-vertex-buffer"),
                size: vertex_bytes.len() as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.queue.write_buffer(&buffer, 0, &vertex_bytes);
            Some(buffer)
        };

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("framecore-encoder"),
            });
        {
            let clear = self.config.clear_color;
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("framecore-render-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: f64::from(clear[0]),
                            g: f64::from(clear[1]),
                            b: f64::from(clear[2]),
                            a: f64::from(clear[3]),
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            if let Some(vertex_buffer) = &vertex_buffer {
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, &bind_group, &[]);
                pass.set_vertex_buffer(0, vertex_buffer.slice(..));
                pass.draw(0..vertices.len() as u32, 0..1);
            }
        }

        let unpadded_bytes_per_row = self.config.width * 4;
        let alignment = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded_bytes_per_row = unpadded_bytes_per_row.div_ceil(alignment) * alignment;
        let output_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("framecore-readback-buffer"),
            size: u64::from(padded_bytes_per_row) * u64::from(self.config.height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &target,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &output_buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_bytes_per_row),
                    rows_per_image: Some(self.config.height),
                },
            },
            wgpu::Extent3d {
                width: self.config.width,
                height: self.config.height,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit(Some(encoder.finish()));

        let slice = output_buffer.slice(..);
        let (sender, receiver) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
        let _ = self.device.poll(wgpu::PollType::Wait);
        receiver
            .recv()
            .map_err(|error| RenderError::Readback(error.to_string()))?
            .map_err(|error| RenderError::Readback(error.to_string()))?;

        let mapped = slice.get_mapped_range();
        let mut pixels =
            Vec::with_capacity((self.config.width as usize) * (self.config.height as usize) * 4);
        for row in 0..self.config.height as usize {
            let start = row * padded_bytes_per_row as usize;
            let end = start + unpadded_bytes_per_row as usize;
            pixels.extend_from_slice(&mapped[start..end]);
        }
        drop(mapped);
        output_buffer.unmap();

        RgbaImage::new(self.config.width, self.config.height, pixels)
    }
}
