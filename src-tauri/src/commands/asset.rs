use crate::{
    app_state::AppState,
    application::ports::{
        AssetCategoryFilter, AssetCreatedOrder, AssetLibraryQuery, AssetMediaTypeFilter,
        AssetSourceFilter,
    },
    application::{
        asset_data_service::AssetDataError,
        asset_deletion_service::{AssetDeleteInspection, AssetDeleteResult, AssetDeletionError},
        asset_library_service::{AssetLibraryError, AssetLibraryPageView},
        asset_query_service::{AssetQueryError, AssetView},
        asset_video_prompt_service::{AssetVideoPromptError, AssetVideoPromptView},
        source_asset_import_service::{
            SourceAssetImportError, MAX_SOURCE_AUDIO_BYTES, MAX_SOURCE_VIDEO_BYTES,
        },
    },
    domain::AssetVersion,
    error::AppError,
};
use chrono::{DateTime, Utc};
use std::path::Path;
use tauri::{ipc::Response, AppHandle, Manager, State};
use tauri_plugin_dialog::{DialogExt, FilePath};

#[tauri::command(rename_all = "camelCase")]
pub async fn asset_list_by_task(
    state: State<'_, AppState>,
    project_id: String,
    task_id: String,
) -> Result<Vec<crate::application::asset_query_service::AssetView>, AppError> {
    super::validate_project_id(&project_id)?;
    let task_exists = state
        .tasks
        .query
        .get(&project_id, &task_id)
        .await
        .map_err(map_task_query_error)?
        .is_some();
    if !task_exists {
        return Err(AppError::task_not_found(format!(
            "task {task_id} was not found"
        )));
    }
    state
        .assets
        .query
        .list_by_task(&project_id, &task_id)
        .await
        .map_err(map_asset_error)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn asset_list_recent(
    state: State<'_, AppState>,
    project_id: String,
    limit: Option<u32>,
) -> Result<Vec<AssetView>, AppError> {
    super::validate_project_id(&project_id)?;
    state
        .assets
        .query
        .list_recent(&project_id, limit.unwrap_or(100))
        .await
        .map_err(map_asset_error)
}

#[derive(Clone, Copy, Debug, serde::Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AssetCategoryFilterDto {
    All,
    SourceImage,
    SourceVideo,
    SourceAudio,
    GeneratedImage,
    GeneratedVideo,
    GeneratedAudio,
}

impl From<AssetCategoryFilterDto> for AssetCategoryFilter {
    fn from(value: AssetCategoryFilterDto) -> Self {
        match value {
            AssetCategoryFilterDto::All => Self::All,
            AssetCategoryFilterDto::SourceImage => Self::SourceImage,
            AssetCategoryFilterDto::SourceVideo => Self::SourceVideo,
            AssetCategoryFilterDto::SourceAudio => Self::SourceAudio,
            AssetCategoryFilterDto::GeneratedImage => Self::GeneratedImage,
            AssetCategoryFilterDto::GeneratedVideo => Self::GeneratedVideo,
            AssetCategoryFilterDto::GeneratedAudio => Self::GeneratedAudio,
        }
    }
}

impl Default for AssetCategoryFilterDto {
    fn default() -> Self {
        Self::All
    }
}

#[derive(Clone, Copy, Debug, Default, serde::Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AssetMediaTypeFilterDto {
    #[default]
    All,
    Image,
    Video,
    Audio,
}

