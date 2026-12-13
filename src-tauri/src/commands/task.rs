use crate::{
    app_state::AppState,
    application::ports::{TaskHistoryFilter, TaskHistoryQuery, TaskHistoryTimeFilter},
    application::production_queue_service::StartupTaskRecovery,
    application::task_cancellation_service::TaskCancellationError,
    application::task_history_service::{
        ReusableGenerationDraftView, TaskDetailView, TaskHistoryError, TaskHistoryPageView,
    },
    application::task_query_service::{TaskQueryError, TaskView},
    application::task_recovery_service::{RecoveryReport, TaskRecoveryError},
    error::AppError,
};
use tauri::State;

#[tauri::command(rename_all = "camelCase")]
pub async fn task_get(
    state: State<'_, AppState>,
    project_id: String,
    task_id: String,
) -> Result<TaskView, AppError> {
    super::validate_project_id(&project_id)?;
    let task = state
        .tasks
        .query
        .get(&project_id, &task_id)
        .await
        .map_err(map_query_error)?
        .ok_or_else(|| AppError::task_not_found(format!("task {task_id} was not found")))?;
    Ok(task)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn task_list_recent(
    state: State<'_, AppState>,
    project_id: String,
    limit: Option<u32>,
) -> Result<Vec<TaskView>, AppError> {
    super::validate_project_id(&project_id)?;
    state
        .tasks
        .query
        .list_recent_with_active(&project_id, limit.unwrap_or(10).min(50))
        .await
        .map_err(map_query_error)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn task_cancel(
    state: State<'_, AppState>,
    project_id: String,
    task_id: String,
) -> Result<TaskView, AppError> {
    super::validate_project_id(&project_id)?;
    let task = state
        .tasks
        .cancellation
        .request_cancel(&project_id, &task_id)
        .await
        .map_err(map_cancellation_error)?;
    // A task whose worker is gone (app restart, ComfyUI crash) is reconciled
    // now so it does not stay "cancelling" and keep the project's video lock.
    let task = if task.status == crate::domain::TaskStatus::CancelRequested {
        let _ = state.tasks.recovery.reconcile_task(&task.id, true).await;
        match state
            .tasks
            .recovery
            .finalize_cancel_when_comfy_offline(&task.id)
            .await
        {
            Ok(Some(current)) => current,
            _ => task,
        }
    } else {
        task
    };
    state.tasks.query.view(task).await.map_err(map_query_error)
}

/// Deletes (hides) a finished task record; videos and library assets are kept.
#[tauri::command(rename_all = "camelCase")]
pub async fn task_delete_record(
    state: State<'_, AppState>,
    project_id: String,
    task_id: String,
) -> Result<(), AppError> {
    super::validate_project_id(&project_id)?;
    state
        .tasks
        .cancellation
        .hide_record(&project_id, &task_id)
        .await
        .map_err(|error| match error {
            TaskCancellationError::NotCancellable { .. } => {
                AppError::invalid_input("任务还没结束，请先取消再删除。".to_owned())
            }
            other => map_cancellation_error(other),
        })
}

#[tauri::command]
pub fn task_startup_recovery_status(state: State<'_, AppState>) -> StartupTaskRecovery {
    state.production.queue.startup_task_report()
}

#[tauri::command]
pub async fn task_reconcile_active(state: State<'_, AppState>) -> Result<RecoveryReport, AppError> {
    if state.production.queue.startup_recovery_complete() {
        return state
            .tasks
            .recovery
            .reconcile_active()
            .await
            .map_err(map_recovery_error);
    }
    state.production.queue
        .ensure_startup_recovery(state.production.admission.clone())
        .await
        .map_err(|_| AppError::production_queue_recovery_failed(
            "生产队列启动恢复失败，排队中的生产不会自动继续。请点击「重新同步任务」，或到运行页手动启动。",
        ))
}

#[derive(Clone, Copy, Debug, serde::Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TaskHistoryFilterDto {
    All,
    Active,
    Succeeded,
    Failed,
    Cancelled,
}

impl From<TaskHistoryFilterDto> for TaskHistoryFilter {
    fn from(value: TaskHistoryFilterDto) -> Self {
        match value {
            TaskHistoryFilterDto::All => Self::All,
            TaskHistoryFilterDto::Active => Self::Active,
            TaskHistoryFilterDto::Succeeded => Self::Succeeded,
            TaskHistoryFilterDto::Failed => Self::Failed,
            TaskHistoryFilterDto::Cancelled => Self::Cancelled,
        }
    }
}

impl Default for TaskHistoryFilterDto {
    fn default() -> Self {
        Self::All
    }
}

#[derive(Clone, Copy, Debug, Default, serde::Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TaskHistoryTimeFilterDto {
    #[default]
    All,
    Today,
    Last7Days,
    Last30Days,
}

