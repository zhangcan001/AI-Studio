use crate::{
    app_state::AppState,
    application::workflow_onboarding_service::{
        WorkflowAutoOnboardingPlanView, WorkflowOnboardingDraftView, WorkflowOnboardingError,
        WorkflowOnboardingInputMappingRequest, WorkflowOnboardingMetadataRequest,
        WorkflowOnboardingOutputMappingRequest, WorkflowOnboardingPublishView,
        WorkflowOnboardingRemoveInputMappingRequest, WorkflowOnboardingValidationView,
        WorkflowWorkspaceView,
    },
    error::AppError,
};
use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;

fn map_onboarding_error(error: WorkflowOnboardingError) -> AppError {
    AppError::workflow_onboarding(format!("{}: {}", error.code(), error))
}

pub(crate) async fn pick_api_workflow_file(
    app_handle: &AppHandle,
    files: &crate::application::workflow_file_service::WorkflowFileService,
) -> Result<Option<(Vec<u8>, String)>, AppError> {
    use tauri::Manager;
    let mut dialog = app_handle
        .dialog()
        .file()
        .set_title("选择 ComfyUI 工作流 JSON（API 或 UI 格式）")
        .add_filter("ComfyUI Workflow JSON", &["json"]);
    if let Some(window) = app_handle.webview_windows().into_values().next() {
        dialog = dialog.set_parent(&window);
    }
    let (tx, rx) = tokio::sync::oneshot::channel();
    dialog.pick_file(move |file| {
        let _ = tx.send(file);
    });
    let Some(file) = rx
        .await
        .map_err(|_| AppError::filesystem("selected workflow file picker aborted"))?
    else {
        return Ok(None);
    };

    let path = file
        .into_path()
        .map_err(|_| AppError::filesystem("selected workflow file is unavailable"))?;
    files.read_json(&path).await.map(Some)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn workflow_onboarding_import_path(
    state: State<'_, AppState>,
    path: String,
    existing_workflow_id: Option<String>,
) -> Result<WorkflowOnboardingDraftView, AppError> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err(AppError::invalid_input("工作流文件路径不能为空"));
    }
    let (bytes, original_filename) = state
        .workflow
        .files
        .read_json(std::path::Path::new(trimmed))
        .await?;
    state
        .workflow
        .onboarding
        .import_bytes(bytes, original_filename, existing_workflow_id)
        .await
        .map_err(map_onboarding_error)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn workflow_onboarding_pick_api_workflow(
    app_handle: AppHandle,
    state: State<'_, AppState>,
    existing_workflow_id: Option<String>,
) -> Result<Option<WorkflowOnboardingDraftView>, AppError> {
    let Some((bytes, original_filename)) =
        pick_api_workflow_file(&app_handle, &state.workflow.files).await?
    else {
        return Ok(None);
    };
    state
        .workflow
        .onboarding
        .import_bytes(bytes, original_filename, existing_workflow_id)
        .await
        .map(Some)
        .map_err(map_onboarding_error)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn workflow_reuse_import(
    state: State<'_, AppState>,
    draft_id: String,
    workflow_version_id: String,
    recipe_id: String,
) -> Result<crate::application::workflow_onboarding_service::WorkflowReuseResultView, AppError> {
    state
        .workflow
        .onboarding
        .reuse_import(&draft_id, &workflow_version_id, &recipe_id)
        .await
        .map_err(map_onboarding_error)
}

/// INTERNAL_ADVANCED_EDITING_ONLY. Formal import uses analyze followed by explicit commit.
#[tauri::command(rename_all = "camelCase")]
pub async fn workflow_onboarding_auto_import_api_workflow(
    app_handle: AppHandle,
    state: State<'_, AppState>,
    existing_workflow_id: Option<String>,
) -> Result<Option<WorkflowAutoOnboardingPlanView>, AppError> {
    let Some((bytes, original_filename)) =
        pick_api_workflow_file(&app_handle, &state.workflow.files).await?
    else {
        return Ok(None);
    };
    state
        .workflow
        .onboarding
        .auto_onboard_bytes(bytes, original_filename, existing_workflow_id)
        .await
        .map(Some)
        .map_err(map_onboarding_error)
}

/// INTERNAL_ADVANCED_EDITING_ONLY. Formal import uses analyze followed by explicit commit.
#[tauri::command(rename_all = "camelCase")]
pub async fn workflow_onboarding_auto_confirm(
    state: State<'_, AppState>,
    draft_id: String,
) -> Result<WorkflowAutoOnboardingPlanView, AppError> {
    state
        .workflow
        .onboarding
        .auto_confirm(&draft_id)
        .await
        .map_err(map_onboarding_error)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn workflow_onboarding_regenerate_recipe(
    state: State<'_, AppState>,
    workflow_id: String,
    workflow_version: String,
    source_recipe_version: Option<String>,
) -> Result<WorkflowAutoOnboardingPlanView, AppError> {
    state
        .workflow
        .onboarding
        .regenerate_recipe_draft(
            &workflow_id,
            &workflow_version,
            source_recipe_version.as_deref(),
        )
        .await
        .map_err(map_onboarding_error)
}

#[tauri::command(rename_all = "camelCase")]
pub fn workflow_onboarding_get(
    state: State<'_, AppState>,
    draft_id: String,
) -> Result<WorkflowOnboardingDraftView, AppError> {
    state
        .workflow
        .onboarding
        .get(&draft_id)
        .map_err(map_onboarding_error)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn workflow_onboarding_check_capability(
    state: State<'_, AppState>,
    draft_id: String,
) -> Result<crate::application::workflow_onboarding_service::CapabilityCheckView, AppError> {
    state
        .workflow
        .onboarding
        .check_capability(&draft_id)
        .await
        .map_err(map_onboarding_error)
}

#[tauri::command(rename_all = "camelCase")]
pub fn workflow_onboarding_set_metadata(
    state: State<'_, AppState>,
    draft_id: String,
    request: WorkflowOnboardingMetadataRequest,
) -> Result<WorkflowOnboardingDraftView, AppError> {
    state
        .workflow
        .onboarding
        .set_metadata(&draft_id, request)
        .map_err(map_onboarding_error)
}

#[tauri::command(rename_all = "camelCase")]
pub fn workflow_onboarding_set_input_mapping(
    state: State<'_, AppState>,
    draft_id: String,
    request: WorkflowOnboardingInputMappingRequest,
) -> Result<WorkflowOnboardingDraftView, AppError> {
    state
        .workflow
        .onboarding
        .set_input_mapping(&draft_id, request)
        .map_err(map_onboarding_error)
}

#[tauri::command(rename_all = "camelCase")]
pub fn workflow_onboarding_remove_input_mapping(
    state: State<'_, AppState>,
    draft_id: String,
    request: WorkflowOnboardingRemoveInputMappingRequest,
) -> Result<WorkflowOnboardingDraftView, AppError> {
    state
        .workflow
        .onboarding
        .remove_input_mapping(&draft_id, request)
        .map_err(map_onboarding_error)
}

#[tauri::command(rename_all = "camelCase")]
pub fn workflow_onboarding_set_output_mapping(
    state: State<'_, AppState>,
    draft_id: String,
    request: WorkflowOnboardingOutputMappingRequest,
) -> Result<WorkflowOnboardingDraftView, AppError> {
    state
        .workflow
        .onboarding
        .set_output_mapping(&draft_id, request)
        .map_err(map_onboarding_error)
}

#[tauri::command(rename_all = "camelCase")]
pub fn workflow_onboarding_validate(
    state: State<'_, AppState>,
    draft_id: String,
) -> Result<WorkflowOnboardingValidationView, AppError> {
    state
        .workflow
        .onboarding
        .validate(&draft_id)
        .map_err(map_onboarding_error)
}

/// INTERNAL_ADVANCED_EDITING_ONLY. Formal import uses analyze followed by explicit commit.
#[tauri::command(rename_all = "camelCase")]
pub async fn workflow_onboarding_publish(
    state: State<'_, AppState>,
    draft_id: String,
) -> Result<WorkflowOnboardingPublishView, AppError> {
    state
        .workflow
        .onboarding
        .publish(&draft_id)
        .await
        .map_err(map_onboarding_error)
}

#[tauri::command(rename_all = "camelCase")]
pub fn workflow_onboarding_discard(
    state: State<'_, AppState>,
    draft_id: String,
) -> Result<(), AppError> {
    state
        .workflow
        .onboarding
        .discard(&draft_id)
        .map_err(map_onboarding_error)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn workflow_workspace_list(
    state: State<'_, AppState>,
) -> Result<Vec<WorkflowWorkspaceView>, AppError> {
    state
        .workflow
        .onboarding
        .list_workspace()
        .await
        .map_err(map_onboarding_error)
}
