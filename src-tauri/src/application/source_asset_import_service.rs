use crate::application::image_inspection::{generate_thumbnail, inspect_bytes};
use crate::application::media_probe::{CommandMediaProbe, MediaProbe, VideoMetadata};
use crate::application::ports::{
    AssetReadStream, AssetRepository, AssetStore, AssetWriteSession, Clock, ProjectRepository,
    RepositoryError,
};
use crate::domain::{Asset, AssetId};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    error::Error,
    fmt,
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio::io::{AsyncReadExt, AsyncSeekExt};

mod reuse;
mod source_paths;
pub use reuse::{SourceImportItem, SourceImportOutcome};
use source_paths::{open_source_file, scan_images, MAX_SOURCE_FILES};

/// Narrow folder-import facade. Legacy source import retains its own budgets.
pub(crate) fn scan_import_folder(root: &Path) -> Result<Vec<String>, String> {
    let scan = source_paths::scan_images_with_depth(root, 10_000, 4);
    if !scan.failed.is_empty() {
        return Err(
            "LINK_REJECTED_OR_SCAN_LIMIT: 目录含不安全路径、无法读取项或超过扫描限制".into(),
        );
    }
    scan.files
        .iter()
        .map(|p| {
            p.strip_prefix(root)
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .map_err(|_| "PATH_OUTSIDE_ROOT".into())
        })
        .collect()
}

pub(crate) fn open_import_file(root: &Path, relative: &str) -> std::io::Result<std::fs::File> {
    if !crate::application::folder_batch_import_service::safe_relative_path(relative) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "PATH_OUTSIDE_ROOT",
        ));
    }
    let path = root.join(relative);
    source_paths::within_root(root, &path)?;
    open_source_file(&path)
}

pub const MAX_SOURCE_IMAGE_BYTES: u64 = 256 * 1024 * 1024;
pub const MAX_SOURCE_VIDEO_BYTES: u64 = 2 * 1024 * 1024 * 1024;
pub const MAX_SOURCE_AUDIO_BYTES: u64 = 512 * 1024 * 1024;
const SOURCE_MEDIA_CHUNK_BYTES: usize = 1024 * 1024;
pub(crate) const SOURCE_SIGNATURE_BYTES: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceMediaKind {
    Video,
    Audio,
}

impl SourceMediaKind {
    pub(crate) fn max_bytes(self) -> u64 {
        match self {
            Self::Video => MAX_SOURCE_VIDEO_BYTES,
            Self::Audio => MAX_SOURCE_AUDIO_BYTES,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SourceAssetImportError {
    ProjectStorageMissing { project_id: String },
    SourceImageTooLarge { max_bytes: u64, actual_bytes: u64 },
    SourceVideoTooLarge { max_bytes: u64, actual_bytes: u64 },
    SourceAudioTooLarge { max_bytes: u64, actual_bytes: u64 },
    InvalidSourceImage { message: String },
    InvalidSourceVideo { message: String },
    InvalidSourceAudio { message: String },
    UnsupportedSourceMedia { extension: String },
    AssetPersistence { message: String },
}

impl SourceAssetImportError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::ProjectStorageMissing { .. } | Self::AssetPersistence { .. } => {
                "ASSET_PERSISTENCE_ERROR"
            }
            Self::SourceImageTooLarge { .. } => "SOURCE_IMAGE_TOO_LARGE",
            Self::SourceVideoTooLarge { .. } => "SOURCE_VIDEO_TOO_LARGE",
            Self::SourceAudioTooLarge { .. } => "SOURCE_AUDIO_TOO_LARGE",
            Self::InvalidSourceImage { .. } => "INVALID_SOURCE_IMAGE",
            Self::InvalidSourceVideo { .. } => "INVALID_SOURCE_VIDEO",
            Self::InvalidSourceAudio { .. } => "INVALID_SOURCE_AUDIO",
            Self::UnsupportedSourceMedia { .. } => "UNSUPPORTED_SOURCE_MEDIA",
        }
    }
}

impl fmt::Display for SourceAssetImportError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ProjectStorageMissing { project_id } => write!(
                formatter,
                "ASSET_PERSISTENCE_ERROR: project {project_id} has no storage root"
            ),
            Self::SourceImageTooLarge {
                max_bytes,
                actual_bytes,
            } => write!(
                formatter,
                "SOURCE_IMAGE_TOO_LARGE: image is {actual_bytes} bytes; maximum is {max_bytes}"
            ),
            Self::SourceVideoTooLarge {
                max_bytes,
                actual_bytes,
            } => write!(
                formatter,
                "SOURCE_VIDEO_TOO_LARGE: video is {actual_bytes} bytes; maximum is {max_bytes}"
            ),
            Self::SourceAudioTooLarge {
                max_bytes,
                actual_bytes,
            } => write!(
                formatter,
                "SOURCE_AUDIO_TOO_LARGE: audio is {actual_bytes} bytes; maximum is {max_bytes}"
            ),
            Self::InvalidSourceImage { message } => {
                write!(formatter, "INVALID_SOURCE_IMAGE: {message}")
            }
            Self::InvalidSourceVideo { message } => {
                write!(formatter, "INVALID_SOURCE_VIDEO: {message}")
            }
            Self::InvalidSourceAudio { message } => {
                write!(formatter, "INVALID_SOURCE_AUDIO: {message}")
            }
            Self::UnsupportedSourceMedia { extension } => {
                write!(formatter, "UNSUPPORTED_SOURCE_MEDIA: .{extension}")
            }
            Self::AssetPersistence { message } => {
                write!(formatter, "ASSET_PERSISTENCE_ERROR: {message}")
            }
        }
    }
}

impl Error for SourceAssetImportError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceAssetImportFailure {
    pub display_name: String,
    pub error: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SourceAssetImportBatch {
    pub imported: Vec<Asset>,
    pub failed: Vec<SourceAssetImportFailure>,
}

pub struct SourceAssetImportService {
    project_repository: Arc<dyn ProjectRepository>,
    asset_store: Arc<dyn AssetStore>,
    asset_repository: Arc<dyn AssetRepository>,
    clock: Arc<dyn Clock>,
    media_probe: Arc<dyn MediaProbe>,
    content_reuse_gate: tokio::sync::Mutex<()>,
}

impl SourceAssetImportService {
    pub fn new(
        project_repository: Arc<dyn ProjectRepository>,
        asset_store: Arc<dyn AssetStore>,
        asset_repository: Arc<dyn AssetRepository>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            project_repository,
            asset_store,
            asset_repository,
            clock,
            media_probe: Arc::new(CommandMediaProbe::default()),
            content_reuse_gate: tokio::sync::Mutex::new(()),
        }
    }

    pub async fn import_bytes(
        &self,
        project_id: &str,
        original_name: &str,
        bytes: &[u8],
    ) -> Result<Asset, SourceAssetImportError> {
        self.import_bytes_with_id(project_id, original_name, bytes, AssetId::new())
            .await
    }

