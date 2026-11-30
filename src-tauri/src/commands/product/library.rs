use crate::{
    app_state::AppState,
    application::product::{
        error::ProductError,
        library_facade::{
            LibraryCreateIntent, LibraryDeletionInspection, LibraryDetail, LibraryEditRequest,
            LibraryList, LibraryOperations, LibraryQuery, LibraryRelation, LibraryServices,
            LibraryVersions, ResourceRef,
        },
    },
};
use tauri::State;

fn library(state: &AppState) -> LibraryServices<'_> {
    LibraryServices {
        assets: &state.assets.library,
        asset_detail: &state.assets.query,
        prompts: &state.catalog.prompt_library,
        profiles: &state.shots.consistency_profile,
        reference_sets: &state.shots.reference_set,
    }
}

fn library_operations(state: &AppState) -> LibraryOperations<'_> {
    LibraryOperations {
        library: library(state),
        usage: &state.assets.usage,
        deletion: &state.assets.deletion,
        data: &state.assets.data,
    }
}

#[tauri::command(rename_all = "camelCase")]
pub async fn product_library_media_verify(
    state: State<'_, AppState>,
    project_id: String,
    resource: ResourceRef,
) -> Result<crate::application::asset_query_service::MediaIntegrityReport, ProductError> {
    library(&state).media_verify(&project_id, &resource).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn product_library_thumbnail_get(
    state: State<'_, AppState>,
    project_id: String,
    resource: ResourceRef,
) -> Result<tauri::ipc::Response, ProductError> {
    library(&state)
        .thumbnail_get(&project_id, &resource)
        .await
        .map(tauri::ipc::Response::new)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn product_library_image_get(
    state: State<'_, AppState>,
    project_id: String,
    resource: ResourceRef,
) -> Result<tauri::ipc::Response, ProductError> {
    library(&state)
        .image_get(&project_id, &resource)
        .await
        .map(tauri::ipc::Response::new)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn product_library_relations_get(
    state: State<'_, AppState>,
    project_id: String,
    resource: ResourceRef,
) -> Result<Vec<LibraryRelation>, ProductError> {
    library_operations(&state)
        .relations_get(&project_id, &resource)
        .await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn product_library_versions_get(
    state: State<'_, AppState>,
    project_id: String,
    resource: ResourceRef,
) -> Result<LibraryVersions, ProductError> {
    library_operations(&state)
        .versions_get(&project_id, &resource)
        .await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn product_library_use_in_creation(
    state: State<'_, AppState>,
    project_id: String,
    resource: ResourceRef,
) -> Result<LibraryCreateIntent, ProductError> {
    library_operations(&state)
        .use_in_creation(&project_id, &resource)
        .await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn product_library_deletion_inspect(
    state: State<'_, AppState>,
    project_id: String,
    resource: ResourceRef,
) -> Result<LibraryDeletionInspection, ProductError> {
    library_operations(&state)
        .deletion_inspect(&project_id, &resource)
        .await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn product_library_delete(
    state: State<'_, AppState>,
    project_id: String,
    resource: ResourceRef,
    confirmed: bool,
) -> Result<(), ProductError> {
    library_operations(&state)
        .delete(&project_id, &resource, confirmed)
        .await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn product_library_resource_edit(
    state: State<'_, AppState>,
    project_id: String,
    request: LibraryEditRequest,
) -> Result<LibraryDetail, ProductError> {
    library_operations(&state)
        .resource_edit(&project_id, request)
        .await
}

/// Read-only adapter to the existing Advanced Asset organization authority.
#[tauri::command(rename_all = "camelCase")]
pub async fn product_library_tags_list(
    state: State<'_, AppState>,
    project_id: String,
) -> Result<Vec<crate::application::ports::AssetTag>, ProductError> {
    state
        .organization
        .organization
        .list_tags(&project_id)
        .await
        .map_err(ProductError::internal)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn product_library_list(
    state: State<'_, AppState>,
    project_id: String,
    query: LibraryQuery,
) -> Result<LibraryList, ProductError> {
    library(&state).list(&project_id, query).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn product_library_get(
    state: State<'_, AppState>,
    project_id: String,
    resource: ResourceRef,
) -> Result<LibraryDetail, ProductError> {
    library(&state).get(&project_id, &resource).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn product_asset_reveal(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    project_id: String,
    asset_id: String,
) -> Result<(), ProductError> {
    let asset = state
        .assets
        .query
        .get(&project_id, &asset_id)
        .await
        .map_err(ProductError::internal)?;
    if asset.source_task_id.is_some() {
        if let Ok(()) =
            crate::commands::artifact::artifact_reveal(app.clone(), state.clone(), asset_id.clone())
                .await
        {
            return Ok(());
        }
    }
    let (path, _, _) = state
        .assets
        .query
        .resolve_managed_file(&project_id, &asset_id)
        .await
        .map_err(|_| {
            ProductError::new(
                "INVALID_INPUT",
                "素材文件不存在或不可访问，请在资源库检查媒体完整性。",
                None,
            )
        })?;
    use tauri_plugin_opener::OpenerExt;
    app.opener()
        .reveal_item_in_dir(path)
        .map_err(ProductError::internal)
}
