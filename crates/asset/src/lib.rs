//! Logical asset indexing, file loading, content hashing and async prefetch (T1.4).
//!
//! The project schema separates asset library entries from bindings. This crate
//! resolves each [`AssetId`] to a safe project-relative path, loads bytes,
//! records a deterministic content hash and validates basic file signatures.
//! Problems are returned as located [`AssetError`] values instead of panicking,
//! so missing or corrupt files can be diagnosed and replaced by a caller-defined
//! fallback.
//!
//! Content hashes use 64-bit FNV-1a, which is deterministic across platforms and
//! Rust versions and sufficient for cache keys and change detection. It is not a
//! cryptographic integrity hash.

#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::thread;

use framecore_core::{Asset, AssetId, AssetKind, Project, is_safe_relative_asset_path};

/// Computes the deterministic 64-bit FNV-1a content hash of `bytes`.
pub fn content_hash(bytes: &[u8]) -> u64 {
    const OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    let mut hash = OFFSET_BASIS;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(PRIME);
    }
    hash
}

/// Basic file signature detected from the leading bytes of an asset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AssetFormat {
    /// PNG image.
    Png,
    /// JPEG image.
    Jpeg,
    /// GIF image.
    Gif,
    /// WebP image.
    WebP,
    /// SVG text image.
    Svg,
    /// Ogg container (Vorbis/Opus audio in FrameCore projects).
    Ogg,
    /// RIFF WAVE audio.
    Wav,
    /// FLAC audio.
    Flac,
    /// TrueType font.
    Ttf,
    /// OpenType font.
    Otf,
    /// WOFF font.
    Woff,
    /// WOFF2 font.
    Woff2,
    /// Signature not recognized.
    Unknown,
}

impl AssetFormat {
    /// Detects the file signature from leading bytes.
    pub fn detect(bytes: &[u8]) -> Self {
        if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
            return Self::Png;
        }
        if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
            return Self::Jpeg;
        }
        if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
            return Self::Gif;
        }
        if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
            return Self::WebP;
        }
        if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE" {
            return Self::Wav;
        }
        if bytes.starts_with(b"OggS") {
            return Self::Ogg;
        }
        if bytes.starts_with(b"fLaC") {
            return Self::Flac;
        }
        if bytes.starts_with(&[0x00, 0x01, 0x00, 0x00]) || bytes.starts_with(b"true") {
            return Self::Ttf;
        }
        if bytes.starts_with(b"OTTO") {
            return Self::Otf;
        }
        if bytes.starts_with(b"wOFF") {
            return Self::Woff;
        }
        if bytes.starts_with(b"wOF2") {
            return Self::Woff2;
        }
        let text_prefix = bytes
            .strip_prefix(&[0xEF, 0xBB, 0xBF])
            .unwrap_or(bytes)
            .iter()
            .copied()
            .skip_while(u8::is_ascii_whitespace)
            .take(16)
            .collect::<Vec<u8>>();
        if text_prefix.starts_with(b"<svg") || text_prefix.starts_with(b"<?xml") {
            return Self::Svg;
        }
        Self::Unknown
    }

    /// Returns whether this signature is acceptable for `kind`.
    ///
    /// Kinds without a fixed binary signature (scripts, shaders, Live2D bundles,
    /// binary data, UI, presets and video containers) accept any detected format.
    pub fn is_compatible_with(self, kind: AssetKind) -> bool {
        match kind {
            AssetKind::Image => matches!(
                self,
                Self::Png | Self::Jpeg | Self::Gif | Self::WebP | Self::Svg
            ),
            AssetKind::Audio => matches!(self, Self::Ogg | Self::Wav | Self::Flac),
            AssetKind::Font => matches!(self, Self::Ttf | Self::Otf | Self::Woff | Self::Woff2),
            AssetKind::Live2d
            | AssetKind::Video
            | AssetKind::Script
            | AssetKind::Shader
            | AssetKind::AnimationPreset
            | AssetKind::Ui
            | AssetKind::Binary => true,
        }
    }
}

