use super::{map_repository_error, validate_project_id};
use crate::{
    app_state::AppState,
    application::{
        generation_input_preparer::GenerationInputValue,
        production_queue_service::{
            CreateDirectGenerationRequest, CreateProductionBatchItem, ExecutionType,
        },
        shot_service::{
            ShotGenerationRequest, ShotServiceError, ShotStageConfigRequest, ShotUpdateRequest,
            ShotView,
        },
    },
    domain::ShotStage,
    error::AppError,
};
use serde::Deserialize;
use std::collections::BTreeMap;
use tauri::State;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VideoInputsSaveRequest {
    pub scope: crate::application::ports::ShotVideoInputScope,
    pub expected: Option<crate::application::ports::ShotVideoInputToken>,
    pub inputs: Vec<crate::application::ports::ShotVideoInputAsset>,
}

#[tauri::command(rename_all = "camelCase")]
pub async fn shot_video_inputs_get(
    state: State<'_, AppState>,
    scope: crate::application::ports::ShotVideoInputScope,
) -> Result<Option<crate::application::ports::ShotVideoInputSet>, AppError> {
    validate_project_id(&scope.project_id)?;
    state
        .shots
        .video_inputs
        .get(&scope)
        .await
        .map_err(map_video_input_error)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn shot_video_inputs_save(
    state: State<'_, AppState>,
    request: VideoInputsSaveRequest,
) -> Result<crate::application::ports::ShotVideoInputSet, AppError> {
    validate_project_id(&request.scope.project_id)?;
    state
        .shots
        .video_inputs
        .save(&request.scope, request.expected.as_ref(), &request.inputs)
        .await
        .map_err(map_video_input_error)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn shot_video_inputs_assets(
    state: State<'_, AppState>,
    scope: crate::application::ports::ShotVideoInputScope,
) -> Result<Vec<crate::application::product::video_inputs::InputAsset>, AppError> {
    validate_project_id(&scope.project_id)?;
    let set = state
        .shots
        .video_inputs
        .get(&scope)
        .await
        .map_err(map_video_input_error)?;
    let inputs = set
        .as_ref()
        .map(|s| s.inputs.as_slice())
        .unwrap_or_default();
    Ok(state
        .shots
        .video_inputs
        .available_assets(&scope.project_id, inputs)
        .await
        .map_err(map_video_input_error)?
        .into_iter()
        .map(crate::application::product::video_inputs::InputAsset::from)
        .collect())
}

fn map_video_input_error(
    error: crate::application::shot_video_input_service::ShotVideoInputError,
) -> AppError {
    use crate::application::shot_video_input_service::ShotVideoInputError;
    match error {
        ShotVideoInputError::Conflict => AppError::shot_video_input_conflict(error.to_string()),
        ShotVideoInputError::Invalid(message) => AppError::invalid_input(message),
        ShotVideoInputError::Combination => AppError::invalid_input(error.to_string()),
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShotUpdateRequestDto {
    pub project_id: String,
    pub shot_id: String,
    pub name: String,
    pub prompt_text: String,
    pub prompt_entry_id: Option<String>,
    pub prompt_version_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShotReorderRequestDto {
    pub project_id: String,
    pub ordered_ids: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShotStageConfigRequestDto {
    pub project_id: String,
    pub shot_id: String,
    pub stage: String,
    pub workflow_version_id: String,
    pub recipe_id: String,
    pub values: BTreeMap<String, super::generation::InputValueDto>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShotReferencesReplaceRequestDto {
    pub project_id: String,
    pub shot_id: String,
    pub stage: String,
    pub asset_ids: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShotResultSelectRequestDto {
    pub project_id: String,
    pub shot_id: String,
    pub stage: String,
    pub asset_id: String,
    #[serde(default)]
    pub from_linked_task: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShotGenerateRequestDto {
    pub project_id: String,
    pub shot_id: String,
    pub stage: String,
    #[serde(default)]
    pub values: BTreeMap<String, super::generation::InputValueDto>,
    pub retry_task_id: Option<String>,
    #[serde(default)]
    pub submission_idempotency_key: Option<String>,
}

#[tauri::command]
pub async fn shot_list(
    state: State<'_, AppState>,
    project_id: String,
) -> Result<Vec<ShotView>, AppError> {
    validate_project_id(&project_id)?;
    state
        .shots
        .shot
        .list(&project_id)
        .await
        .map_err(map_shot_error)
}

#[tauri::command]
pub async fn shot_get(
    state: State<'_, AppState>,
    project_id: String,
    shot_id: String,
) -> Result<ShotView, AppError> {
    validate_project_id(&project_id)?;
    state
        .shots
        .shot
        .get(&project_id, &shot_id)
        .await
        .map_err(map_shot_error)
}

#[tauri::command]
pub async fn shot_create(
    state: State<'_, AppState>,
    project_id: String,
) -> Result<ShotView, AppError> {
    validate_project_id(&project_id)?;
    state
        .shots
        .shot
        .create(&project_id)
        .await
        .map_err(map_shot_error)
}

#[tauri::command]
pub async fn shot_update(
    state: State<'_, AppState>,
    request: ShotUpdateRequestDto,
) -> Result<ShotView, AppError> {
    state
        .shots
        .shot
        .update(ShotUpdateRequest {
            project_id: request.project_id,
            shot_id: request.shot_id,
            name: request.name,
            prompt_text: request.prompt_text,
            prompt_entry_id: request.prompt_entry_id,
            prompt_version_id: request.prompt_version_id,
        })
        .await
        .map_err(map_shot_error)
}

#[tauri::command]
pub async fn shot_delete(
    state: State<'_, AppState>,
    project_id: String,
    shot_id: String,
) -> Result<(), AppError> {
    validate_project_id(&project_id)?;
    state
        .shots
        .shot
        .delete(&project_id, &shot_id)
        .await
        .map_err(map_shot_error)
}

#[tauri::command]
pub async fn shot_reorder(
    state: State<'_, AppState>,
    request: ShotReorderRequestDto,
) -> Result<Vec<ShotView>, AppError> {
    state
        .shots
        .shot
        .reorder(&request.project_id, request.ordered_ids)
        .await
        .map_err(map_shot_error)
}

#[tauri::command]
pub async fn shot_stage_config_set(
    state: State<'_, AppState>,
    request: ShotStageConfigRequestDto,
) -> Result<ShotView, AppError> {
    let stage = parse_stage(&request.stage)?;
    let values = into_values(request.values)?;
    state
        .shots
        .shot
        .set_stage_config(ShotStageConfigRequest {
            project_id: request.project_id,
            shot_id: request.shot_id,
            stage,
            workflow_version_id: request.workflow_version_id,
            recipe_id: request.recipe_id,
            values,
        })
        .await
        .map_err(map_shot_error)
}

#[tauri::command]
pub async fn shot_references_replace(
    state: State<'_, AppState>,
    request: ShotReferencesReplaceRequestDto,
) -> Result<ShotView, AppError> {
    let stage = parse_stage(&request.stage)?;
    state
        .shots
        .shot
        .replace_references(
            &request.project_id,
            &request.shot_id,
            stage,
            request.asset_ids,
        )
        .await
        .map_err(map_shot_error)
}

#[tauri::command]
pub async fn shot_result_select(
    state: State<'_, AppState>,
    request: ShotResultSelectRequestDto,
) -> Result<ShotView, AppError> {
    let stage = parse_stage(&request.stage)?;
    state
        .shots
        .shot
        .select_result(
            &request.project_id,
            &request.shot_id,
            stage,
            &request.asset_id,
            request.from_linked_task,
        )
        .await
        .map_err(map_shot_error)
}

#[tauri::command]
pub async fn shot_generate(
    state: State<'_, AppState>,
    request: ShotGenerateRequestDto,
) -> Result<super::production_queue::ProductionBatchDetailView, AppError> {
    let stage = parse_stage(&request.stage)?;
    let values = into_values(request.values)?;
    let _admission = state
        .production
        .queue
        .acquire_interactive_admission()
        .await
        .map_err(super::production_queue::map_queue_error)?;
    let prepared = state
        .shots
        .shot
        .prepare_generation_submission(ShotGenerationRequest {
            project_id: request.project_id,
            shot_id: request.shot_id,
            stage,
            values,
            retry_task_id: request.retry_task_id,
            submission_idempotency_key: request.submission_idempotency_key,
        })
        .await
        .map_err(map_shot_error)?;
    state
        .production
        .queue
        .create_direct_generation(CreateDirectGenerationRequest {
            project_id: prepared.project_id,
            name: "Shot generation".to_owned(),
            continue_on_failure: true,
            item: CreateProductionBatchItem {
                workflow_version_id: prepared.workflow_version_id,
                recipe_id: prepared.recipe_id,
                values: prepared.values,
            },
            shot_id: Some(prepared.shot_id),
            stage: Some(prepared.stage.as_str().to_owned()),
            prompt_version_id: None,
            model_version_id: None,
            tool_instance_id: None,
            tool_version_id: None,
            execution_type: ExecutionType::Direct,
            submission_idempotency_key: prepared.submission_idempotency_key,
            parent_task_id: prepared.parent_task_id,
            execution_input_sources: None,
        })
        .await
        .map(Into::into)
        .map_err(super::production_queue::map_queue_error)
}

fn parse_stage(value: &str) -> Result<ShotStage, AppError> {
    ShotStage::try_from_str(value).map_err(|error| AppError::invalid_input(error.to_string()))
}

fn into_values(
    values: BTreeMap<String, super::generation::InputValueDto>,
) -> Result<BTreeMap<String, GenerationInputValue>, AppError> {
    values
        .into_iter()
        .map(|(key, value)| {
            Ok((
                key.clone(),
                super::generation::input_value_into_application(value, &key)?,
            ))
        })
        .collect()
}

fn map_shot_error(error: ShotServiceError) -> AppError {
    match error {
        ShotServiceError::InvalidInput(message) => AppError::invalid_input(message),
        ShotServiceError::NotFound(id) => AppError::database(format!("shot {id} was not found")),
        ShotServiceError::ResultRejected => AppError::invalid_input("此结果已退回，不能选用"),
        ShotServiceError::Repository(error) => map_repository_error(&error),
        ShotServiceError::TaskView(message) => AppError::internal(message),
    }
}