impl From<AssetMediaTypeFilterDto> for AssetMediaTypeFilter {
    fn from(value: AssetMediaTypeFilterDto) -> Self {
        match value {
            AssetMediaTypeFilterDto::All => Self::All,
            AssetMediaTypeFilterDto::Image => Self::Image,
            AssetMediaTypeFilterDto::Video => Self::Video,
            AssetMediaTypeFilterDto::Audio => Self::Audio,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, serde::Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AssetSourceFilterDto {
    #[default]
    All,
    Source,
    Generated,
}

impl From<AssetSourceFilterDto> for AssetSourceFilter {
    fn from(value: AssetSourceFilterDto) -> Self {
        match value {
            AssetSourceFilterDto::All => Self::All,
            AssetSourceFilterDto::Source => Self::Source,
            AssetSourceFilterDto::Generated => Self::Generated,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, serde::Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AssetCreatedOrderDto {
    #[default]
    Newest,
    Oldest,
}

impl From<AssetCreatedOrderDto> for AssetCreatedOrder {
    fn from(value: AssetCreatedOrderDto) -> Self {
        match value {
            AssetCreatedOrderDto::Newest => Self::Newest,
            AssetCreatedOrderDto::Oldest => Self::Oldest,
        }
    }
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetLibraryQueryDto {
    pub project_id: String,
    #[serde(default)]
    pub category: AssetCategoryFilterDto,
    #[serde(default)]
    pub keyword: Option<String>,
    #[serde(default)]
    pub media_type: AssetMediaTypeFilterDto,
    #[serde(default)]
    pub source_kind: AssetSourceFilterDto,
    #[serde(default)]
    pub favorite_only: bool,
    #[serde(default)]
    pub tag_id: Option<String>,
    #[serde(default)]
    pub created_order: AssetCreatedOrderDto,
    #[serde(default)]
    pub cursor: Option<crate::application::pagination::PageCursor>,
    #[serde(default)]
    pub limit: Option<u32>,
}

#[tauri::command(rename_all = "camelCase")]
pub async fn asset_library_page(
    state: State<'_, AppState>,
    query: AssetLibraryQueryDto,
) -> Result<AssetLibraryPageView, AppError> {
    super::validate_project_id(&query.project_id)?;
    state
        .assets
        .library
        .list_page(AssetLibraryQuery {
            project_id: query.project_id,
            category: query.category.into(),
            keyword: query.keyword,
            media_type: query.media_type.into(),
            source_kind: query.source_kind.into(),
            favorite_only: query.favorite_only,
            tag_id: query.tag_id,
            created_order: query.created_order.into(),
            cursor: query.cursor,
            limit: query.limit.unwrap_or(30),
        })
        .await
        .map_err(map_asset_library_error)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn asset_get(
    state: State<'_, AppState>,
    project_id: String,
    asset_id: String,
) -> Result<AssetView, AppError> {
    super::validate_project_id(&project_id)?;
    state
        .assets
        .query
        .get(&project_id, &asset_id)
        .await
        .map_err(map_asset_error)
}

#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetVersionView {
    pub id: String,
    pub project_id: String,
    pub asset_id: String,
    pub version_number: u32,
    pub created_at: DateTime<Utc>,
}

impl From<AssetVersion> for AssetVersionView {
    fn from(version: AssetVersion) -> Self {
        Self {
            id: version.id.as_str().to_owned(),
            project_id: version.project_id,
            asset_id: version.asset_id.as_str().to_owned(),
            version_number: version.version_number,
            created_at: version.created_at,
        }
    }
}

#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetRelationView {
    pub id: String,
    pub project_id: String,
    pub source_asset_id: String,
    pub target_asset_id: String,
    pub source_asset_name: String,
    pub target_asset_name: String,
    pub relation_type: String,
    pub created_at: DateTime<Utc>,
}

#[tauri::command(rename_all = "camelCase")]
pub async fn asset_versions_list(
    state: State<'_, AppState>,
    project_id: String,
    asset_id: String,
) -> Result<Vec<AssetVersionView>, AppError> {
    super::validate_project_id(&project_id)?;
    state
        .assets
        .data
        .list_versions(&project_id, &asset_id)
        .await
        .map(|versions| versions.into_iter().map(AssetVersionView::from).collect())
        .map_err(map_asset_data_error)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn asset_relations_list(
    state: State<'_, AppState>,
    project_id: String,
    asset_id: String,
) -> Result<Vec<AssetRelationView>, AppError> {
    super::validate_project_id(&project_id)?;
    let relations = state
        .assets
        .data
        .list_relations(&project_id, &asset_id)
        .await
        .map_err(map_asset_data_error)?;
    let mut names_by_id: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();
    let mut views = Vec::with_capacity(relations.len());
    for relation in relations {
        let source_id = relation.source_asset_id.as_str().to_owned();
        let source_asset_name = if let Some(existing) = names_by_id.get(&source_id) {
            existing.clone()
        } else {
            let fetched = state
                .assets
                .query
                .get(&project_id, &source_id)
                .await
                .map_err(map_asset_error)?
                .name;
            names_by_id.insert(source_id.clone(), fetched.clone());
            fetched
        };
        let target_id = relation.target_asset_id.as_str().to_owned();
        let target_asset_name = if let Some(existing) = names_by_id.get(&target_id) {
            existing.clone()
        } else {
            let fetched = state
                .assets
                .query
                .get(&project_id, &target_id)
                .await
                .map_err(map_asset_error)?
                .name;
            names_by_id.insert(target_id.clone(), fetched.clone());
            fetched
        };
        views.push(AssetRelationView {
            id: relation.id.as_str().to_owned(),
            project_id: relation.project_id,
            source_asset_id: source_id,
            target_asset_id: target_id,
            source_asset_name,
            target_asset_name,
            relation_type: relation.relation_type.as_str().to_owned(),
            created_at: relation.created_at,
        });
    }
    Ok(views)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn inspect_asset_deletion(
    state: State<'_, AppState>,
    project_id: String,
    asset_ids: Vec<String>,
) -> Result<AssetDeleteInspection, AppError> {
    super::validate_project_id(&project_id)?;
    state
        .assets
        .deletion
        .inspect(&project_id, &asset_ids)
        .await
        .map_err(map_asset_deletion_error)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn delete_assets(
    state: State<'_, AppState>,
    project_id: String,
    asset_ids: Vec<String>,
) -> Result<AssetDeleteResult, AppError> {
    super::validate_project_id(&project_id)?;
    state
        .assets
        .deletion
        .delete(&project_id, &asset_ids)
        .await
        .map_err(map_asset_deletion_error)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn asset_video_prompt_get(
    state: State<'_, AppState>,
    project_id: String,
    asset_id: String,
) -> Result<Option<AssetVideoPromptView>, AppError> {
    super::validate_project_id(&project_id)?;
    state
        .assets
        .video_prompt
        .get(&project_id, &asset_id)
        .await
        .map_err(map_asset_video_prompt_error)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn asset_video_prompt_list(
    state: State<'_, AppState>,
    project_id: String,
    asset_ids: Vec<String>,
) -> Result<Vec<AssetVideoPromptView>, AppError> {
    super::validate_project_id(&project_id)?;
    state
        .assets
        .video_prompt
        .list(&project_id, &asset_ids)
        .await
        .map_err(map_asset_video_prompt_error)
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetVideoPromptSetRequest {
    pub project_id: String,
    pub asset_id: String,
    pub prompt_text: String,
}

#[tauri::command(rename_all = "camelCase")]
pub async fn asset_video_prompt_set(
    state: State<'_, AppState>,
    request: AssetVideoPromptSetRequest,
) -> Result<AssetVideoPromptView, AppError> {
    super::validate_project_id(&request.project_id)?;
    state
        .assets
        .video_prompt
        .set(&request.project_id, &request.asset_id, &request.prompt_text)
        .await
        .map_err(map_asset_video_prompt_error)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn asset_pick_and_import_image(
    app_handle: AppHandle,
    state: State<'_, AppState>,
    project_id: String,
) -> Result<Option<AssetView>, AppError> {
    super::validate_project_id(&project_id)?;
    let (tx, rx) = tokio::sync::oneshot::channel();
    app_handle
        .dialog()
        .file()
        .add_filter("Images", &["png", "jpg", "jpeg", "webp"])
        .pick_file(move |file| {
            let _ = tx.send(file);
        });
    let Some(file) = rx
        .await
        .map_err(|error| AppError::internal(error.to_string()))?
    else {
        return Ok(None);
    };
    let path = file.into_path().map_err(|error| {
        AppError::filesystem(format!("selected image path is unavailable: {error}"))
    })?;
    let asset = state
        .assets
        .source_import
        .import_image_file(&project_id, &path)
        .await
        .map_err(map_source_import_error)?;
    Ok(Some(AssetView::from(asset)))
}

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetImportFailureView {
    pub display_name: String,
    pub error: String,
}

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetSourceImportBatchView {
    pub items: Vec<SourceImportItemView>,
    pub imported: Vec<AssetView>,
    pub failed: Vec<AssetImportFailureView>,
    pub cancelled: bool,
}

#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceImportItemView {
    pub index: usize,
    pub display_name: String,
    pub status: &'static str,
    pub asset_id: Option<String>,
    pub media_kind: Option<String>,
    pub reason: Option<&'static str>,
    pub message: Option<String>,
}

fn unreadable_source(index: usize, display_name: String) -> SourceImportItemView {
    SourceImportItemView {
        index,
        display_name,
        status: "failed",
        asset_id: None,
        media_kind: None,
        reason: Some("SOURCE_UNREADABLE"),
        message: Some("无法读取所选文件，请重新选择后重试。".into()),
    }
}

fn project_source_items(
    items: Vec<crate::application::source_asset_import_service::SourceImportItem>,
    mut rejected: Vec<SourceImportItemView>,
    mut failed: Vec<AssetImportFailureView>,
) -> AssetSourceImportBatchView {
    use crate::application::source_asset_import_service::SourceImportOutcome;
    let mut imported = Vec::new();
    for item in items {
        let mut view = unreadable_source(item.index, item.display_name);
        let fresh = matches!(&item.outcome, SourceImportOutcome::Imported(_));
        match item.outcome {
            SourceImportOutcome::Imported(asset) | SourceImportOutcome::Reused(asset) => {
                view.status = if fresh { "imported" } else { "reused" };
                view.asset_id = Some(asset.id.to_string());
                view.media_kind = Some(asset.asset_type.as_str().to_owned());
                view.reason = None;
                view.message = None;
                if fresh {
                    imported.push(AssetView::from(asset));
                }
            }
            SourceImportOutcome::Failed { code, message } => {
                view.reason = Some(code);
                view.message = Some(message);
            }
        }
        rejected.push(view);
    }
    rejected.sort_by_key(|item| item.index);
    failed.extend(
        rejected
            .iter()
            .filter(|item| item.status == "failed")
            .map(|item| AssetImportFailureView {
                display_name: item.display_name.clone(),
                error: item.message.clone().unwrap_or_default(),
            }),
    );
    AssetSourceImportBatchView {
        items: rejected,
        imported,
        failed,
        cancelled: false,
    }
}

#[tauri::command(rename_all = "camelCase")]
pub async fn asset_pick_and_import_source_assets(
    app_handle: AppHandle,
    state: State<'_, AppState>,
    project_id: String,
) -> Result<AssetSourceImportBatchView, AppError> {
    super::validate_project_id(&project_id)?;
    let (tx, rx) = tokio::sync::oneshot::channel();
    app_handle
        .dialog()
        .file()
        .add_filter(
            "图像、视频和音频",
            &[
                "png", "jpg", "jpeg", "webp", "mp4", "webm", "mov", "mkv", "wav", "flac", "mp3",
                "ogg", "opus", "m4a",
            ],
        )
        .pick_files(move |files| {
            let _ = tx.send(files);
        });
    let Some(files) = rx
        .await
        .map_err(|error| AppError::internal(error.to_string()))?
    else {
        return Ok(AssetSourceImportBatchView {
            items: Vec::new(),
            imported: Vec::new(),
            failed: Vec::new(),
            cancelled: true,
        });
    };

    let mut rejected = Vec::new();
    let mut paths = Vec::new();
    for (offset, file) in files.into_iter().enumerate() {
        let index = offset + 1;
        let display_name = selected_file_display_name(&file);
        match file.into_path() {
            Ok(path) => paths.push((index, path)),
            Err(_) => rejected.push(unreadable_source(index, display_name)),
        }
    }
    let items = state
        .assets
        .source_import
        .import_files_with_reuse(&project_id, paths, None)
        .await
        .map_err(map_source_import_error)?;
    Ok(project_source_items(items, rejected, Vec::new()))
}

/// Imports a batch of image files for use as character, scene, or prop references.
/// The caller creates the corresponding story entities after the assets are persisted.
pub async fn asset_pick_and_import_story_entity_images(
    app_handle: AppHandle,
    state: State<'_, AppState>,
    project_id: String,
) -> Result<AssetSourceImportBatchView, AppError> {
    super::validate_project_id(&project_id)?;
    let (tx, rx) = tokio::sync::oneshot::channel();
    app_handle
        .dialog()
        .file()
        .add_filter("图像文件", &["png", "jpg", "jpeg", "webp"])
        .pick_files(move |files| {
            let _ = tx.send(files);
        });
    let Some(files) = rx
        .await
        .map_err(|error| AppError::internal(error.to_string()))?
    else {
        return Ok(AssetSourceImportBatchView {
            items: Vec::new(),
            imported: Vec::new(),
            failed: Vec::new(),
            cancelled: true,
        });
    };

    let mut paths = Vec::new();
    let mut failed = Vec::new();
    for file in files {
        let display_name = selected_file_display_name(&file);
        let path = match file.into_path() {
            Ok(path) => path,
            Err(_) => {
                failed.push(AssetImportFailureView {
                    display_name,
                    error: "无法读取所选文件，请重新选择后重试。".to_owned(),
                });
                continue;
            }
        };
        let extension = path
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if !matches!(extension.as_str(), "png" | "jpg" | "jpeg" | "webp") {
            failed.push(AssetImportFailureView {
                display_name,
                error: "仅支持 PNG、JPG、JPEG、WebP 图像文件。".to_owned(),
            });
            continue;
        }
        paths.push(path);
    }

    let result = state
        .assets
        .source_import
        .import_files(&project_id, &paths)
        .await;
    failed.extend(
        result
            .failed
            .into_iter()
            .map(|failure| AssetImportFailureView {
                display_name: failure.display_name,
                error: failure.error,
            }),
    );

    Ok(AssetSourceImportBatchView {
        items: Vec::new(),
        imported: result.imported.into_iter().map(AssetView::from).collect(),
        failed,
        cancelled: false,
    })
}

#[tauri::command(rename_all = "camelCase")]
pub async fn asset_pick_and_import_source_folder(
    app_handle: AppHandle,
    state: State<'_, AppState>,
    project_id: String,
) -> Result<AssetSourceImportBatchView, AppError> {
    super::validate_project_id(&project_id)?;
    let (tx, rx) = tokio::sync::oneshot::channel();
    let mut dialog = app_handle
        .dialog()
        .file()
        .set_title("选择要导入的素材文件夹");
    if let Some(window) = app_handle.webview_windows().into_values().next() {
        dialog = dialog.set_parent(&window);
    }
    dialog.pick_folder(move |folder| {
        let _ = tx.send(folder);
    });
    let Some(folder) = rx
        .await
        .map_err(|error| AppError::internal(error.to_string()))?
    else {
        return Ok(AssetSourceImportBatchView {
            items: Vec::new(),
            imported: Vec::new(),
            failed: Vec::new(),
            cancelled: true,
        });
    };
    let path = folder
        .into_path()
        .map_err(|_| AppError::invalid_input("目录不可访问"))?;
    let root = path.clone();
    let (scanned_paths, failed) =
        tauri::async_runtime::spawn_blocking(move || scan_source_media_folder(&root))
            .await
            .map_err(|_| AppError::internal("无法扫描所选目录".to_owned()))?;
    let paths = scanned_paths
        .into_iter()
        .enumerate()
        .map(|(index, path)| (index + 1, path))
        .collect();
    let items = state
        .assets
        .source_import
        .import_files_with_reuse(&project_id, paths, Some(&path))
        .await
        .map_err(map_source_import_error)?;
    Ok(project_source_items(items, Vec::new(), failed))
}

fn is_reparse_or_link(metadata: &std::fs::Metadata) -> bool {
    if metadata.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    false
}

fn safe_folder_path(root: &Path, path: &Path) -> bool {
    if !path.is_absolute()
        || path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return false;
    }
    for ancestor in path.ancestors() {
        let Ok(meta) = std::fs::symlink_metadata(ancestor) else {
            return false;
        };
        if is_reparse_or_link(&meta) {
            return false;
        }
    }
    match (std::fs::canonicalize(root), std::fs::canonicalize(path)) {
        (Ok(r), Ok(p)) => p.starts_with(r),
        _ => false,
    }
}

fn is_supported_source_media(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .is_some_and(|ext| {
            matches!(
                ext.as_str(),
                "png"
                    | "jpg"
                    | "jpeg"
                    | "webp"
                    | "mp4"
                    | "webm"
                    | "mov"
                    | "mkv"
                    | "wav"
                    | "flac"
                    | "mp3"
                    | "ogg"
                    | "opus"
                    | "m4a"
            )
        })
}

fn scan_source_media_folder(root: &Path) -> (Vec<std::path::PathBuf>, Vec<AssetImportFailureView>) {
    const MAX_FILES: usize = 500;
    const MAX_ENTRIES: usize = 10_000;
    const MAX_DEPTH: usize = 32;
    let mut files = Vec::new();
    let mut failed = Vec::new();
    let root_name = root
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("所选目录")
        .to_owned();
    if !safe_folder_path(root, root) || !root.is_dir() {
        failed.push(AssetImportFailureView {
            display_name: root_name,
            error: "目录不可访问或包含不安全路径/符号链接。".to_owned(),
        });
        return (files, failed);
    }
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    let mut entries_seen = 0usize;
    while let Some((dir, depth)) = stack.pop() {
        if depth > MAX_DEPTH {
            files.clear();
            failed.push(AssetImportFailureView {
                display_name: root_name,
                error: "目录层数超过安全限制。".to_owned(),
            });
            return (files, failed);
        }
        let Ok(read_dir) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut children = Vec::new();
        for entry in read_dir {
            entries_seen += 1;
            if entries_seen > MAX_ENTRIES {
                files.clear();
                failed.push(AssetImportFailureView {
                    display_name: root_name,
                    error: "目录条目超过安全扫描限制。".to_owned(),
                });
                return (files, failed);
            }
            if let Ok(entry) = entry {
                children.push(entry.path());
            }
        }
        children.sort();
        for child in children {
            if !safe_folder_path(root, &child) {
                continue;
            }
            let Ok(meta) = std::fs::symlink_metadata(&child) else {
                continue;
            };
            if meta.is_dir() {
                stack.push((child, depth + 1));
            } else if meta.is_file() && is_supported_source_media(&child) {
                files.push(child);
                if files.len() > MAX_FILES {
                    files.clear();
                    failed.push(AssetImportFailureView {
                        display_name: root_name,
                        error: "媒体文件数量超过单次 500 项导入限制。".to_owned(),
                    });
                    return (files, failed);
                }
            }
        }
    }
    files.sort();
    (files, failed)
}

fn selected_file_display_name(file: &FilePath) -> String {
    file.as_path()
        .and_then(Path::file_name)
        .and_then(|name| name.to_str())
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or("所选文件")
        .to_owned()
}

#[tauri::command(rename_all = "camelCase")]
pub async fn asset_pick_and_import_video(
    app_handle: AppHandle,
    state: State<'_, AppState>,
    project_id: String,
) -> Result<Option<AssetView>, AppError> {
    super::validate_project_id(&project_id)?;
    let (tx, rx) = tokio::sync::oneshot::channel();
    app_handle
        .dialog()
        .file()
        .add_filter("Videos", &["mp4", "webm", "mov", "mkv"])
        .pick_file(move |file| {
            let _ = tx.send(file);
        });
    let Some(file) = rx
        .await
        .map_err(|error| AppError::internal(error.to_string()))?
    else {
        return Ok(None);
    };
    let path = file.into_path().map_err(|error| {
        AppError::filesystem(format!("selected video path is unavailable: {error}"))
    })?;
    let asset = state
        .assets
        .source_import
        .import_video_file(&project_id, &path)
        .await
        .map_err(map_source_import_error)?;
    Ok(Some(AssetView::from(asset)))
}

#[tauri::command(rename_all = "camelCase")]
pub async fn asset_pick_and_import_audio(
    app_handle: AppHandle,
    state: State<'_, AppState>,
    project_id: String,
) -> Result<Option<AssetView>, AppError> {
    super::validate_project_id(&project_id)?;
    let (tx, rx) = tokio::sync::oneshot::channel();
    app_handle
        .dialog()
        .file()
        .add_filter("Audio files", &["wav", "flac", "mp3", "ogg", "opus", "m4a"])
        .pick_file(move |file| {
            let _ = tx.send(file);
        });
    let Some(file) = rx
        .await
        .map_err(|error| AppError::internal(error.to_string()))?
    else {
        return Ok(None);
    };
    let path = file.into_path().map_err(|error| {
        AppError::filesystem(format!("selected audio path is unavailable: {error}"))
    })?;
    let asset = state
        .assets
        .source_import
        .import_audio_file(&project_id, &path)
        .await
        .map_err(map_source_import_error)?;
    Ok(Some(AssetView::from(asset)))
}

#[tauri::command(rename_all = "camelCase")]
pub async fn asset_read_image(
    state: State<'_, AppState>,
    project_id: String,
    asset_id: String,
) -> Result<Response, AppError> {
    super::validate_project_id(&project_id)?;
    let asset = state
        .assets
        .query
        .read_image(&project_id, &asset_id)
        .await
        .map_err(map_asset_error)?;
    Ok(Response::new(asset.bytes))
}

#[tauri::command(rename_all = "camelCase")]
pub async fn asset_read_thumbnail(
    state: State<'_, AppState>,
    project_id: String,
    asset_id: String,
) -> Result<Response, AppError> {
    super::validate_project_id(&project_id)?;
    let asset = state
        .assets
        .query
        .read_thumbnail(&project_id, &asset_id)
        .await
        .map_err(map_asset_error)?;
    Ok(Response::new(asset.bytes))
}

fn map_task_query_error(error: crate::application::task_query_service::TaskQueryError) -> AppError {
    match error {
        crate::application::task_query_service::TaskQueryError::InvalidProjectId(message)
        | crate::application::task_query_service::TaskQueryError::InvalidTaskId(message) => {
            AppError::invalid_input(message)
        }
        crate::application::task_query_service::TaskQueryError::Repository(error) => {
            super::map_repository_error(&error)
        }
    }
}

fn map_asset_error(error: AssetQueryError) -> AppError {
    match error {
        AssetQueryError::InvalidTaskId(message)
        | AssetQueryError::InvalidProjectId(message)
        | AssetQueryError::InvalidAssetId(message) => AppError::invalid_input(message),
        AssetQueryError::NotFound(message) => AppError::asset_not_found(message),
        AssetQueryError::NotImage(message) => AppError::invalid_input(message),
        AssetQueryError::ThumbnailNotAvailable(message) => AppError::asset_read_failed(message),
        AssetQueryError::Repository(error) => super::map_repository_error(&error),
        AssetQueryError::Read(error) => AppError::asset_read_failed(error.to_string()),
    }
}

fn map_asset_library_error(error: AssetLibraryError) -> AppError {
    match error {
        AssetLibraryError::InvalidProjectId => {
            AppError::invalid_input("INVALID_PROJECT_ID: project id must not be empty")
        }
        AssetLibraryError::Repository(error) => super::map_repository_error(&error),
    }
}

fn map_asset_data_error(error: AssetDataError) -> AppError {
    match error {
        AssetDataError::InvalidInput(message) => AppError::invalid_input(message),
        AssetDataError::NotFound(asset_id) => AppError::asset_not_found(asset_id),
        AssetDataError::Repository(error) => super::map_repository_error(&error),
    }
}

fn map_asset_deletion_error(error: AssetDeletionError) -> AppError {
    match error {
        AssetDeletionError::InvalidInput(message) => AppError::invalid_input(message),
        AssetDeletionError::NotFound(message) => AppError::asset_not_found(message),
        AssetDeletionError::Blocked(inspection) => AppError::asset_deletion_blocked(
            "一个或多个素材仍有受保护的引用，不能删除。",
            serde_json::to_value(inspection).unwrap_or_default(),
        ),
        AssetDeletionError::FilesystemBoundary(message) => {
            AppError::filesystem_boundary(format!("FILESYSTEM_BOUNDARY_ERROR: {message}"))
        }
        AssetDeletionError::Store(
            crate::application::ports::AssetStoreError::FilesystemBoundary(message),
        ) => AppError::filesystem_boundary(format!("FILESYSTEM_BOUNDARY_ERROR: {message}")),
        AssetDeletionError::Store(error) => AppError::filesystem(error.to_string()),
        AssetDeletionError::Repository(error) => super::map_repository_error(&error),
    }
}

fn map_asset_video_prompt_error(error: AssetVideoPromptError) -> AppError {
    match error {
        AssetVideoPromptError::InvalidInput(message) => AppError::invalid_input(message),
        AssetVideoPromptError::NotFound(asset_id) => AppError::asset_not_found(asset_id),
        AssetVideoPromptError::Repository(error) => super::map_repository_error(&error),
    }
}

fn map_source_import_error(error: SourceAssetImportError) -> AppError {
    let code = error.code();
    match error {
        SourceAssetImportError::InvalidSourceImage { message } => {
            AppError::invalid_input(format!("{code}: {message}"))
        }
        SourceAssetImportError::SourceImageTooLarge {
            max_bytes,
            actual_bytes,
        } => AppError::invalid_input(format!(
            "{code}: image is {actual_bytes} bytes; maximum is {max_bytes}"
        )),
        SourceAssetImportError::SourceVideoTooLarge {
            max_bytes,
            actual_bytes,
        } => AppError::invalid_input(format!(
            "{code}: video is {actual_bytes} bytes; maximum is {max_bytes} (limit {MAX_SOURCE_VIDEO_BYTES})"
        )),
        SourceAssetImportError::SourceAudioTooLarge {
            max_bytes,
            actual_bytes,
        } => AppError::invalid_input(format!(
            "{code}: audio is {actual_bytes} bytes; maximum is {max_bytes} (limit {MAX_SOURCE_AUDIO_BYTES})"
        )),
        SourceAssetImportError::InvalidSourceVideo { message }
        | SourceAssetImportError::InvalidSourceAudio { message } => {
            AppError::invalid_input(format!("{code}: {message}"))
        }
        SourceAssetImportError::UnsupportedSourceMedia { extension } => {
            AppError::invalid_input(format!("{code}: .{extension}"))
        }
        SourceAssetImportError::ProjectStorageMissing { project_id } => AppError::database(
            format!("ASSET_PERSISTENCE_ERROR: project {project_id} has no storage root"),
        ),
        SourceAssetImportError::AssetPersistence { message } => AppError::database(message),
    }
}