/// Located asset diagnostic. It is used both for index construction and loading.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssetError {
    /// Two asset library entries share one identifier.
    DuplicateId {
        /// Duplicated identifier.
        asset_id: AssetId,
    },
    /// The asset path is not a safe project-relative `/` path.
    UnsafePath {
        /// Asset identifier.
        asset_id: AssetId,
        /// Rejected path.
        path: String,
    },
    /// No asset library entry has this identifier.
    UnknownId {
        /// Requested identifier.
        asset_id: AssetId,
    },
    /// The asset file does not exist.
    Missing {
        /// Asset identifier.
        asset_id: AssetId,
        /// Project-relative path.
        path: String,
    },
    /// The asset file could not be read.
    Read {
        /// Asset identifier.
        asset_id: AssetId,
        /// Project-relative path.
        path: String,
        /// Operating-system error text.
        message: String,
    },
    /// The asset file is zero bytes long.
    Empty {
        /// Asset identifier.
        asset_id: AssetId,
        /// Project-relative path.
        path: String,
    },
    /// The detected signature does not match the declared asset kind.
    FormatMismatch {
        /// Asset identifier.
        asset_id: AssetId,
        /// Project-relative path.
        path: String,
        /// Declared kind.
        expected: AssetKind,
        /// Detected signature.
        detected: AssetFormat,
    },
}

impl fmt::Display for AssetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateId { asset_id } => {
                write!(f, "duplicate asset id `{asset_id}`")
            }
            Self::UnsafePath { asset_id, path } => write!(
                f,
                "asset `{asset_id}` has unsafe path `{path}` (must be relative, use '/', no '.' or '..')"
            ),
            Self::UnknownId { asset_id } => {
                write!(f, "unknown asset id `{asset_id}`")
            }
            Self::Missing { asset_id, path } => {
                write!(f, "asset `{asset_id}` is missing: `{path}` does not exist")
            }
            Self::Read {
                asset_id,
                path,
                message,
            } => write!(
                f,
                "failed to read asset `{asset_id}` at `{path}`: {message}"
            ),
            Self::Empty { asset_id, path } => {
                write!(f, "asset `{asset_id}` at `{path}` is empty")
            }
            Self::FormatMismatch {
                asset_id,
                path,
                expected,
                detected,
            } => write!(
                f,
                "asset `{asset_id}` at `{path}` has format {detected:?} which does not match declared kind {expected:?}"
            ),
        }
    }
}

impl std::error::Error for AssetError {}

/// Resolved asset library entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetEntry {
    /// Asset identifier.
    pub id: AssetId,
    /// Display name.
    pub name: String,
    /// Declared asset kind.
    pub kind: AssetKind,
    /// Validated project-relative path using `/` separators.
    pub relative_path: String,
    /// Path joined to the project root.
    pub absolute_path: PathBuf,
}

/// Validated lookup table from logical asset IDs to project files.
#[derive(Debug, Clone)]
pub struct AssetIndex {
    root: PathBuf,
    entries: Vec<AssetEntry>,
}

impl AssetIndex {
    /// Builds an index for `project` rooted at `root`.
    ///
    /// Collects every duplicate ID or unsafe path issue instead of failing fast.
    ///
    /// # Errors
    ///
    /// Returns all [`AssetError`] issues found in the asset library.
    pub fn from_project(
        root: impl Into<PathBuf>,
        project: &Project,
    ) -> Result<Self, Vec<AssetError>> {
        let root = root.into();
        Self::from_assets(root, &project.assets)
    }

    /// Builds an index from a slice of asset entries.
    ///
    /// # Errors
    ///
    /// Returns all duplicate ID or unsafe path issues found.
    pub fn from_assets(
        root: impl Into<PathBuf>,
        assets: &[Asset],
    ) -> Result<Self, Vec<AssetError>> {
        let root = root.into();
        let mut entries = Vec::with_capacity(assets.len());
        let mut seen = HashMap::new();
        let mut errors = Vec::new();

        for asset in assets {
            if seen.insert(asset.id.as_str(), ()).is_some() {
                errors.push(AssetError::DuplicateId {
                    asset_id: asset.id.clone(),
                });
                continue;
            }
            if !is_safe_relative_asset_path(&asset.path) {
                errors.push(AssetError::UnsafePath {
                    asset_id: asset.id.clone(),
                    path: asset.path.clone(),
                });
                continue;
            }
            let absolute_path = root.join(&asset.path);
            entries.push(AssetEntry {
                id: asset.id.clone(),
                name: asset.name.clone(),
                kind: asset.kind,
                relative_path: asset.path.clone(),
                absolute_path,
            });
        }

        if errors.is_empty() {
            Ok(Self { root, entries })
        } else {
            Err(errors)
        }
    }

