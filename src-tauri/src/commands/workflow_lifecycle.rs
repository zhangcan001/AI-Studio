use crate::{
    app_state::AppState,
    application::workflow_lifecycle_coordinator::WorkflowLifecycleCoordinatorError,
    application::workflow_lifecycle_service::{
        WorkflowDeletionInspection, WorkflowDeletionResult, WorkflowExportView,
        WorkflowLifecycleError, WorkflowPackageInstallView, WorkflowProductionWorkspaceResponse,
        WorkflowRestoreResult, WorkflowRestoreView, WorkflowVersionDiffView,
    },
    error::AppError,
};
use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;

fn map_error(error: WorkflowLifecycleError) -> AppError {
    AppError::workflow_onboarding(format!("{}: {}", error.code(), error))
}

fn map_coordinator_error(error: WorkflowLifecycleCoordinatorError) -> AppError {
    match error {
        WorkflowLifecycleCoordinatorError::Registry(error) => {
            super::workflow_registry::map_registry_error(error)
        }
        WorkflowLifecycleCoordinatorError::Lifecycle(error) => map_error(error),
    }
}

#[tauri::command(rename_all = "camelCase")]
pub async fn workflow_runtime_workspace_list(
    state: State<'_, AppState>,
) -> Result<WorkflowProductionWorkspaceResponse, AppError> {
    state
        .workflow
        .lifecycle
        .list_workspace()
        .await
        .map_err(map_error)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn workflow_runtime_workspace_refresh(
    state: State<'_, AppState>,
) -> Result<WorkflowProductionWorkspaceResponse, AppError> {
    state
        .workflow
        .lifecycle
        .refresh_workspace()
        .await
        .map_err(map_error)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn workflow_runtime_diagnostics(
    state: State<'_, AppState>,
) -> Result<WorkflowProductionWorkspaceResponse, AppError> {
    state
        .workflow
        .lifecycle
        .list_workspace_diagnostics()
        .await
        .map_err(map_error)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn workflow_repair_builtin_package(
    state: State<'_, AppState>,
    package_name: String,
) -> Result<WorkflowProductionWorkspaceResponse, AppError> {
    crate::application::builtin_runtime_packages::repair_package(
        &state.system.data_dirs.workflow_library,
        &package_name,
    )
    .map_err(AppError::workflow_onboarding)?;
    state
        .workflow
        .lifecycle
        .refresh_workspace()
        .await
        .map_err(map_error)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn workflow_recheck_all_capabilities(
    state: State<'_, AppState>,
) -> Result<
    Vec<crate::application::workflow_lifecycle_service::WorkflowCapabilityBatchView>,
    AppError,
> {
    let checked = state
        .workflow
        .lifecycle
        .recheck_all_capabilities()
        .await
        .map_err(map_error)?;
    for item in &checked {
        state
            .workflow
            .workspace_query
            .cache_capability_for_version(&item.workflow_version_id, item.capability.clone())
            .await
            .map_err(|error| AppError::workflow_onboarding(error.to_string()))?;
    }
    Ok(checked)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn workflow_set_enabled(
    state: State<'_, AppState>,
    workflow_version_id: String,
    enabled: bool,
) -> Result<(), AppError> {
    state
        .workflow
        .lifecycle
        .set_enabled(&workflow_version_id, enabled)
        .await
        .map_err(map_error)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn workflow_recheck_capability(
    state: State<'_, AppState>,
    workflow_version_id: String,
) -> Result<crate::application::workflow_onboarding_service::CapabilityCheckView, AppError> {
    let capability = state
        .workflow
        .lifecycle
        .recheck_capability(&workflow_version_id)
        .await
        .map_err(map_error)?;
    state
        .workflow
        .workspace_query
        .cache_capability_for_version(&workflow_version_id, capability.clone())
        .await
        .map_err(|error| AppError::workflow_onboarding(error.to_string()))?;
    Ok(capability)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn workflow_duplicate_recipe(
    state: State<'_, AppState>,
    workflow_version_id: String,
    recipe_id: Option<String>,
    recipe_version: Option<String>,
) -> Result<crate::application::workflow_onboarding_service::WorkflowOnboardingDraftView, AppError>
{
    state
        .workflow
        .lifecycle
        .duplicate_recipe(&workflow_version_id, recipe_id, recipe_version)
        .await
        .map_err(map_error)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn workflow_compare_versions(
    state: State<'_, AppState>,
    version_a_id: String,
    version_b_id: String,
) -> Result<WorkflowVersionDiffView, AppError> {
    state
        .workflow
        .lifecycle
        .compare_versions(&version_a_id, &version_b_id)
        .await
        .map_err(map_error)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn workflow_export_recipe_package(
    app_handle: AppHandle,
    state: State<'_, AppState>,
    workflow_version_id: String,
    recipe_id: String,
) -> Result<Option<WorkflowExportView>, AppError> {
    let export = state
        .workflow
        .lifecycle
        .export_recipe_package(&workflow_version_id, &recipe_id)
        .await
        .map_err(map_error)?;
    let (tx, rx) = tokio::sync::oneshot::channel();
    app_handle
        .dialog()
        .file()
        .add_filter("AI Studio Workflow Package", &["zip"])
        .set_file_name(&export.file_name)
        .save_file(move |file| {
            let _ = tx.send(file);
        });
    let Some(file) = rx
        .await
        .map_err(|_| AppError::filesystem("工作流包保存对话框已关闭。"))?
    else {
        return Ok(None);
    };
    let path = file
        .into_path()
        .map_err(|_| AppError::filesystem("工作流包保存位置不可用。"))?;
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
    {
        return Err(AppError::filesystem(
            "请使用 .aistudio-workflow.zip 文件名保存。",
        ));
    }
    state
        .workflow
        .files
        .write_archive(&path, &export.bytes)
        .await?;
    Ok(Some(export))
}

async fn cache_install(state: &AppState, receipt: &WorkflowPackageInstallView) {
    // Registration has committed. A cache miss cannot turn it into a failed
    // installation or cause the UI to retry the write.
    if state
        .workflow
        .workspace_query
        .cache_capability_for_recipe(
            &receipt.workflow_version_id,
            &receipt.recipe_id,
            receipt.checked.clone(),
        )
        .await
        .is_err()
    {
        tracing::warn!("workflow install: exact capability cache refresh deferred");
    }
}

#[tauri::command(rename_all = "camelCase")]
pub async fn workflow_install_package(
    app_handle: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<WorkflowPackageInstallView>, AppError> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    app_handle
        .dialog()
        .file()
        .add_filter("AI Studio Workflow Package", &["zip"])
        .pick_file(move |file| {
            let _ = tx.send(file);
        });
    let Some(file) = rx
        .await
        .map_err(|_| AppError::filesystem("工作流包选择对话框已关闭。"))?
    else {
        return Ok(None);
    };
    let path = file
        .into_path()
        .map_err(|_| AppError::filesystem("工作流包文件不可用。"))?;
    let package = state.workflow.files.read_archive(&path).await?;
    let result = state
        .workflow
        .lifecycle
        .install_package(package)
        .await
        .map_err(map_error)?;
    cache_install(&state, &result).await;
    Ok(Some(result))
}

#[tauri::command(rename_all = "camelCase")]
pub async fn workflow_recheck_installed_package(
    state: State<'_, AppState>,
    workflow_version_id: String,
    recipe_id: String,
) -> Result<WorkflowPackageInstallView, AppError> {
    let result = state
        .workflow
        .lifecycle
        .recheck_installed_package(&workflow_version_id, &recipe_id)
        .await
        .map_err(map_error)?;
    cache_install(&state, &result).await;
    Ok(result)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn workflow_export_package(
    app_handle: AppHandle,
    state: State<'_, AppState>,
    workflow_version_id: String,
) -> Result<Option<WorkflowExportView>, AppError> {
    let export = state
        .workflow
        .lifecycle
        .export_package(&workflow_version_id)
        .await
        .map_err(map_error)?;
    let file_name = export.file_name.clone();
    let Some(file) = app_handle
        .dialog()
        .file()
        .add_filter("AI Studio Workflow Package", &["zip"])
        .set_file_name(&file_name)
        .blocking_save_file()
    else {
        return Ok(None);
    };
    let path = file
        .into_path()
        .map_err(|_| AppError::filesystem("export destination is unavailable"))?;
    state
        .workflow
        .files
        .write_archive(&path, &export.bytes)
        .await?;
    Ok(Some(export))
}

#[tauri::command(rename_all = "camelCase")]
pub async fn workflow_import_package_backup(
    app_handle: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<WorkflowRestoreView>, AppError> {
    let Some(file) = app_handle
        .dialog()
        .file()
        .add_filter("AI Studio Workflow Package", &["zip"])
        .blocking_pick_file()
    else {
        return Ok(None);
    };
    let path = file
        .into_path()
        .map_err(|_| AppError::filesystem("workflow package source is unavailable"))?;
    let bytes = state.workflow.files.read_archive(&path).await?;
    state
        .workflow
        .lifecycle
        .restore_package(bytes)
        .await
        .map(Some)
        .map_err(map_error)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn workflow_clean_staging(
    state: State<'_, AppState>,
    staging_id: String,
) -> Result<(), AppError> {
    state
        .workflow
        .lifecycle
        .cleanup_staging(&staging_id)
        .await
        .map_err(map_error)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn workflow_inspect_deletion(
    state: State<'_, AppState>,
    workflow_version_id: String,
) -> Result<WorkflowDeletionInspection, AppError> {
    state
        .workflow
        .lifecycle
        .inspect_deletion(&workflow_version_id)
        .await
        .map_err(map_error)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn workflow_delete_version(
    state: State<'_, AppState>,
    workflow_version_id: String,
) -> Result<WorkflowDeletionResult, AppError> {
    state
        .workflow
        .lifecycle_coordinator
        .delete_version(&workflow_version_id)
        .await
        .map_err(map_coordinator_error)
}

/// W-20: delete exactly one non-current version of a workflow.
#[tauri::command(rename_all = "camelCase")]
pub async fn workflow_version_delete(
    state: State<'_, AppState>,
    workflow_id: String,
    version_id: String,
) -> Result<WorkflowDeletionResult, AppError> {
    state
        .workflow
        .lifecycle_coordinator
        .delete_workflow_version(&workflow_id, &version_id)
        .await
        .map_err(map_coordinator_error)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn workflow_delete_workflow(
    state: State<'_, AppState>,
    workflow_id: String,
) -> Result<Vec<WorkflowDeletionResult>, AppError> {
    state
        .workflow
        .lifecycle_coordinator
        .delete_workflow(&workflow_id)
        .await
        .map_err(map_coordinator_error)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn workflow_restore_version(
    state: State<'_, AppState>,
    workflow_version_id: String,
) -> Result<WorkflowRestoreResult, AppError> {
    state
        .workflow
        .lifecycle_coordinator
        .restore_version(&workflow_version_id)
        .await
        .map_err(map_coordinator_error)
}
