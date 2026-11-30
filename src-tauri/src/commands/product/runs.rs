use crate::{
    app_state::AppState,
    application::product::{
        error::ProductError,
        run_facade::{
            ProductRun, ProductRunFacade, RunDetailServices, RunList, RunListFilter, RunRef,
            RunResult, RunResultReviewRequest, RunRetryRequest,
        },
    },
};
use tauri::State;

fn runs(state: &AppState) -> ProductRunFacade {
    ProductRunFacade::new(
        state.production.queue.clone(),
        state.production.orchestrator.clone(),
        state.tasks.query.clone(),
    )
}

fn run_details(state: &AppState) -> RunDetailServices<'_> {
    RunDetailServices {
        history: &state.tasks.history,
        assets: &state.assets.query,
        artifacts: &state.assets.artifact,
        shots: &state.shots.shot,
    }
}

#[tauri::command(rename_all = "camelCase")]
pub async fn product_run_get(
    state: State<'_, AppState>,
    project_id: String,
    run_ref: RunRef,
) -> Result<ProductRun, ProductError> {
    #[cfg(feature = "native-acceptance-delay")]
    let probe = crate::native_acceptance::Probe::begin("product_run_get", &project_id, &run_ref.id);
    let result = async {
        runs(&state)
            .get_detail(&project_id, run_ref, &run_details(&state))
            .await
    }
    .await;
    #[cfg(feature = "native-acceptance-delay")]
    if let Some(probe) = probe {
        probe.finish().await;
    }
    result
}

#[tauri::command(rename_all = "camelCase")]
pub async fn product_run_results_get(
    state: State<'_, AppState>,
    project_id: String,
    run_ref: RunRef,
) -> Result<Vec<RunResult>, ProductError> {
    #[cfg(feature = "native-acceptance-delay")]
    let probe =
        crate::native_acceptance::Probe::begin("product_run_results_get", &project_id, &run_ref.id);
    let result = async {
        runs(&state)
            .results_get(&project_id, run_ref, &run_details(&state))
            .await
    }
    .await;
    #[cfg(feature = "native-acceptance-delay")]
    if let Some(probe) = probe {
        probe.finish().await;
    }
    result
}

#[tauri::command(rename_all = "camelCase")]
pub async fn product_run_result_review(
    state: State<'_, AppState>,
    project_id: String,
    request: RunResultReviewRequest,
) -> Result<(), ProductError> {
    runs(&state)
        .result_review(&project_id, request, &run_details(&state))
        .await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn product_run_result_review_reset(
    state: State<'_, AppState>,
    project_id: String,
    run_ref: RunRef,
    asset_id: String,
    expected_revision: i64,
) -> Result<(), ProductError> {
    runs(&state)
        .result_review_reset(
            &project_id,
            run_ref,
            &asset_id,
            expected_revision,
            &run_details(&state),
        )
        .await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn product_run_retry(
    state: State<'_, AppState>,
    project_id: String,
    request: RunRetryRequest,
) -> Result<ProductRun, ProductError> {
    runs(&state).retry(&project_id, request).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn product_run_list(
    state: State<'_, AppState>,
    project_id: String,
    filter: RunListFilter,
    cursor: Option<String>,
) -> Result<RunList, ProductError> {
    runs(&state)
        .list(&project_id, filter, cursor.as_deref())
        .await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn product_run_start(
    state: State<'_, AppState>,
    project_id: String,
    run_ref: RunRef,
) -> Result<ProductRun, ProductError> {
    let admission = state.production.admission.clone();
    runs(&state)
        .start(&project_id, run_ref, move |project, batch| async move {
            admission.start(&project, &batch).await.map_err(|error| {
                let mut result = ProductError::new(
                    "RUN_START_BLOCKED",
                    "当前无法启动，请检查运行环境和输入。",
                    Some("REVIEW_RUN"),
                );
                result.details.technical_details = Some(error.to_string());
                result
            })
        })
        .await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn product_run_pause(
    state: State<'_, AppState>,
    project_id: String,
    run_ref: RunRef,
) -> Result<ProductRun, ProductError> {
    runs(&state).pause(&project_id, run_ref).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn product_run_cancel(
    state: State<'_, AppState>,
    project_id: String,
    run_ref: RunRef,
) -> Result<ProductRun, ProductError> {
    let is_task = matches!(
        run_ref.source,
        crate::application::product::run_facade::RunSource::Task
    );
    let task_id = run_ref.id.clone();
    let run = runs(&state)
        .cancel(&project_id, run_ref.clone(), &state.tasks.cancellation)
        .await?;
    if !is_task || run.status != "RUNNING" && run.status != "QUEUED" {
        return Ok(run);
    }
    // Stale tasks (no live worker after a crash) are reconciled right away.
    let _ = state.tasks.recovery.reconcile_active().await;
    if let Ok(id) = crate::domain::TaskId::parse(task_id) {
        let _ = state
            .tasks
            .recovery
            .finalize_cancel_when_comfy_offline(&id)
            .await;
    }
    runs(&state).get(&project_id, run_ref).await
}

/// Deletes a finished run record: a task record is hidden, a queue batch
/// record is removed. Generated videos and library assets are always kept.
#[tauri::command]
pub async fn product_run_delete(
    state: State<'_, AppState>,
    project_id: String,
    run_ref: RunRef,
) -> Result<(), ProductError> {
    use crate::application::product::run_facade::RunSource;
    match run_ref.source {
        RunSource::Task => state
            .tasks
            .cancellation
            .hide_record(&project_id, &run_ref.id)
            .await
            .map_err(|error| match error {
                crate::application::task_cancellation_service::TaskCancellationError::NotCancellable { .. } => {
                    ProductError::new("RUN_DELETE_ACTIVE", "任务还没结束，请先取消再删除。", None)
                }
                other => ProductError::internal(other),
            }),
        RunSource::QueueBatch => state
            .production
            .queue
            .discard(&project_id, &run_ref.id)
            .await
            .map_err(|error| match error {
                crate::application::production_queue_service::ProductionQueueError::InvalidState(_) => {
                    ProductError::new("RUN_DELETE_ACTIVE", "队列里还有未结束的任务，请先取消再删除。", None)
                }
                other => ProductError::internal(other),
            }),
        RunSource::ProductionRun => Err(ProductError::new(
            "RUN_DELETE_UNSUPPORTED",
            "这类运行记录暂不支持删除。",
            None,
        )),
    }
}