    /// Returns the project root used to resolve relative asset paths.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Returns all indexed entries in declaration order.
    pub fn entries(&self) -> &[AssetEntry] {
        &self.entries
    }

    /// Looks up an entry by logical asset ID.
    pub fn get(&self, id: &AssetId) -> Option<&AssetEntry> {
        self.entries.iter().find(|entry| &entry.id == id)
    }

    /// Resolves an asset ID to an absolute path.
    pub fn resolve(&self, id: &AssetId) -> Option<&Path> {
        self.get(id).map(|entry| entry.absolute_path.as_path())
    }
}

/// Bytes loaded from one asset, with hash and detected signature.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedAsset {
    /// Asset identifier.
    pub id: AssetId,
    /// Declared asset kind.
    pub kind: AssetKind,
    /// Project-relative path.
    pub relative_path: String,
    /// Loaded bytes.
    pub bytes: Arc<[u8]>,
    /// Deterministic FNV-1a content hash.
    pub content_hash: u64,
    /// Detected file signature.
    pub format: AssetFormat,
}

/// Outcome of loading an asset with a caller-supplied fallback.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FallbackLoad {
    /// The loaded asset, or the fallback clone when loading failed.
    pub asset: LoadedAsset,
    /// The original loading error, kept for diagnostics when fallback was used.
    pub error: Option<AssetError>,
    /// Whether `asset` is the fallback rather than the requested file.
    pub used_fallback: bool,
}

/// Loads assets through an [`AssetIndex`].
#[derive(Debug, Clone)]
pub struct AssetLoader {
    index: AssetIndex,
}

impl AssetLoader {
    /// Creates a loader for `index`.
    pub fn new(index: AssetIndex) -> Self {
        Self { index }
    }

    /// Returns the underlying index.
    pub fn index(&self) -> &AssetIndex {
        &self.index
    }

    /// Loads, validates and hashes one asset.
    ///
    /// # Errors
    ///
    /// Returns a located [`AssetError`] for unknown IDs, missing/unreadable or
    /// empty files and signature/kind mismatches.
    pub fn load(&self, id: &AssetId) -> Result<LoadedAsset, AssetError> {
        let entry = self.index.get(id).ok_or_else(|| AssetError::UnknownId {
            asset_id: id.clone(),
        })?;
        let bytes = match fs::read(&entry.absolute_path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Err(AssetError::Missing {
                    asset_id: entry.id.clone(),
                    path: entry.relative_path.clone(),
                });
            }
            Err(error) => {
                return Err(AssetError::Read {
                    asset_id: entry.id.clone(),
                    path: entry.relative_path.clone(),
                    message: error.to_string(),
                });
            }
        };
        if bytes.is_empty() {
            return Err(AssetError::Empty {
                asset_id: entry.id.clone(),
                path: entry.relative_path.clone(),
            });
        }
        let format = AssetFormat::detect(&bytes);
        if !format.is_compatible_with(entry.kind) {
            return Err(AssetError::FormatMismatch {
                asset_id: entry.id.clone(),
                path: entry.relative_path.clone(),
                expected: entry.kind,
                detected: format,
            });
        }
        let content_hash = content_hash(&bytes);
        Ok(LoadedAsset {
            id: entry.id.clone(),
            kind: entry.kind,
            relative_path: entry.relative_path.clone(),
            bytes: Arc::from(bytes),
            content_hash,
            format,
        })
    }

    /// Loads `id` and falls back to `fallback` when loading fails.
    ///
    /// The original [`AssetError`] is preserved in the returned
    /// [`FallbackLoad`] so callers can log, display and replace the fallback
    /// later without crashing. Loading failures are never hidden.
    pub fn load_with_fallback(&self, id: &AssetId, fallback: &LoadedAsset) -> FallbackLoad {
        match self.load(id) {
            Ok(asset) => FallbackLoad {
                asset,
                error: None,
                used_fallback: false,
            },
            Err(error) => FallbackLoad {
                asset: fallback.clone(),
                error: Some(error),
                used_fallback: true,
            },
        }
    }

    /// Starts a background prefetch of `ids` in request order.
    ///
    /// The returned handle yields results in the same order as `ids`. Errors are
    /// reported per asset and never abort the prefetch of later IDs.
    pub fn preload_async(self: &Arc<Self>, ids: Vec<AssetId>) -> AssetPreloader {
        let (sender, receiver) = mpsc::channel();
        let loader = Arc::clone(self);
        thread::spawn(move || {
            for id in ids {
                if sender.send(loader.load(&id)).is_err() {
                    break;
                }
            }
        });
        AssetPreloader { receiver }
    }

    /// Loads every indexed asset and returns a deterministic report.
    pub fn load_all(&self) -> PreloadReport {
        let mut report = PreloadReport::default();
        for entry in &self.index.entries {
            match self.load(&entry.id) {
                Ok(asset) => report.loaded.push(asset),
                Err(error) => report.failures.push(error),
            }
        }
        report.failures.sort_by_key(|left| left.to_string());
        report
    }
}