    pub(crate) async fn import_bytes_with_id(
        &self,
        project_id: &str,
        original_name: &str,
        bytes: &[u8],
        asset_id: AssetId,
    ) -> Result<Asset, SourceAssetImportError> {
        let original_name = safe_file_name(original_name)?;
        let inspected = inspect_import_image(&original_name, bytes)?;
        let project_root = self
            .project_repository
            .get_storage_root(project_id)
            .await
            .map_err(repository_error)?
            .ok_or_else(|| SourceAssetImportError::ProjectStorageMissing {
                project_id: project_id.to_owned(),
            })?;

        let stored = self
            .asset_store
            .write_source_image(&project_root, &asset_id, inspected.extension, bytes)
            .await
            .map_err(|error| SourceAssetImportError::AssetPersistence {
                message: error.to_string(),
            })?;
        let mut stored_paths = vec![stored.path.clone()];
        let thumbnail_path = match generate_thumbnail(bytes) {
            Ok(thumbnail) => match self
                .asset_store
                .write_thumbnail(&project_root, &asset_id, &thumbnail)
                .await
            {
                Ok(stored_thumbnail) => {
                    stored_paths.push(stored_thumbnail.path.clone());
                    Some(stored_thumbnail.path.display().to_string())
                }
                Err(error) => {
                    tracing::warn!(asset_id = %asset_id, error_type = std::any::type_name_of_val(&error), "thumbnail write skipped; full asset remains available");
                    None
                }
            },
            Err(error) => {
                tracing::warn!(asset_id = %asset_id, error_type = std::any::type_name_of_val(&error), "thumbnail generation skipped; full asset remains available");
                None
            }
        };
        let created_at = self.clock.now();
        let mut asset = match Asset::new_source_image(
            asset_id,
            project_id,
            original_name.clone(),
            original_name,
            stored.path.display().to_string(),
            inspected.sha256,
            inspected.mime_type,
            inspected.width,
            inspected.height,
            bytes.len() as u64,
            json!({"source": "native_import"}),
            created_at,
        ) {
            Ok(asset) => asset,
            Err(error) => {
                self.compensate(&stored_paths).await;
                return Err(SourceAssetImportError::InvalidSourceImage {
                    message: error.to_string(),
                });
            }
        };
        asset.thumbnail_path = thumbnail_path;

        if let Err(error) = self.asset_repository.insert_external_source(&asset).await {
            self.compensate(&stored_paths).await;
            return Err(SourceAssetImportError::AssetPersistence {
                message: error.to_string(),
            });
        }

        Ok(asset)
    }

    pub async fn import_image_file(
        &self,
        project_id: &str,
        path: &Path,
    ) -> Result<Asset, SourceAssetImportError> {
        let original_name = path
            .file_name()
            .and_then(|value| value.to_str())
            .ok_or_else(|| SourceAssetImportError::InvalidSourceImage {
                message: "selected file has no usable name".to_owned(),
            })
            .and_then(safe_file_name)?;
        let mut file = open_source_file(path)
            .map(tokio::fs::File::from_std)
            .map_err(|error| SourceAssetImportError::AssetPersistence {
                message: format!("inspect selected image: {error}"),
            })?;
        let file_size = file
            .metadata()
            .await
            .map_err(|e| repository_error(RepositoryError::database(e.to_string())))?
            .len();
        if file_size > MAX_SOURCE_IMAGE_BYTES {
            return Err(SourceAssetImportError::SourceImageTooLarge {
                max_bytes: MAX_SOURCE_IMAGE_BYTES,
                actual_bytes: file_size,
            });
        }
        let mut bytes = Vec::new();
        (&mut file)
            .take(MAX_SOURCE_IMAGE_BYTES + 1)
            .read_to_end(&mut bytes)
            .await
            .map_err(|error| SourceAssetImportError::AssetPersistence {
                message: format!("read selected image: {error}"),
            })?;
        if bytes.len() as u64 != file_size {
            return Err(SourceAssetImportError::InvalidSourceImage {
                message: "source file changed while reading".into(),
            });
        }
        self.import_bytes(project_id, &original_name, &bytes).await
    }

    pub async fn import_files(
        &self,
        project_id: &str,
        paths: &[PathBuf],
    ) -> SourceAssetImportBatch {
        let mut result = SourceAssetImportBatch::default();
        if paths.len() > MAX_SOURCE_FILES {
            result.failed.push(SourceAssetImportFailure {
                display_name: "所选文件".into(),
                error: format!("一次最多导入 {MAX_SOURCE_FILES} 个文件。"),
            });
            return result;
        }
        for (index, path) in paths.iter().enumerate() {
            let display_name = source_display_name(path);
            // Only report the ordinal and media kind: never log absolute source paths.
            let extension = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            let kind = match extension.as_str() {
                "png" | "jpg" | "jpeg" | "webp" => "image",
                "mp4" | "webm" | "mov" | "mkv" => "video",
                "wav" | "flac" | "mp3" | "ogg" | "opus" | "m4a" => "audio",
                _ => "unsupported",
            };
            tracing::info!(
                ordinal = index + 1,
                total = paths.len(),
                kind,
                "source import: file started"
            );
            match self.import_file(project_id, path).await {
                Ok(asset) => {
                    tracing::info!(ordinal = index + 1, kind, "source import: file published");
                    result.imported.push(asset);
                }
                Err(error) => {
                    tracing::warn!(
                        ordinal = index + 1,
                        kind,
                        error_code = error.code(),
                        "source import: file failed"
                    );
                    result.failed.push(SourceAssetImportFailure {
                        display_name,
                        error: public_import_error(&error),
                    });
                }
            }
        }
        tracing::info!(
            imported = result.imported.len(),
            failed = result.failed.len(),
            "source import: batch completed"
        );
        result
    }

    /// Pure, bounded folder import. Never calls the H3 Local Import batch commit.
    pub async fn import_directory(&self, project_id: &str, root: &Path) -> SourceAssetImportBatch {
        let scanned = scan_images(root, MAX_SOURCE_FILES);
        let mut result = SourceAssetImportBatch {
            imported: Vec::new(),
            failed: scanned.failed,
        };
        for path in scanned.files {
            // Recheck scope and all components after scanning, before opening.
            if source_paths::within_root(root, &path).is_err() {
                result.failed.push(SourceAssetImportFailure {
                    display_name: source_display_name(&path),
                    error: "目录边界或文件已变化，请重新选择。".into(),
                });
                continue;
            }
            match self.import_image_file(project_id, &path).await {
                Ok(asset) => result.imported.push(asset),
                Err(error) => result.failed.push(SourceAssetImportFailure {
                    display_name: source_display_name(&path),
                    error: public_import_error(&error),
                }),
            }
        }
        result
    }

    async fn import_file(
        &self,
        project_id: &str,
        path: &Path,
    ) -> Result<Asset, SourceAssetImportError> {
        let extension = path
            .extension()
            .and_then(|value| value.to_str())
            .map(|value| value.to_ascii_lowercase())
            .unwrap_or_default();
        match extension.as_str() {
            "png" | "jpg" | "jpeg" | "webp" => self.import_image_file(project_id, path).await,
            "mp4" | "webm" | "mov" | "mkv" => self.import_video_file(project_id, path).await,
            "wav" | "flac" | "mp3" | "ogg" | "opus" | "m4a" => {
                self.import_audio_file(project_id, path).await
            }
            _ => Err(SourceAssetImportError::UnsupportedSourceMedia { extension }),
        }
    }

