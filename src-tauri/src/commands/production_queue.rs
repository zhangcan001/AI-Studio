use crate::{
    app_state::AppState,
    application::production_queue_service::{
        CreateDirectGenerationRequest, CreateProductionBatchItem, CreateProductionBatchRequest,
        ExecutionSummary, ExecutionType, ProductionAdmissionView, ProductionPartialResumeEntry,
        ProductionPartialResumePlan, ProductionPartialResumeResult, ProductionQueueError,
        ProductionQueueOverview,
    },
    application::production_start_admission_service::ProductionStartAdmissionError,
    domain::{ProductionBatch, ProductionBatchDetail, ProductionBatchItem},
    error::AppError,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use tauri::State;

use super::generation::InputValueDto;

fn default_continue_on_failure() -> bool {
    true
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProductionQueueCreateRequest {
    pub project_id: String,
    pub name: String,
    #[serde(default = "default_continue_on_failure")]
    pub continue_on_failure: bool,
    pub items: Vec<ProductionQueueCreateItemRequest>,
    /// When true, the one item is a direct-entry request that is prepared in
    /// the existing queue and remains waiting until Queue Start is clicked.
    #[serde(default)]
    pub direct: bool,
    #[serde(default)]
    pub shot_id: Option<String>,
    #[serde(default)]
    pub stage: Option<String>,
    #[serde(default)]
    pub prompt_version_id: Option<String>,
    #[serde(default)]
    pub model_version_id: Option<String>,
    #[serde(default)]
    pub tool_instance_id: Option<String>,
    #[serde(default)]
    pub tool_version_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProductionQueueCreateItemRequest {
    pub workflow_version_id: String,
    pub recipe_id: String,
    pub values: BTreeMap<String, InputValueDto>,
}

impl ProductionQueueCreateItemRequest {
    fn into_application(self) -> Result<CreateProductionBatchItem, AppError> {
        let values = self
            .values
            .into_iter()
            .map(|(key, value)| Ok((key.clone(), value.into_application(&key)?)))
            .collect::<Result<BTreeMap<_, _>, AppError>>()?;
        Ok(CreateProductionBatchItem {
            workflow_version_id: self.workflow_version_id,
            recipe_id: self.recipe_id,
            values,
        })
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProductionBatchSummaryView {
    pub id: String,
    pub project_id: String,
    pub name: String,
    pub status: String,
    pub continue_on_failure: bool,
    pub archived_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProductionBatchItemView {
    pub id: String,
    pub ordinal: u32,
    pub workflow_version_id: String,
    pub recipe_id: String,
    pub status: String,
    pub task_id: Option<String>,
    pub retry_of_item_id: Option<String>,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
    pub prompt_text: Option<String>,
    pub seed: Option<String>,
    pub input_asset_ids: Vec<String>,
    pub execution_summary: Option<ExecutionSummary>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProductionBatchDetailView {
    #[serde(flatten)]
    pub batch: ProductionBatchSummaryView,
    pub total: usize,
    pub pending: usize,
    pub running: usize,
    pub succeeded: usize,
    pub failed: usize,
    pub cancelled: usize,
    pub skipped: usize,
    pub items: Vec<ProductionBatchItemView>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProductionQueueOverviewView {
    pub total_queues: usize,
    pub running_queues: usize,
    pub paused_queues: usize,
    pub completed_queues: usize,
    pub archived_queues: usize,
    pub total_items: usize,
    pub pending_items: usize,
    pub active_items: usize,
    pub succeeded_items: usize,
    pub failed_items: usize,
    pub cancelled_items: usize,
    pub skipped_items: usize,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProductionAdmissionStatusView {
    pub busy: bool,
    pub batch_id: Option<String>,
    pub project_id: Option<String>,
    pub batch_name: Option<String>,
    pub active_task_id: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProductionPartialResumeEntryView {
    pub root_item_id: String,
    pub leaf_item_id: String,
    pub ordinal: u32,
    pub attempt_count: usize,
    pub status: String,
    pub task_id: Option<String>,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
    pub eligibility: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProductionPartialResumePlanView {
    pub batch_id: String,
    pub logical_total: usize,
    pub attempt_total: usize,
    pub resolved: usize,
    pub auto_resumable: usize,
    pub review_required: usize,
    pub pending: usize,
    pub active: usize,
    pub can_resume: bool,
    pub entries: Vec<ProductionPartialResumeEntryView>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProductionPartialResumeResultView {
    pub detail: ProductionBatchDetailView,
    pub requested_count: usize,
    pub created_count: usize,
    pub already_prepared_count: usize,
    pub created_item_ids: Vec<String>,
    pub existing_retry_item_ids: Vec<String>,
}

#[tauri::command]
pub async fn production_queue_create(
    state: State<'_, AppState>,
    request: ProductionQueueCreateRequest,
) -> Result<ProductionBatchDetailView, AppError> {
    let ProductionQueueCreateRequest {
        project_id,
        name,
        continue_on_failure,
        items: requested_items,
        direct,
        shot_id,
        stage,
        prompt_version_id,
        model_version_id,
        tool_instance_id,
        tool_version_id,
    } = request;
    let items = requested_items
        .into_iter()
        .map(ProductionQueueCreateItemRequest::into_application)
        .collect::<Result<Vec<_>, _>>()?;
    let direct_requested = direct
        || shot_id.is_some()
        || stage.is_some()
        || prompt_version_id.is_some()
        || model_version_id.is_some()
        || tool_instance_id.is_some()
        || tool_version_id.is_some();
    let detail = if direct_requested {
        if items.len() != 1 {
            return Err(AppError::invalid_input(
                "direct generation requires exactly one queue item",
            ));
        }
        let item = items
            .into_iter()
            .next()
            .expect("direct generation item count was validated");
        state
            .production
            .queue
            .create_direct_generation(CreateDirectGenerationRequest {
                project_id,
                name,
                continue_on_failure,
                item,
                shot_id,
                stage,
                prompt_version_id,
                model_version_id,
                tool_instance_id,
                tool_version_id,
                execution_type: ExecutionType::Direct,
                submission_idempotency_key: None,
                parent_task_id: None,
                execution_input_sources: None,
            })
            .await
            .map_err(map_queue_error)?
    } else {
        state
            .production
            .queue
            .create(CreateProductionBatchRequest {
                project_id,
                name,
                continue_on_failure,
                items,
            })
            .await
            .map_err(map_queue_error)?
    };
    Ok(detail.into())
}

#[tauri::command]
pub async fn production_queue_list(
    state: State<'_, AppState>,
    project_id: String,
) -> Result<Vec<ProductionBatchSummaryView>, AppError> {
    state
        .production
        .queue
        .list(&project_id)
        .await
        .map(|batches| batches.into_iter().map(Into::into).collect())
        .map_err(map_queue_error)
}

#[tauri::command]
pub async fn production_queue_overview(
    state: State<'_, AppState>,
    project_id: String,
) -> Result<ProductionQueueOverviewView, AppError> {
    state
        .production
        .queue
        .overview(&project_id)
        .await
        .map(Into::into)
        .map_err(map_queue_error)
}

#[tauri::command]
pub async fn production_queue_admission_status(
    state: State<'_, AppState>,
) -> Result<ProductionAdmissionStatusView, AppError> {
    state
        .production
        .queue
        .admission_status()
        .await
        .map(Into::into)
        .map_err(map_queue_error)
}

#[tauri::command]
pub async fn production_queue_get(
    state: State<'_, AppState>,
    project_id: String,
    batch_id: String,
) -> Result<ProductionBatchDetailView, AppError> {
    state
        .production
        .queue
        .get(&project_id, &batch_id)
        .await
        .map(Into::into)
        .map_err(map_queue_error)
}

#[tauri::command]
pub async fn production_queue_execution_summary_for_task(
    state: State<'_, AppState>,
    project_id: String,
    task_id: String,
) -> Result<Option<crate::application::production_queue_service::ExecutionSummary>, AppError> {
    state
        .production
        .queue
        .execution_summary_for_task(&project_id, &task_id)
        .await
        .map_err(map_queue_error)
}

#[tauri::command]
pub async fn production_queue_start(
    state: State<'_, AppState>,
    project_id: String,
    batch_id: String,
) -> Result<ProductionBatchDetailView, AppError> {
    state
        .production
        .admission
        .request_start(&project_id, &batch_id)
        .await
        .map_err(map_start_admission_error)?;
    production_queue_get(state, project_id, batch_id).await
}

#[tauri::command]
pub async fn production_queue_pause(
    state: State<'_, AppState>,
    project_id: String,
    batch_id: String,
) -> Result<ProductionBatchDetailView, AppError> {
    state
        .production
        .queue
        .pause(&project_id, &batch_id)
        .await
        .map_err(map_queue_error)?;
    production_queue_get(state, project_id, batch_id).await
}

#[tauri::command]
pub async fn production_queue_cancel_pending(
    state: State<'_, AppState>,
    project_id: String,
    batch_id: String,
) -> Result<ProductionBatchDetailView, AppError> {
    state
        .production
        .queue
        .cancel_pending(&project_id, &batch_id)
        .await
        .map(Into::into)
        .map_err(map_queue_error)
}

#[tauri::command]
pub async fn production_queue_archive(
    state: State<'_, AppState>,
    project_id: String,
    batch_id: String,
) -> Result<ProductionBatchDetailView, AppError> {
    state
        .production
        .queue
        .archive(&project_id, &batch_id)
        .await
        .map_err(map_queue_error)?;
    production_queue_get(state, project_id, batch_id).await
}

#[tauri::command]
pub async fn production_queue_restore(
    state: State<'_, AppState>,
    project_id: String,
    batch_id: String,
) -> Result<ProductionBatchDetailView, AppError> {
    state
        .production
        .queue
        .restore(&project_id, &batch_id)
        .await
        .map_err(map_queue_error)?;
    production_queue_get(state, project_id, batch_id).await
}

#[tauri::command]
pub async fn production_queue_delete(
    state: State<'_, AppState>,
    project_id: String,
    batch_id: String,
) -> Result<(), AppError> {
    state
        .production
        .queue
        .delete(&project_id, &batch_id)
        .await
        .map_err(map_queue_error)
}

#[tauri::command]
pub async fn production_queue_cancel_item(
    state: State<'_, AppState>,
    project_id: String,
    batch_id: String,
    item_id: String,
) -> Result<ProductionBatchDetailView, AppError> {
    state
        .production
        .queue
        .cancel_item(&project_id, &batch_id, &item_id)
        .await
        .map(Into::into)
        .map_err(map_queue_error)
}

#[tauri::command]
pub async fn production_queue_cancel_batch(
    state: State<'_, AppState>,
    project_id: String,
    batch_id: String,
) -> Result<ProductionBatchDetailView, AppError> {
    state
        .production
        .queue
        .cancel_batch(&project_id, &batch_id)
        .await
        .map(Into::into)
        .map_err(map_queue_error)
}

#[tauri::command]
pub async fn production_queue_delete_item(
    state: State<'_, AppState>,
    project_id: String,
    batch_id: String,
    item_id: String,
) -> Result<ProductionBatchDetailView, AppError> {
    state
        .production
        .queue
        .delete_item(&project_id, &batch_id, &item_id)
        .await
        .map(Into::into)
        .map_err(map_queue_error)
}

#[tauri::command]
pub async fn production_queue_discard(
    state: State<'_, AppState>,
    project_id: String,
    batch_id: String,
) -> Result<(), AppError> {
    state
        .production
        .queue
        .discard(&project_id, &batch_id)
        .await
        .map_err(map_queue_error)
}

#[tauri::command]
pub async fn production_queue_skip_item(
    state: State<'_, AppState>,
    project_id: String,
    batch_id: String,
    item_id: String,
) -> Result<ProductionBatchDetailView, AppError> {
    state
        .production
        .queue
        .skip_item(&project_id, &batch_id, &item_id)
        .await
        .map(Into::into)
        .map_err(map_queue_error)
}

#[tauri::command]
pub async fn production_queue_requeue_item(
    state: State<'_, AppState>,
    project_id: String,
    batch_id: String,
    item_id: String,
) -> Result<ProductionBatchDetailView, AppError> {
    state
        .production
        .queue
        .requeue_item(&project_id, &batch_id, &item_id)
        .await
        .map(Into::into)
        .map_err(map_queue_error)
}

#[tauri::command]
pub async fn production_queue_requeue_item_by_item(
    state: State<'_, AppState>,
    project_id: String,
    item_id: String,
) -> Result<ProductionBatchDetailView, AppError> {
    state
        .production
        .queue
        .requeue_item_by_item(&project_id, &item_id)
        .await
        .map(Into::into)
        .map_err(map_queue_error)
}

#[tauri::command]
pub async fn production_queue_partial_resume_plan(
    state: State<'_, AppState>,
    project_id: String,
    batch_id: String,
) -> Result<ProductionPartialResumePlanView, AppError> {
    state
        .production
        .queue
        .partial_resume_plan(&project_id, &batch_id)
        .await
        .map(Into::into)
        .map_err(map_queue_error)
}

#[tauri::command]
pub async fn production_queue_partial_resume(
    state: State<'_, AppState>,
    project_id: String,
    batch_id: String,
    selected_leaf_item_ids: Vec<String>,
) -> Result<ProductionPartialResumeResultView, AppError> {
    state
        .production
        .queue
        .partial_resume(&project_id, &batch_id, &selected_leaf_item_ids)
        .await
        .map(Into::into)
        .map_err(map_queue_error)
}

impl From<ProductionBatch> for ProductionBatchSummaryView {
    fn from(batch: ProductionBatch) -> Self {
        Self {
            id: batch.id.as_str().to_owned(),
            project_id: batch.project_id,
            name: batch.name,
            status: batch.status.as_str().to_owned(),
            continue_on_failure: batch.continue_on_failure,
            archived_at: batch.archived_at.map(|value| value.to_rfc3339()),
            created_at: batch.created_at.to_rfc3339(),
            updated_at: batch.updated_at.to_rfc3339(),
        }
    }
}

impl From<ProductionBatchItem> for ProductionBatchItemView {
    fn from(item: ProductionBatchItem) -> Self {
        let prompt_text = item_prompt_text(&item.values_json);
        let seed = item_seed(&item.values_json);
        let input_asset_ids = item_input_asset_ids(&item.values_json);
        Self {
            id: item.id.as_str().to_owned(),
            ordinal: item.ordinal,
            workflow_version_id: item.workflow_version_id,
            recipe_id: item.recipe_id,
            status: item.status.as_str().to_owned(),
            task_id: item.task_id,
            retry_of_item_id: item.retry_of_item_id,
            error_code: item.error_code,
            error_message: item.error_message,
            prompt_text,
            seed,
            input_asset_ids,
            execution_summary:
                crate::application::production_queue_service::execution_summary_from_json(
                    &item.values_json,
                ),
            created_at: item.created_at.to_rfc3339(),
            updated_at: item.updated_at.to_rfc3339(),
        }
    }
}

fn item_input_asset_ids(values: &serde_json::Value) -> Vec<String> {
    let mut ids = Vec::new();
    let mut seen = HashSet::new();
    let Some(fields) = values.as_object() else {
        return ids;
    };
    for value in fields.values() {
        match value.get("type").and_then(serde_json::Value::as_str) {
            Some("image_asset") => {
                if let Some(id) = value.get("assetId").and_then(serde_json::Value::as_str) {
                    if !id.is_empty() && seen.insert(id.to_owned()) {
                        ids.push(id.to_owned());
                    }
                }
            }
            Some("image_assets") => {
                if let Some(asset_ids) = value.get("assetIds").and_then(serde_json::Value::as_array)
                {
                    for id in asset_ids.iter().filter_map(serde_json::Value::as_str) {
                        if !id.is_empty() && seen.insert(id.to_owned()) {
                            ids.push(id.to_owned());
                        }
                    }
                }
            }
            _ => {}
        }
    }
    ids
}

fn item_prompt_text(values: &serde_json::Value) -> Option<String> {
    values
        .as_object()?
        .iter()
        .find(|(key, value)| {
            key.to_ascii_lowercase().contains("prompt")
                && value.get("type").and_then(serde_json::Value::as_str) == Some("string")
        })
        .and_then(|(_, value)| value.get("value").and_then(serde_json::Value::as_str))
        .map(ToOwned::to_owned)
}

fn item_seed(values: &serde_json::Value) -> Option<String> {
    values
        .as_object()?
        .values()
        .find(|value| value.get("type").and_then(serde_json::Value::as_str) == Some("seed_fixed"))
        .and_then(|value| value.get("value").and_then(serde_json::Value::as_str))
        .map(ToOwned::to_owned)
}

impl From<ProductionBatchDetail> for ProductionBatchDetailView {
    fn from(detail: ProductionBatchDetail) -> Self {
        let mut pending = 0;
        let mut running = 0;
        let mut succeeded = 0;
        let mut failed = 0;
        let mut cancelled = 0;
        let mut skipped = 0;
        for item in &detail.items {
            match item.status.as_str() {
                "PENDING" => pending += 1,
                "DISPATCHING" | "DISPATCHED" => running += 1,
                "SUCCEEDED" => succeeded += 1,
                "FAILED" => failed += 1,
                "CANCELLED" => cancelled += 1,
                "SKIPPED" => skipped += 1,
                _ => {}
            }
        }
        Self {
            batch: detail.batch.into(),
            total: detail.items.len(),
            pending,
            running,
            succeeded,
            failed,
            cancelled,
            skipped,
            items: detail.items.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<ProductionQueueOverview> for ProductionQueueOverviewView {
    fn from(overview: ProductionQueueOverview) -> Self {
        Self {
            total_queues: overview.total_queues,
            running_queues: overview.running_queues,
            paused_queues: overview.paused_queues,
            completed_queues: overview.completed_queues,
            archived_queues: overview.archived_queues,
            total_items: overview.total_items,
            pending_items: overview.pending_items,
            active_items: overview.active_items,
            succeeded_items: overview.succeeded_items,
            failed_items: overview.failed_items,
            cancelled_items: overview.cancelled_items,
            skipped_items: overview.skipped_items,
        }
    }
}

impl From<ProductionAdmissionView> for ProductionAdmissionStatusView {
    fn from(admission: ProductionAdmissionView) -> Self {
        Self {
            busy: admission.busy,
            batch_id: admission.batch_id,
            project_id: admission.project_id,
            batch_name: admission.batch_name,
            active_task_id: admission.active_task_id,
        }
    }
}

impl From<ProductionPartialResumeEntry> for ProductionPartialResumeEntryView {
    fn from(entry: ProductionPartialResumeEntry) -> Self {
        Self {
            root_item_id: entry.root_item_id,
            leaf_item_id: entry.leaf_item_id,
            ordinal: entry.ordinal,
            attempt_count: entry.attempt_count,
            status: entry.status,
            task_id: entry.task_id,
            error_code: entry.error_code,
            error_message: entry.error_message,
            eligibility: entry.eligibility,
        }
    }
}

impl From<ProductionPartialResumePlan> for ProductionPartialResumePlanView {
    fn from(plan: ProductionPartialResumePlan) -> Self {
        Self {
            batch_id: plan.batch_id,
            logical_total: plan.logical_total,
            attempt_total: plan.attempt_total,
            resolved: plan.resolved,
            auto_resumable: plan.auto_resumable,
            review_required: plan.review_required,
            pending: plan.pending,
            active: plan.active,
            can_resume: plan.can_resume,
            entries: plan.entries.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<ProductionPartialResumeResult> for ProductionPartialResumeResultView {
    fn from(result: ProductionPartialResumeResult) -> Self {
        Self {
            detail: result.detail.into(),
            requested_count: result.requested_count,
            created_count: result.created_count,
            already_prepared_count: result.already_prepared_count,
            created_item_ids: result.created_item_ids,
            existing_retry_item_ids: result.existing_retry_item_ids,
        }
    }
}

pub(crate) fn map_queue_error(error: ProductionQueueError) -> AppError {
    match error {
        ProductionQueueError::InvalidInput(message)
        | ProductionQueueError::InvalidState(message) => AppError::invalid_input(message),
        ProductionQueueError::Busy(admission) => AppError::production_queue_busy(
            "A production queue is already running. Pause or finish it before starting another queue.",
            serde_json::json!({
                "batchId": admission.batch_id,
                "projectId": admission.project_id,
                "name": admission.batch_name,
                "activeTaskId": admission.active_task_id,
            }),
        ),
        ProductionQueueError::DeleteConflict => AppError::invalid_input(error.to_string()),
        ProductionQueueError::NotFound(message) => AppError::invalid_input(message),
        ProductionQueueError::Repository(error) => super::map_repository_error(&error),
    }
}

pub(crate) fn map_start_admission_error(error: ProductionStartAdmissionError) -> AppError {
    match error {
        ProductionStartAdmissionError::Queue(error) => map_queue_error(error),
        ProductionStartAdmissionError::Runtime(failure) => {
            let message = failure.to_string();
            AppError::production_start_admission_blocked(
                "Production batch runtime admission failed",
                serde_json::json!({
                    "code": failure.code,
                    "workflowVersionId": failure.workflow_version_id,
                    "recipeId": failure.recipe_id,
                    "reason": failure.reason,
                    "missingNodes": failure.missing_nodes,
                    "batchIssues": failure.batch_issues,
                    "message": message,
                }),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::item_input_asset_ids;
    use serde_json::json;

    #[test]
    fn batch_item_asset_summary_exposes_only_unique_image_ids() {
        let values = json!({
            "reference": { "type": "image_asset", "assetId": "ast_one" },
            "frames": { "type": "image_assets", "assetIds": ["ast_one", "ast_two", ""] },
            "video": { "type": "video_asset", "assetId": "ast_video" },
            "privatePath": "C:/private/file.png"
        });

        assert_eq!(item_input_asset_ids(&values), vec!["ast_one", "ast_two"]);
    }
}