/// Background prefetch handle.
#[derive(Debug)]
pub struct AssetPreloader {
    receiver: Receiver<Result<LoadedAsset, AssetError>>,
}

impl AssetPreloader {
    /// Non-blocking poll for the next completed asset.
    pub fn try_recv(&self) -> Option<Result<LoadedAsset, AssetError>> {
        self.receiver.try_recv().ok()
    }

    /// Waits for all requested assets and returns the report in request order.
    pub fn collect(self) -> PreloadReport {
        let mut report = PreloadReport::default();
        for result in self.receiver {
            match result {
                Ok(asset) => report.loaded.push(asset),
                Err(error) => report.failures.push(error),
            }
        }
        report
    }
}

/// Result of loading or prefetching multiple assets.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PreloadReport {
    /// Successfully loaded assets, in request/declaration order.
    pub loaded: Vec<LoadedAsset>,
    /// Failures, one per failed request/entry.
    pub failures: Vec<AssetError>,
}

impl PreloadReport {
    /// Returns `true` when every requested asset loaded successfully.
    pub fn is_ok(&self) -> bool {
        self.failures.is_empty()
    }
}

/// Simple in-memory cache of successfully loaded assets.
#[derive(Debug, Default)]
pub struct AssetCache {
    entries: HashMap<AssetId, LoadedAsset>,
}

impl AssetCache {
    /// Creates an empty cache.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns a cached asset by ID.
    pub fn get(&self, id: &AssetId) -> Option<&LoadedAsset> {
        self.entries.get(id)
    }

    /// Returns the number of cached assets.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when no asset is cached.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Returns a cached asset or loads it through `loader` and caches successes.
    ///
    /// # Errors
    ///
    /// Propagates the [`AssetError`] from [`AssetLoader::load`]; failures are
    /// not cached.
    pub fn get_or_load(
        &mut self,
        loader: &AssetLoader,
        id: &AssetId,
    ) -> Result<&LoadedAsset, AssetError> {
        if !self.entries.contains_key(id) {
            let loaded = loader.load(id)?;
            self.entries.insert(id.clone(), loaded);
        }
        self.entries.get(id).ok_or_else(|| AssetError::UnknownId {
            asset_id: id.clone(),
        })
    }