    pub async fn import_video_file(
        &self,
        project_id: &str,
        path: &Path,
    ) -> Result<Asset, SourceAssetImportError> {
        let file = open_media_source(path)?;
        self.import_media_file(
            project_id,
            path,
            SourceMediaKind::Video,
            file,
            None,
            AssetId::new(),
        )
        .await
    }

    pub async fn import_audio_file(
        &self,
        project_id: &str,
        path: &Path,
    ) -> Result<Asset, SourceAssetImportError> {
        let file = open_media_source(path)?;
        self.import_media_file(
            project_id,
            path,
            SourceMediaKind::Audio,
            file,
            None,
            AssetId::new(),
        )
        .await
    }

    #[cfg(test)]
    pub(crate) async fn import_verified_folder_media(
        &self,
        project_id: &str,
        root: &Path,
        relative: &str,
        kind: SourceMediaKind,
        expected_digest: &str,
    ) -> Result<Asset, SourceAssetImportError> {
        self.import_verified_folder_media_with_id(
            project_id,
            root,
            relative,
            kind,
            expected_digest,
            AssetId::new(),
        )
        .await
    }

    pub(crate) async fn import_verified_folder_media_with_id(
        &self,
        project_id: &str,
        root: &Path,
        relative: &str,
        kind: SourceMediaKind,
        expected_digest: &str,
        asset_id: AssetId,
    ) -> Result<Asset, SourceAssetImportError> {
        let file = open_import_file(root, relative).map_err(|error| {
            invalid_source_error(kind, format!("selected media cannot be opened: {error}"))
        })?;
        self.import_media_file(
            project_id,
            &root.join(relative),
            kind,
            file,
            Some(expected_digest),
            asset_id,
        )
        .await
    }

    pub(crate) async fn check_folder_media_metadata(
        &self,
        root: &Path,
        relative: &str,
        kind: SourceMediaKind,
    ) -> Result<(), SourceAssetImportError> {
        open_import_file(root, relative)
            .map_err(|error| invalid_source_error(kind, error.to_string()))?;
        self.required_media_metadata(&root.join(relative), kind)
            .await
            .map(|_| ())
    }

    async fn required_media_metadata(
        &self,
        path: &Path,
        kind: SourceMediaKind,
    ) -> Result<VideoMetadata, SourceAssetImportError> {
        let metadata = match kind {
            SourceMediaKind::Video => self.media_probe.probe_video(path).await,
            SourceMediaKind::Audio => VideoMetadata {
                duration_ms: self.media_probe.probe_audio(path).await.duration_ms,
                ..VideoMetadata::default()
            },
        };
        if metadata.duration_ms.unwrap_or(0) == 0
            || (kind == SourceMediaKind::Video
                && (metadata.width.unwrap_or(0) == 0 || metadata.height.unwrap_or(0) == 0))
        {
            return Err(invalid_source_error(
                kind,
                "media duration or video dimensions could not be read; ffprobe is required",
            ));
        }
        Ok(metadata)
    }

    async fn import_media_file(
        &self,
        project_id: &str,
        path: &Path,
        kind: SourceMediaKind,
        file: std::fs::File,
        expected_digest: Option<&str>,
        asset_id: AssetId,
    ) -> Result<Asset, SourceAssetImportError> {
        let original_name = path
            .file_name()
            .and_then(|value| value.to_str())
            .ok_or_else(|| invalid_source_error(kind, "selected file has no usable name"))
            .and_then(|value| safe_file_name_for_kind(value, kind))?;
        let extension = path
            .extension()
            .and_then(|value| value.to_str())
            .map(|value| value.to_ascii_lowercase())
            .ok_or_else(|| invalid_source_error(kind, "file extension is required"))?;
        let max_bytes = kind.max_bytes();
        let file_size = file
            .metadata()
            .map_err(|error| SourceAssetImportError::AssetPersistence {
                message: format!("inspect {}: {error}", path.display()),
            })?
            .len();
        validate_source_size(kind, max_bytes, file_size)?;

        let mut file = tokio::fs::File::from_std(file);
        let mut prefix = [0; SOURCE_SIGNATURE_BYTES];
        let len = file_size.min(SOURCE_SIGNATURE_BYTES as u64) as usize;
        file.read_exact(&mut prefix[..len]).await.map_err(|error| {
            invalid_source_error(kind, format!("could not inspect file signature: {error}"))
        })?;
        let (storage_extension, mime_type) =
            validate_source_signature(kind, &extension, &prefix[..len])?;
        file.rewind().await.map_err(|error| {
            invalid_source_error(kind, format!("could not rewind media: {error}"))
        })?;
        let project_root = self
            .project_repository
            .get_storage_root(project_id)
            .await
            .map_err(repository_error)?
            .ok_or_else(|| SourceAssetImportError::ProjectStorageMissing {
                project_id: project_id.to_owned(),
            })?;
        let mut writer = match kind {
            SourceMediaKind::Video => {
                self.asset_store
                    .begin_source_video_write(&project_root, &asset_id, storage_extension)
                    .await
            }
            SourceMediaKind::Audio => {
                self.asset_store
                    .begin_source_audio_write(&project_root, &asset_id, storage_extension)
                    .await
            }
        }
        .map_err(|error| SourceAssetImportError::AssetPersistence {
            message: error.to_string(),
        })?;

        tracing::info!(?kind, "source import: stream started");
        let mut source = FileSourceReadStream { file };
        let stream = stream_source_chunks(&mut source, writer.as_mut(), max_bytes, kind).await;
        let streamed = match stream {
            Ok(streamed) => streamed,
            Err(error) => {
                let _ = writer.abort().await;
                return Err(error);
            }
        };
        if streamed.file_size != file_size
            || expected_digest.is_some_and(|digest| streamed.sha256 != digest)
            || validate_source_signature(kind, &extension, &streamed.signature).is_err()
        {
            let _ = writer.abort().await;
            return Err(invalid_source_error(
                kind,
                "source file changed while streaming",
            ));
        }
        tracing::info!(
            ?kind,
            bytes = streamed.file_size,
            "source import: stream complete, publish started"
        );
        let stored = match writer.commit().await {
            Ok(stored) => stored,
            Err(error) => {
                return Err(SourceAssetImportError::AssetPersistence {
                    message: error.to_string(),
                })
            }
        };
        tracing::info!(
            ?kind,
            "source import: media file published, probing started"
        );
        let mut stored_paths = vec![stored.path.clone()];
        let VideoMetadata {
            width,
            height,
            duration_ms,
        } = match self.required_media_metadata(&stored.path, kind).await {
            Ok(metadata) => metadata,
            Err(error) => {
                self.compensate(&stored_paths).await;
                return Err(error);
            }
        };
        let thumbnail_path = if kind == SourceMediaKind::Video {
            if let Some(poster) = self.media_probe.generate_video_poster(&stored.path).await {
                match self
                    .asset_store
                    .write_video_poster(&project_root, &asset_id, &poster)
                    .await
                {
                    Ok(stored_poster) => {
                        stored_paths.push(stored_poster.path.clone());
                        Some(stored_poster.path.display().to_string())
                    }
                    Err(error) => {
                        tracing::warn!(asset_id = %asset_id, error_type = std::any::type_name_of_val(&error), "source video poster write skipped");
                        None
                    }
                }
            } else {
                None
            }
        } else {
            None
        };
        tracing::info!(?kind, "source import: media validation complete");
        let metadata = json!({
            "source": "native_import",
            "mediaKind": match kind {
                SourceMediaKind::Video => "video",
                SourceMediaKind::Audio => "audio",
            },
        });
        let asset = match kind {
            SourceMediaKind::Video => Asset::new_source_video(
                asset_id,
                project_id,
                original_name.clone(),
                original_name,
                stored.path.display().to_string(),
                streamed.sha256,
                mime_type,
                width,
                height,
                duration_ms,
                streamed.file_size,
                metadata,
                self.clock.now(),
            ),
            SourceMediaKind::Audio => Asset::new_source_audio(
                asset_id,
                project_id,
                original_name.clone(),
                original_name,
                stored.path.display().to_string(),
                streamed.sha256,
                mime_type,
                duration_ms,
                streamed.file_size,
                metadata,
                self.clock.now(),
            ),
        };
        let mut asset = match asset {
            Ok(asset) => asset,
            Err(error) => {
                self.compensate(&stored_paths).await;
                return Err(invalid_source_error(kind, error.to_string()));
            }
        };
        asset.thumbnail_path = thumbnail_path;
        tracing::info!(?kind, "source import: database publish started");
        if let Err(error) = self.asset_repository.insert_external_source(&asset).await {
            self.compensate(&stored_paths).await;
            return Err(SourceAssetImportError::AssetPersistence {
                message: error.to_string(),
            });
        }
        tracing::info!(?kind, "source import: database publish complete");
        Ok(asset)
    }