impl From<TaskHistoryTimeFilterDto> for TaskHistoryTimeFilter {
    fn from(value: TaskHistoryTimeFilterDto) -> Self {
        match value {
            TaskHistoryTimeFilterDto::All => Self::All,
            TaskHistoryTimeFilterDto::Today => Self::Today,
            TaskHistoryTimeFilterDto::Last7Days => Self::Last7Days,
            TaskHistoryTimeFilterDto::Last30Days => Self::Last30Days,
        }
    }
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskHistoryQueryDto {
    pub project_id: String,
    #[serde(default)]
    pub filter: TaskHistoryFilterDto,
    #[serde(default)]
    pub workflow_id: Option<String>,
    #[serde(default)]
    pub keyword: Option<String>,
    #[serde(default)]
    pub time_filter: TaskHistoryTimeFilterDto,
    #[serde(default)]
    pub cursor: Option<crate::application::pagination::PageCursor>,
    #[serde(default)]
    pub limit: Option<u32>,
}

#[tauri::command(rename_all = "camelCase")]
pub async fn task_history_page(
    state: State<'_, AppState>,
    query: TaskHistoryQueryDto,
) -> Result<TaskHistoryPageView, AppError> {
    super::validate_project_id(&query.project_id)?;
    state
        .tasks
        .history
        .list_page(TaskHistoryQuery {
            project_id: query.project_id,
            filter: query.filter.into(),
            workflow_id: query.workflow_id,
            keyword: query.keyword,
            time_filter: query.time_filter.into(),
            cursor: query.cursor,
            limit: query.limit.unwrap_or(30),
        })
        .await
        .map_err(map_history_error)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn task_get_detail(
    state: State<'_, AppState>,
    project_id: String,
    task_id: String,
) -> Result<TaskDetailView, AppError> {
    super::validate_project_id(&project_id)?;
    state
        .tasks
        .history
        .get_detail(&project_id, &task_id)
        .await
        .map_err(map_history_error)
}

#[tauri::command(rename_all = "camelCase")]
pub async fn task_get_reusable_draft(
    state: State<'_, AppState>,
    project_id: String,
    task_id: String,
) -> Result<ReusableGenerationDraftView, AppError> {
    super::validate_project_id(&project_id)?;
    state
        .tasks
        .history
        .get_reusable_draft(&project_id, &task_id)
        .await
        .map_err(map_history_error)
}

fn map_query_error(error: TaskQueryError) -> AppError {
    match error {
        TaskQueryError::InvalidProjectId(message) => AppError::invalid_input(message),
        TaskQueryError::InvalidTaskId(message) => AppError::invalid_input(message),
        TaskQueryError::Repository(error) => super::map_repository_error(&error),
    }
}

fn map_history_error(error: TaskHistoryError) -> AppError {
    match error {
        TaskHistoryError::InvalidProjectId => {
            AppError::invalid_input("INVALID_PROJECT_ID: project id must not be empty")
        }
        TaskHistoryError::InvalidTaskId(message) => AppError::invalid_input(message),
        TaskHistoryError::NotFound(task_id) => {
            AppError::task_not_found(format!("task {task_id} was not found"))
        }
        TaskHistoryError::DraftUnavailable(message) => {
            AppError::reusable_draft_unavailable(message)
        }
        TaskHistoryError::Repository(error) => super::map_repository_error(&error),
    }
}

fn map_cancellation_error(error: TaskCancellationError) -> AppError {
    match error {
        TaskCancellationError::InvalidProjectId(message) => AppError::invalid_input(message),
        TaskCancellationError::InvalidTaskId(message) => AppError::invalid_input(message),
        TaskCancellationError::NotFound(task_id) => {
            AppError::task_not_found(format!("task {task_id} was not found"))
        }
        TaskCancellationError::NotCancellable { task_id, status } => {
            AppError::task_not_cancellable(format!(
                "task {task_id} cannot be cancelled from {}",
                status.as_str()
            ))
        }
        TaskCancellationError::Repository(error) => super::map_repository_error(&error),
        TaskCancellationError::Domain(error) => AppError::invalid_input(error.to_string()),
    }
}

fn map_recovery_error(error: TaskRecoveryError) -> AppError {
    match error {
        TaskRecoveryError::Repository(error) => super::map_repository_error(&error),
        TaskRecoveryError::Domain(error) => AppError::invalid_input(error.to_string()),
        TaskRecoveryError::Unresolved(message)
        | TaskRecoveryError::OutputCollection(message)
        | TaskRecoveryError::AssetImport(message) => AppError::internal(message),
    }
}