    /// Inserts an already loaded asset and returns the previous value if any.
    pub fn insert(&mut self, asset: LoadedAsset) -> Option<LoadedAsset> {
        self.entries.insert(asset.id.clone(), asset)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use framecore_core::{ProjectId, ProjectSettings, Resolution, Timebase};

    fn temp_root(name: &str) -> PathBuf {
        let mut path = std::env::temp_dir();
        path.push(format!(
            "framecore-asset-test-{}-{name}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn asset(id: &str, kind: AssetKind, path: &str) -> Asset {
        Asset {
            id: AssetId::new(id).unwrap(),
            name: id.to_string(),
            kind,
            path: path.to_string(),
            tags: Vec::new(),
        }
    }

    fn project(assets: Vec<Asset>) -> Project {
        Project {
            schema_version: framecore_core::CURRENT_SCHEMA_VERSION,
            id: ProjectId::new("project.test").unwrap(),
            name: "Test".to_string(),
            version: "0.1.0".to_string(),
            settings: ProjectSettings {
                timebase: Timebase::new(600, 60).unwrap(),
                resolution: Resolution {
                    width: 1280,
                    height: 720,
                },
            },
            assets,
            story: Default::default(),
        }
    }

    const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3];
    const OGG: &[u8] = b"OggS\0\0\0\0test";

    #[test]
    fn detects_common_signatures() {
        assert_eq!(AssetFormat::detect(PNG), AssetFormat::Png);
        assert_eq!(
            AssetFormat::detect(&[0xFF, 0xD8, 0xFF, 0]),
            AssetFormat::Jpeg
        );
        assert_eq!(AssetFormat::detect(b"GIF89a..."), AssetFormat::Gif);
        assert_eq!(
            AssetFormat::detect(b"RIFF\0\0\0\0WEBPVP8 "),
            AssetFormat::WebP
        );
        assert_eq!(
            AssetFormat::detect(b"RIFF\0\0\0\0WAVEfmt "),
            AssetFormat::Wav
        );
        assert_eq!(AssetFormat::detect(OGG), AssetFormat::Ogg);
        assert_eq!(AssetFormat::detect(b"fLaC...."), AssetFormat::Flac);
        assert_eq!(AssetFormat::detect(b"OTTO...."), AssetFormat::Otf);
        assert_eq!(AssetFormat::detect(b"  <svg></svg>"), AssetFormat::Svg);
        assert_eq!(AssetFormat::detect(b"random"), AssetFormat::Unknown);
    }

    #[test]
    fn hashes_are_deterministic_and_sensitive_to_content() {
        assert_eq!(content_hash(b"hello"), content_hash(b"hello"));
        assert_ne!(content_hash(b"hello"), content_hash(b"hello!"));
        assert_eq!(content_hash(b""), 0xcbf2_9ce4_8422_2325);
    }

    #[test]
    fn index_resolves_safe_paths_and_reports_unsafe_and_duplicates() {
        let root = temp_root("index");
        let valid_project = project(vec![
            asset("asset.bg", AssetKind::Image, "images/bg.png"),
            asset("asset.bgm", AssetKind::Audio, "audio/bgm.ogg"),
        ]);
        let index = AssetIndex::from_project(&root, &valid_project).unwrap();
        let bg = AssetId::new("asset.bg").unwrap();
        assert_eq!(
            index.resolve(&bg).unwrap(),
            root.join("images").join("bg.png").as_path()
        );
        assert_eq!(index.entries().len(), 2);
        let _ = fs::remove_dir_all(&root);

        let bad = project(vec![
            asset("asset.a", AssetKind::Image, "../escape.png"),
            asset("asset.a", AssetKind::Image, "ok.png"),
        ]);
        let errors = AssetIndex::from_project(&root, &bad).unwrap_err();
        assert!(
            errors
                .iter()
                .any(|error| matches!(error, AssetError::UnsafePath { .. }))
        );
        assert!(
            errors
                .iter()
                .any(|error| matches!(error, AssetError::DuplicateId { .. }))
        );
    }

    #[test]
    fn loads_valid_files_hashes_and_uses_cache() {
        let root = temp_root("load");
        fs::create_dir_all(root.join("images")).unwrap();
        fs::create_dir_all(root.join("audio")).unwrap();
        fs::write(root.join("images/bg.png"), PNG).unwrap();
        fs::write(root.join("audio/bgm.ogg"), OGG).unwrap();

        let project = project(vec![
            asset("asset.bg", AssetKind::Image, "images/bg.png"),
            asset("asset.bgm", AssetKind::Audio, "audio/bgm.ogg"),
        ]);
        let loader = AssetLoader::new(AssetIndex::from_project(&root, &project).unwrap());
        let bg = loader.load(&AssetId::new("asset.bg").unwrap()).unwrap();
        assert_eq!(bg.format, AssetFormat::Png);
        assert_eq!(bg.content_hash, content_hash(PNG));
        assert_eq!(bg.bytes.as_ref(), PNG);

        let mut cache = AssetCache::new();
        let id = AssetId::new("asset.bg").unwrap();
        assert!(cache.get_or_load(&loader, &id).is_ok());
        assert_eq!(cache.len(), 1);
        assert!(cache.get_or_load(&loader, &id).is_ok());
        assert_eq!(cache.len(), 1);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn reports_missing_empty_and_format_mismatch() {
        let root = temp_root("errors");
        fs::create_dir_all(root.join("media")).unwrap();
        fs::write(root.join("media/empty.png"), b"").unwrap();
        fs::write(root.join("media/wrong.png"), OGG).unwrap();

        let project = project(vec![
            asset("asset.missing", AssetKind::Image, "media/missing.png"),
            asset("asset.empty", AssetKind::Image, "media/empty.png"),
            asset("asset.wrong", AssetKind::Image, "media/wrong.png"),
        ]);
        let loader = AssetLoader::new(AssetIndex::from_project(&root, &project).unwrap());

        assert!(matches!(
            loader.load(&AssetId::new("asset.missing").unwrap()),
            Err(AssetError::Missing { .. })
        ));
        assert!(matches!(
            loader.load(&AssetId::new("asset.empty").unwrap()),
            Err(AssetError::Empty { .. })
        ));
        assert!(matches!(
            loader.load(&AssetId::new("asset.wrong").unwrap()),
            Err(AssetError::FormatMismatch {
                expected: AssetKind::Image,
                detected: AssetFormat::Ogg,
                ..
            })
        ));
        assert!(matches!(
            loader.load(&AssetId::new("asset.unknown").unwrap()),
            Err(AssetError::UnknownId { .. })
        ));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn async_prefetch_preserves_request_order_and_collects_failures() {
        let root = temp_root("prefetch");
        fs::create_dir_all(root.join("images")).unwrap();
        fs::write(root.join("images/bg.png"), PNG).unwrap();

        let project = project(vec![
            asset("asset.bg", AssetKind::Image, "images/bg.png"),
            asset("asset.missing", AssetKind::Image, "images/missing.png"),
        ]);
        let loader = Arc::new(AssetLoader::new(
            AssetIndex::from_project(&root, &project).unwrap(),
        ));
        let ids = vec![
            AssetId::new("asset.bg").unwrap(),
            AssetId::new("asset.missing").unwrap(),
        ];
        let report = loader.preload_async(ids).collect();
        assert_eq!(report.loaded.len(), 1);
        assert_eq!(report.loaded[0].id.as_str(), "asset.bg");
        assert_eq!(report.failures.len(), 1);
        assert!(!report.is_ok());

        let all = loader.load_all();
        assert_eq!(all.loaded.len(), 1);
        assert_eq!(all.failures.len(), 1);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn missing_asset_uses_explicit_fallback_and_keeps_diagnostic() {
        let root = temp_root("fallback");
        let project = project(vec![asset(
            "asset.missing",
            AssetKind::Image,
            "images/missing.png",
        )]);
        let loader = AssetLoader::new(AssetIndex::from_project(&root, &project).unwrap());
        let fallback = LoadedAsset {
            id: AssetId::new("asset.missing").unwrap(),
            kind: AssetKind::Image,
            relative_path: String::new(),
            bytes: Arc::from(PNG),
            content_hash: content_hash(PNG),
            format: AssetFormat::Png,
        };
        let result = loader.load_with_fallback(&fallback.id, &fallback);
        assert!(result.used_fallback);
        assert!(matches!(result.error, Some(AssetError::Missing { .. })));
        assert_eq!(result.asset, fallback);
        let _ = fs::remove_dir_all(&root);
    }
}