    async fn compensate(&self, paths: &[std::path::PathBuf]) {
        for path in paths {
            if let Err(error) = self.asset_store.delete(path).await {
                tracing::error!(
                    error_type = std::any::type_name_of_val(&error),
                    "source asset compensation delete failed"
                );
            }
        }
    }
}

fn safe_file_name(value: &str) -> Result<String, SourceAssetImportError> {
    let candidate = std::path::Path::new(value)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
        .trim();
    if candidate.is_empty() || candidate == "." || candidate == ".." {
        return Err(SourceAssetImportError::InvalidSourceImage {
            message: "original file name is required".to_owned(),
        });
    }
    Ok(candidate.to_owned())
}

fn source_display_name(path: &Path) -> String {
    path.file_name()
        .and_then(|value| value.to_str())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("所选文件")
        .to_owned()
}

fn public_import_error(error: &SourceAssetImportError) -> String {
    match error {
        SourceAssetImportError::ProjectStorageMissing { .. }
        | SourceAssetImportError::AssetPersistence { .. } => {
            "无法读取或保存素材，请检查文件是否可访问。".to_owned()
        }
        SourceAssetImportError::SourceImageTooLarge { max_bytes, .. } => {
            format!("图片超过大小限制（最大 {} MB）。", max_bytes / 1024 / 1024)
        }
        SourceAssetImportError::SourceVideoTooLarge { max_bytes, .. } => {
            format!("视频超过大小限制（最大 {} MB）。", max_bytes / 1024 / 1024)
        }
        SourceAssetImportError::SourceAudioTooLarge { max_bytes, .. } => {
            format!("音频超过大小限制（最大 {} MB）。", max_bytes / 1024 / 1024)
        }
        SourceAssetImportError::InvalidSourceImage { .. }
        | SourceAssetImportError::InvalidSourceVideo { .. }
        | SourceAssetImportError::InvalidSourceAudio { .. } => {
            "文件内容与扩展名不匹配，或文件已损坏。".to_owned()
        }
        SourceAssetImportError::UnsupportedSourceMedia { .. } => "暂不支持该素材格式。".to_owned(),
    }
}

fn safe_file_name_for_kind(
    value: &str,
    kind: SourceMediaKind,
) -> Result<String, SourceAssetImportError> {
    safe_file_name(value).map_err(|error| match error {
        SourceAssetImportError::InvalidSourceImage { message } => {
            invalid_source_error(kind, message)
        }
        other => other,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct StreamedSourceFile {
    sha256: String,
    file_size: u64,
    signature: Vec<u8>,
}

fn open_media_source(path: &Path) -> Result<std::fs::File, SourceAssetImportError> {
    open_source_file(path).map_err(|error| SourceAssetImportError::AssetPersistence {
        message: format!("open {}: {error}", path.display()),
    })
}

async fn stream_source_chunks(
    source: &mut dyn AssetReadStream,
    writer: &mut dyn AssetWriteSession,
    max_bytes: u64,
    kind: SourceMediaKind,
) -> Result<StreamedSourceFile, SourceAssetImportError> {
    let mut hasher = Sha256::new();
    let mut signature = Vec::with_capacity(SOURCE_SIGNATURE_BYTES);
    let mut file_size = 0u64;
    loop {
        let Some(chunk) = source.next_chunk().await.map_err(|error| {
            SourceAssetImportError::AssetPersistence {
                message: format!("read source media: {error}"),
            }
        })?
        else {
            break;
        };
        file_size = file_size.saturating_add(chunk.len() as u64);
        validate_source_size(kind, max_bytes, file_size)?;
        if signature.len() < SOURCE_SIGNATURE_BYTES {
            signature.extend_from_slice(
                &chunk[..chunk.len().min(SOURCE_SIGNATURE_BYTES - signature.len())],
            );
        }
        hasher.update(&chunk);
        writer.write_chunk(&chunk).await.map_err(|error| {
            SourceAssetImportError::AssetPersistence {
                message: error.to_string(),
            }
        })?;
    }
    if file_size == 0 || !signature_matches(kind, &signature) {
        return Err(invalid_source_error(
            kind,
            "file is empty or has an invalid media signature",
        ));
    }
    Ok(StreamedSourceFile {
        sha256: format!("{:x}", hasher.finalize()),
        file_size,
        signature,
    })
}

struct FileSourceReadStream {
    file: tokio::fs::File,
}

#[async_trait::async_trait]
impl AssetReadStream for FileSourceReadStream {
    async fn next_chunk(
        &mut self,
    ) -> Result<Option<Vec<u8>>, crate::application::ports::AssetStoreError> {
        let mut chunk = vec![0; SOURCE_MEDIA_CHUNK_BYTES];
        let read =
            self.file.read(&mut chunk).await.map_err(|error| {
                crate::application::ports::AssetStoreError::Read(error.to_string())
            })?;
        if read == 0 {
            return Ok(None);
        }
        chunk.truncate(read);
        Ok(Some(chunk))
    }
}

fn validate_source_size(
    kind: SourceMediaKind,
    max_bytes: u64,
    actual_bytes: u64,
) -> Result<(), SourceAssetImportError> {
    if actual_bytes <= max_bytes {
        return Ok(());
    }
    Err(match kind {
        SourceMediaKind::Video => SourceAssetImportError::SourceVideoTooLarge {
            max_bytes,
            actual_bytes,
        },
        SourceMediaKind::Audio => SourceAssetImportError::SourceAudioTooLarge {
            max_bytes,
            actual_bytes,
        },
    })
}

pub(crate) fn validate_source_signature(
    kind: SourceMediaKind,
    extension: &str,
    prefix: &[u8],
) -> Result<(&'static str, &'static str), SourceAssetImportError> {
    let result = match kind {
        SourceMediaKind::Video => match extension {
            "mp4" if is_ftyp(prefix) => Some(("mp4", "video/mp4")),
            "webm" if is_ebml(prefix) => Some(("webm", "video/webm")),
            "mov" if is_ftyp(prefix) => Some(("mov", "video/quicktime")),
            "mkv" if is_ebml(prefix) => Some(("mkv", "video/x-matroska")),
            _ => None,
        },
        SourceMediaKind::Audio => match extension {
            "wav" if is_wav(prefix) => Some(("wav", "audio/wav")),
            "flac" if prefix.starts_with(b"fLaC") => Some(("flac", "audio/flac")),
            "mp3" if is_mp3(prefix) => Some(("mp3", "audio/mpeg")),
            "ogg" if is_ogg(prefix) => Some(("ogg", "audio/ogg")),
            "opus" if is_ogg(prefix) => Some(("opus", "audio/opus")),
            "m4a" if is_ftyp(prefix) => Some(("m4a", "audio/mp4")),
            _ => None,
        },
    };
    result.ok_or_else(|| {
        invalid_source_error(
            kind,
            format!("unsupported extension or media signature: .{extension}"),
        )
    })
}

fn signature_matches(kind: SourceMediaKind, bytes: &[u8]) -> bool {
    match kind {
        SourceMediaKind::Video => is_ftyp(bytes) || is_ebml(bytes),
        SourceMediaKind::Audio => {
            is_wav(bytes)
                || bytes.starts_with(b"fLaC")
                || is_mp3(bytes)
                || is_ogg(bytes)
                || is_ftyp(bytes)
        }
    }
}

fn is_ftyp(bytes: &[u8]) -> bool {
    bytes.get(4..8) == Some(b"ftyp")
}

fn is_ebml(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0x1a, 0x45, 0xdf, 0xa3])
}

fn is_wav(bytes: &[u8]) -> bool {
    bytes.get(0..4) == Some(b"RIFF") && bytes.get(8..12) == Some(b"WAVE")
}

fn is_mp3(bytes: &[u8]) -> bool {
    bytes.starts_with(b"ID3") || (bytes.len() >= 2 && bytes[0] == 0xff && (bytes[1] & 0xe0) == 0xe0)
}

fn is_ogg(bytes: &[u8]) -> bool {
    bytes.starts_with(b"OggS")
}

fn invalid_source_error(
    kind: SourceMediaKind,
    message: impl Into<String>,
) -> SourceAssetImportError {
    let message = message.into();
    match kind {
        SourceMediaKind::Video => SourceAssetImportError::InvalidSourceVideo { message },
        SourceMediaKind::Audio => SourceAssetImportError::InvalidSourceAudio { message },
    }
}

fn repository_error(error: RepositoryError) -> SourceAssetImportError {
    SourceAssetImportError::AssetPersistence {
        message: error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        stream_source_chunks, validate_source_signature, validate_source_size,
        SourceAssetImportError, SourceAssetImportService, SourceMediaKind, MAX_SOURCE_AUDIO_BYTES,
        MAX_SOURCE_IMAGE_BYTES, MAX_SOURCE_VIDEO_BYTES,
    };
    use crate::application::ports::{
        AssetReadStream, AssetRepository, AssetStoreError, AssetWriteSession, Clock, ProjectRecord,
        ProjectRepository, RepositoryError, StoredAssetFile,
    };
    use crate::domain::{Asset, AssetId, TaskId};
    use crate::infrastructure::filesystem::FileSystemAssetStore;
    use async_trait::async_trait;
    use chrono::{DateTime, Utc};
    use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
    use std::io::Cursor;
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};
    use tempfile::tempdir;

    #[derive(Clone)]
    struct FakeProjectRepository {
        root: PathBuf,
    }

    #[async_trait]
    impl ProjectRepository for FakeProjectRepository {
        async fn list(&self) -> Result<Vec<ProjectRecord>, RepositoryError> {
            Ok(Vec::new())
        }

        async fn find_by_id(
            &self,
            project_id: &str,
        ) -> Result<Option<ProjectRecord>, RepositoryError> {
            Ok(Some(ProjectRecord {
                id: project_id.to_owned(),
                name: "Test Project".to_owned(),
                description: None,
                root_path: self.root.clone(),
                created_at: Utc::now(),
                updated_at: Utc::now(),
            }))
        }

        async fn insert(&self, _project: &ProjectRecord) -> Result<(), RepositoryError> {
            Ok(())
        }

        async fn update_metadata(
            &self,
            project_id: &str,
            name: &str,
            description: Option<&str>,
            updated_at: DateTime<Utc>,
        ) -> Result<Option<ProjectRecord>, RepositoryError> {
            Ok(Some(ProjectRecord {
                id: project_id.to_owned(),
                name: name.to_owned(),
                description: description.map(str::to_owned),
                root_path: self.root.clone(),
                created_at: updated_at,
                updated_at,
            }))
        }

        async fn get_storage_root(
            &self,
            _project_id: &str,
        ) -> Result<Option<PathBuf>, RepositoryError> {
            Ok(Some(self.root.clone()))
        }

        async fn ensure_default_project(
            &self,
            project_id: &str,
            name: &str,
            root_path: &PathBuf,
            created_at: DateTime<Utc>,
        ) -> Result<ProjectRecord, RepositoryError> {
            Ok(ProjectRecord {
                id: project_id.to_owned(),
                name: name.to_owned(),
                description: None,
                root_path: root_path.clone(),
                created_at,
                updated_at: created_at,
            })
        }
    }

    #[derive(Clone, Default)]
    struct FakeAssetRepository {
        assets: Arc<Mutex<Vec<Asset>>>,
        fail: bool,
    }

    #[async_trait]
    impl AssetRepository for FakeAssetRepository {
        async fn insert_external_source(&self, asset: &Asset) -> Result<(), RepositoryError> {
            self.insert_many(std::slice::from_ref(asset)).await
        }

        async fn insert_many(&self, assets: &[Asset]) -> Result<(), RepositoryError> {
            if self.fail {
                return Err(RepositoryError::database(
                    "forced source asset database failure",
                ));
            }
            self.assets.lock().unwrap().extend_from_slice(assets);
            Ok(())
        }
        async fn find_by_id(&self, id: &AssetId) -> Result<Option<Asset>, RepositoryError> {
            Ok(self
                .assets
                .lock()
                .unwrap()
                .iter()
                .find(|asset| asset.id == *id)
                .cloned())
        }
        async fn list_by_source_task(&self, id: &TaskId) -> Result<Vec<Asset>, RepositoryError> {
            Ok(self
                .assets
                .lock()
                .unwrap()
                .iter()
                .filter(|asset| asset.source_task_id.as_ref() == Some(id))
                .cloned()
                .collect())
        }
        async fn list_recent(
            &self,
            _project_id: &str,
            _limit: u32,
        ) -> Result<Vec<Asset>, RepositoryError> {
            Ok(self.assets.lock().unwrap().clone())
        }
    }

    #[derive(Clone)]
    struct FixedClock;
    impl Clock for FixedClock {
        fn now(&self) -> DateTime<Utc> {
            Utc::now()
        }
    }

    fn png() -> Vec<u8> {
        let image = RgbImage::from_pixel(2, 3, Rgb([10, 20, 30]));
        let mut bytes = Cursor::new(Vec::new());
        DynamicImage::ImageRgb8(image)
            .write_to(&mut bytes, ImageFormat::Png)
            .unwrap();
        bytes.into_inner()
    }

    fn mp4_prefix() -> Vec<u8> {
        vec![0, 0, 0, 24, b'f', b't', b'y', b'p', b'm', b'p', b'4', b'2']
    }

    fn wav_prefix() -> Vec<u8> {
        let mut bytes = vec![0; 44];
        bytes[0..4].copy_from_slice(b"RIFF");
        bytes[8..12].copy_from_slice(b"WAVE");
        bytes
    }

    fn service(root: &Path, repository: FakeAssetRepository) -> SourceAssetImportService {
        let mut service = SourceAssetImportService::new(
            Arc::new(FakeProjectRepository {
                root: root.to_path_buf(),
            }),
            Arc::new(FileSystemAssetStore::new()),
            Arc::new(repository),
            Arc::new(FixedClock),
        );
        // Explicit metadata fixture: tests here cover managed writes/compensation,
        // not successful real ffprobe decoding of a header-only MP4 fixture.
        service.media_probe = Arc::new(FixtureProbe);
        service
    }

    struct FixtureProbe;
    #[async_trait]
    impl crate::application::media_probe::MediaProbe for FixtureProbe {
        async fn probe_video(&self, _: &Path) -> crate::application::media_probe::VideoMetadata {
            crate::application::media_probe::VideoMetadata {
                width: Some(64),
                height: Some(64),
                duration_ms: Some(2000),
            }
        }
        async fn generate_video_poster(&self, _: &Path) -> Option<Vec<u8>> {
            None
        }
        async fn probe_audio(&self, _: &Path) -> crate::application::media_probe::AudioMetadata {
            crate::application::media_probe::AudioMetadata {
                duration_ms: Some(2000),
            }
        }
    }

    #[tokio::test]
    async fn pure_folder_import_preserves_partial_failures_and_creates_only_assets() {
        let root = tempdir().unwrap();
        let input = root.path().join("input");
        std::fs::create_dir_all(input.join("nested")).unwrap();
        std::fs::write(input.join("a.png"), png()).unwrap();
        std::fs::write(input.join("nested/b.png"), png()).unwrap();
        std::fs::write(input.join("nested/broken.png"), b"bad").unwrap();
        std::fs::write(input.join("video.mp4"), mp4_prefix()).unwrap();
        let repository = FakeAssetRepository::default();
        let batch = service(root.path(), repository.clone())
            .import_directory("project-1", &input)
            .await;
        assert_eq!(batch.imported.len(), 2);
        assert_eq!(batch.failed.len(), 1);
        assert!(batch
            .imported
            .iter()
            .all(|a| a.source_task_id.is_none() && a.category == "source_image"));
        assert_eq!(repository.assets.lock().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn rejects_disguised_image_and_truncated_pixel_data_before_writes() {
        let root = tempdir().unwrap();
        let repository = FakeAssetRepository::default();
        let importer = service(root.path(), repository.clone());
        assert!(importer
            .import_bytes("project-1", "wrong.jpg", &png())
            .await
            .is_err());
        let mut truncated = png();
        truncated.truncate(40);
        assert!(importer
            .import_bytes("project-1", "broken.png", &truncated)
            .await
            .is_err());
        assert!(repository.assets.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn rejects_missing_video_audio_metadata_and_compensates_managed_files() {
        struct MissingProbe;
        #[async_trait]
        impl crate::application::media_probe::MediaProbe for MissingProbe {
            async fn probe_video(
                &self,
                _: &Path,
            ) -> crate::application::media_probe::VideoMetadata {
                Default::default()
            }
            async fn generate_video_poster(&self, _: &Path) -> Option<Vec<u8>> {
                None
            }
        }
        let root = tempdir().unwrap();
        let repository = FakeAssetRepository::default();
        let mut importer = service(root.path(), repository.clone());
        importer.media_probe = Arc::new(MissingProbe);
        for (name, bytes) in [("missing.mp4", mp4_prefix()), ("missing.wav", wav_prefix())] {
            let path = root.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            assert!(importer.import_file("project-1", &path).await.is_err());
        }
        assert!(repository.assets.lock().unwrap().is_empty());
        for path in ["assets/source/video", "assets/source/audio"] {
            assert_eq!(
                std::fs::read_dir(root.path().join(path)).unwrap().count(),
                0
            );
        }
    }

    #[tokio::test]
    async fn imports_source_image_without_persisting_source_task_or_absolute_input_path() {
        let root = tempdir().unwrap();
        let repository = FakeAssetRepository::default();
        #[cfg(windows)]
        let input_name = r"C:\Users\me\photo.png";
        #[cfg(not(windows))]
        let input_name = "/Users/me/photo.png";
        let asset = service(root.path(), repository.clone())
            .import_bytes("project-1", input_name, &png())
            .await
            .unwrap();

        assert_eq!(asset.category, "source_image");
        assert!(asset.source_task_id.is_none());
        assert!(
            asset.storage_path.contains("assets/source/image")
                || asset.storage_path.contains("assets\\source\\image")
        );
        assert_eq!(asset.original_name, "photo.png");
        assert_eq!(repository.assets.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn rejects_invalid_image_and_oversized_input() {
        let root = tempdir().unwrap();
        let repository = FakeAssetRepository::default();
        let invalid = service(root.path(), repository.clone())
            .import_bytes("project-1", "bad.png", b"not-image")
            .await
            .unwrap_err();
        assert!(matches!(
            invalid,
            SourceAssetImportError::InvalidSourceImage { .. }
        ));

        let oversized = service(root.path(), repository)
            .import_bytes(
                "project-1",
                "big.png",
                &vec![0; (MAX_SOURCE_IMAGE_BYTES + 1) as usize],
            )
            .await
            .unwrap_err();
        assert!(matches!(
            oversized,
            SourceAssetImportError::SourceImageTooLarge { .. }
        ));
    }

    #[tokio::test]
    async fn imports_jpeg_and_webp_from_actual_bytes() {
        let root = tempdir().unwrap();
        for (extension, format) in [("jpg", ImageFormat::Jpeg), ("webp", ImageFormat::WebP)] {
            let image = RgbImage::from_pixel(2, 2, Rgb([30, 40, 50]));
            let mut bytes = Cursor::new(Vec::new());
            DynamicImage::ImageRgb8(image)
                .write_to(&mut bytes, format)
                .unwrap();
            let asset = service(root.path(), FakeAssetRepository::default())
                .import_bytes(
                    "project-1",
                    &format!("reference.{extension}"),
                    &bytes.into_inner(),
                )
                .await
                .unwrap();
            assert_eq!(
                asset.mime_type,
                if extension == "jpg" {
                    "image/jpeg"
                } else {
                    "image/webp"
                }
            );
            assert!(asset.storage_path.ends_with(&format!(".{extension}")));
        }
    }

    #[tokio::test]
    async fn imports_source_image_file_into_project_store_without_external_path_dependency() {
        let project_root = tempdir().unwrap();
        let fixture_root = tempdir().unwrap();
        let image_path = fixture_root.path().join("reference.png");
        std::fs::write(&image_path, png()).unwrap();

        let asset = service(project_root.path(), FakeAssetRepository::default())
            .import_image_file("project-1", &image_path)
            .await
            .unwrap();
        assert_eq!(asset.category, "source_image");
        assert_eq!(asset.width, 2);
        assert_eq!(asset.height, 3);
        assert!(asset.thumbnail_path.is_some());
        assert!(Path::new(&asset.storage_path).is_file());
        assert!(!asset
            .storage_path
            .contains(image_path.to_string_lossy().as_ref()));

        std::fs::remove_file(image_path).unwrap();
        assert!(Path::new(&asset.storage_path).is_file());
        assert!(asset
            .thumbnail_path
            .as_deref()
            .map(Path::new)
            .is_some_and(Path::is_file));
    }

    #[tokio::test]
    async fn imports_selected_source_files_serially_and_keeps_partial_failures() {
        let project_root = tempdir().unwrap();
        let fixture_root = tempdir().unwrap();
        let image_path = fixture_root.path().join("image.png");
        let invalid_video_path = fixture_root.path().join("broken.mp4");
        let audio_path = fixture_root.path().join("audio.wav");
        std::fs::write(&image_path, png()).unwrap();
        std::fs::write(&invalid_video_path, b"not-a-video").unwrap();
        std::fs::write(&audio_path, wav_prefix()).unwrap();

        let repository = FakeAssetRepository::default();
        let result = service(project_root.path(), repository.clone())
            .import_files(
                "project-1",
                &[
                    image_path.clone(),
                    invalid_video_path.clone(),
                    audio_path.clone(),
                ],
            )
            .await;

        assert_eq!(result.imported.len(), 2);
        assert_eq!(result.failed.len(), 1);
        assert_eq!(result.failed[0].display_name, "broken.mp4");
        assert!(result.failed[0].error.contains("文件内容"));
        assert!(!result.failed[0]
            .error
            .contains(fixture_root.path().to_string_lossy().as_ref()));
        assert_eq!(repository.assets.lock().unwrap().len(), 2);
        assert_eq!(result.imported[0].category, "source_image");
        assert_eq!(result.imported[1].category, "source_audio");
    }

    #[tokio::test]
    async fn four_selected_image_image_audio_video_files_return_complete_atomic_receipt() {
        let project_root = tempdir().unwrap();
        let fixture_root = tempdir().unwrap();
        let names_and_bytes = [
            ("first.png", png()),
            ("second.png", png()),
            ("sound.wav", wav_prefix()),
            ("clip.mp4", mp4_prefix()),
        ];
        let paths = names_and_bytes
            .iter()
            .map(|(name, bytes)| {
                let path = fixture_root.path().join(name);
                std::fs::write(&path, bytes).unwrap();
                path
            })
            .collect::<Vec<_>>();
        let repository = FakeAssetRepository::default();
        let receipt = tokio::time::timeout(
            std::time::Duration::from_secs(15),
            service(project_root.path(), repository.clone()).import_files("project-1", &paths),
        )
        .await
        .expect("four-file Native-shaped batch must return its receipt");
        assert_eq!(receipt.failed.len(), 0, "{:?}", receipt.failed);
        assert_eq!(receipt.imported.len(), 4);
        assert_eq!(
            receipt
                .imported
                .iter()
                .map(|asset| asset.category.as_str())
                .collect::<Vec<_>>(),
            [
                "source_image",
                "source_image",
                "source_audio",
                "source_video"
            ]
        );
        assert_eq!(repository.assets.lock().unwrap().len(), 4);
        for (asset, path) in receipt.imported.iter().zip(paths.iter()) {
            assert!(Path::new(&asset.storage_path).is_file());
            assert_eq!(
                std::fs::read(&asset.storage_path).unwrap(),
                std::fs::read(path).unwrap()
            );
            assert!(asset.source_task_id.is_none());
        }
    }

    #[tokio::test]
    async fn database_failure_removes_only_new_source_file() {
        let root = tempdir().unwrap();
        let repository = FakeAssetRepository {
            assets: Arc::new(Mutex::new(Vec::new())),
            fail: true,
        };
        let error = service(root.path(), repository)
            .import_bytes("project-1", "reference.png", &png())
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            SourceAssetImportError::AssetPersistence { .. }
        ));
        let directory = root.path().join("assets/source/image");
        assert!(directory.is_dir());
        assert_eq!(std::fs::read_dir(directory).unwrap().count(), 0);
    }

    #[tokio::test]
    async fn folder_media_with_a_different_digest_is_never_published() {
        let root = tempdir().unwrap();
        let repository = FakeAssetRepository::default();
        let importer = service(root.path(), repository.clone());
        std::fs::write(root.path().join("reference.wav"), wav_prefix()).unwrap();

        assert!(matches!(
            importer
                .import_verified_folder_media(
                    "project-1",
                    root.path(),
                    "reference.wav",
                    SourceMediaKind::Audio,
                    &"0".repeat(64),
                )
                .await,
            Err(SourceAssetImportError::InvalidSourceAudio { .. })
        ));
        assert!(repository.assets.lock().unwrap().is_empty());
        let directory = root.path().join("assets/source/audio");
        assert!(!directory.exists() || std::fs::read_dir(directory).unwrap().count() == 0);
    }

    #[tokio::test]
    async fn imports_source_video_and_audio_without_source_task_or_absolute_input_path() {
        let root = tempdir().unwrap();
        let repository = FakeAssetRepository::default();
        let video_path = root.path().join("reference.mp4");
        std::fs::write(&video_path, mp4_prefix()).unwrap();
        let audio_path = root.path().join("reference.wav");
        std::fs::write(&audio_path, wav_prefix()).unwrap();

        let importer = service(root.path(), repository.clone());
        let video = importer
            .import_video_file("project-1", &video_path)
            .await
            .unwrap();
        let audio = importer
            .import_audio_file("project-1", &audio_path)
            .await
            .unwrap();

        assert_eq!(video.category, "source_video");
        assert_eq!(video.asset_type.as_str(), "video");
        assert!(video.source_task_id.is_none());
        assert!(
            video.storage_path.contains("assets/source/video")
                || video.storage_path.contains("assets\\source\\video")
        );
        assert_eq!(audio.category, "source_audio");
        assert_eq!(audio.asset_type.as_str(), "audio");
        assert!(audio.source_task_id.is_none());
        assert!(
            audio.storage_path.contains("assets/source/audio")
                || audio.storage_path.contains("assets\\source\\audio")
        );
        assert!(!video
            .storage_path
            .contains(video_path.to_string_lossy().as_ref()));
        assert!(!audio
            .storage_path
            .contains(audio_path.to_string_lossy().as_ref()));
        assert_eq!(repository.assets.lock().unwrap().len(), 2);
    }

    #[test]
    fn accepts_all_declared_source_media_signatures_and_rejects_cross_kind_files() {
        for (extension, prefix) in [
            ("mp4", mp4_prefix()),
            ("webm", vec![0x1a, 0x45, 0xdf, 0xa3]),
            ("mov", mp4_prefix()),
            ("mkv", vec![0x1a, 0x45, 0xdf, 0xa3]),
        ] {
            assert!(validate_source_signature(SourceMediaKind::Video, extension, &prefix).is_ok());
        }
        for (extension, prefix) in [
            ("wav", wav_prefix()),
            ("flac", b"fLaC".to_vec()),
            ("mp3", b"ID3".to_vec()),
            ("ogg", b"OggS".to_vec()),
            ("opus", b"OggS".to_vec()),
            ("m4a", mp4_prefix()),
        ] {
            assert!(validate_source_signature(SourceMediaKind::Audio, extension, &prefix).is_ok());
        }
        assert!(matches!(
            validate_source_signature(SourceMediaKind::Video, "mp4", &wav_prefix()),
            Err(SourceAssetImportError::InvalidSourceVideo { .. })
        ));
        assert!(matches!(
            validate_source_signature(SourceMediaKind::Audio, "wav", &mp4_prefix()),
            Err(SourceAssetImportError::InvalidSourceAudio { .. })
        ));
    }

    #[test]
    fn oversized_media_is_rejected_before_streaming_without_a_large_fixture() {
        assert!(matches!(
            validate_source_size(
                SourceMediaKind::Video,
                MAX_SOURCE_VIDEO_BYTES,
                MAX_SOURCE_VIDEO_BYTES + 1
            ),
            Err(SourceAssetImportError::SourceVideoTooLarge { .. })
        ));
        assert!(matches!(
            validate_source_size(
                SourceMediaKind::Audio,
                MAX_SOURCE_AUDIO_BYTES,
                MAX_SOURCE_AUDIO_BYTES + 1
            ),
            Err(SourceAssetImportError::SourceAudioTooLarge { .. })
        ));
    }

    #[derive(Default)]
    struct CountingWriteSession {
        total: u64,
        max_chunk: usize,
    }

    #[async_trait]
    impl AssetWriteSession for CountingWriteSession {
        async fn write_chunk(&mut self, bytes: &[u8]) -> Result<(), AssetStoreError> {
            self.total += bytes.len() as u64;
            self.max_chunk = self.max_chunk.max(bytes.len());
            Ok(())
        }

        async fn commit(self: Box<Self>) -> Result<StoredAssetFile, AssetStoreError> {
            unreachable!("the stream test does not publish a file")
        }

        async fn abort(self: Box<Self>) -> Result<(), AssetStoreError> {
            Ok(())
        }
    }

    struct LogicalVideoStream {
        remaining_chunks: usize,
        chunk_size: usize,
        first: bool,
    }

    #[async_trait]
    impl AssetReadStream for LogicalVideoStream {
        async fn next_chunk(&mut self) -> Result<Option<Vec<u8>>, AssetStoreError> {
            if self.remaining_chunks == 0 {
                return Ok(None);
            }
            self.remaining_chunks -= 1;
            let mut chunk = vec![0; self.chunk_size];
            if self.first {
                self.first = false;
                chunk[4..8].copy_from_slice(b"ftyp");
            }
            Ok(Some(chunk))
        }
    }

    #[tokio::test]
    async fn processes_a_512_mib_logical_source_in_bounded_chunks() {
        let chunk_size = 1024 * 1024;
        let mut source = LogicalVideoStream {
            remaining_chunks: 512,
            chunk_size,
            first: true,
        };
        let mut writer = CountingWriteSession::default();
        let streamed = stream_source_chunks(
            &mut source,
            &mut writer,
            MAX_SOURCE_VIDEO_BYTES,
            SourceMediaKind::Video,
        )
        .await
        .unwrap();
        assert_eq!(streamed.file_size, 512 * 1024 * 1024);
        assert_eq!(writer.total, streamed.file_size);
        assert_eq!(writer.max_chunk, chunk_size);
    }

    #[tokio::test]
    async fn media_database_failure_removes_only_new_media_file() {
        let root = tempdir().unwrap();
        let repository = FakeAssetRepository {
            assets: Arc::new(Mutex::new(Vec::new())),
            fail: true,
        };
        let path = root.path().join("reference.mp4");
        std::fs::write(&path, mp4_prefix()).unwrap();
        let error = service(root.path(), repository)
            .import_video_file("project-1", &path)
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            SourceAssetImportError::AssetPersistence { .. }
        ));
        let directory = root.path().join("assets/source/video");
        assert!(directory.is_dir());
        assert_eq!(std::fs::read_dir(directory).unwrap().count(), 0);
    }
}

/// The exact source-import validation, reused by read-only folder preview.
pub(crate) fn inspect_import_image(
    original_name: &str,
    bytes: &[u8],
) -> Result<crate::application::image_inspection::InspectedImage, SourceAssetImportError> {
    let original_name = safe_file_name(original_name)?;
    let actual_bytes = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    if actual_bytes > MAX_SOURCE_IMAGE_BYTES {
        return Err(SourceAssetImportError::SourceImageTooLarge {
            max_bytes: MAX_SOURCE_IMAGE_BYTES,
            actual_bytes,
        });
    }
    let inspected =
        inspect_bytes(bytes).map_err(|error| SourceAssetImportError::InvalidSourceImage {
            message: error.to_string(),
        })?;
    let extension = Path::new(&original_name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if !(extension == inspected.extension || (extension == "jpeg" && inspected.extension == "jpg"))
    {
        return Err(SourceAssetImportError::InvalidSourceImage {
            message: "file extension does not match decoded image".into(),
        });
    }
    image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| SourceAssetImportError::InvalidSourceImage {
            message: e.to_string(),
        })?
        .decode()
        .map_err(|e| SourceAssetImportError::InvalidSourceImage {
            message: e.to_string(),
        })?;
    Ok(inspected)
}
