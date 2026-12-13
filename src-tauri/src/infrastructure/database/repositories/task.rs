use super::{
    format_datetime, i64_to_u64, insert_event, map_domain_error, map_sqlx_error, parse_datetime,
    parse_json, parse_optional_datetime, serialize_json,
};
use crate::application::ports::{RepositoryError, TaskDiagnosticFacts, TaskRepository};
use crate::domain::{
    NewTaskEvent, RuntimeProvenance, StoredTaskEvent, Task, TaskError, TaskEventType, TaskId,
    TaskProgress, TaskStatus, TaskTelemetry,
};
use async_trait::async_trait;
use sqlx::SqlitePool;

#[derive(Clone)]
pub struct SqliteTaskRepository {
    pool: SqlitePool,
}

impl SqliteTaskRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl TaskRepository for SqliteTaskRepository {
    async fn list_recent_diagnostic_facts(
        &self,
        project_id: &str,
        limit: u32,
    ) -> Result<Vec<TaskDiagnosticFacts>, RepositoryError> {
        let rows = sqlx::query_as::<_, DiagnosticTaskRow>(&format!("{DIAGNOSTIC_TASK_SELECT} WHERE project_id = ? ORDER BY created_at DESC, id DESC LIMIT ?"))
            .bind(project_id).bind(i64::from(limit.clamp(1, 50)))
            .fetch_all(&self.pool).await.map_err(map_sqlx_error)?;
        rows.into_iter()
            .map(DiagnosticTaskRow::into_facts)
            .collect()
    }

    async fn find_diagnostic_facts(
        &self,
        project_id: &str,
        task_id: &TaskId,
    ) -> Result<Option<TaskDiagnosticFacts>, RepositoryError> {
        sqlx::query_as::<_, DiagnosticTaskRow>(&format!(
            "{DIAGNOSTIC_TASK_SELECT} WHERE project_id = ? AND id = ?"
        ))
        .bind(project_id)
        .bind(task_id.as_str())
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx_error)?
        .map(DiagnosticTaskRow::into_facts)
        .transpose()
    }
    async fn create(
        &self,
        task: &Task,
        created_event: &NewTaskEvent,
    ) -> Result<StoredTaskEvent, RepositoryError> {
        if task.status != TaskStatus::Created {
            return Err(RepositoryError::integrity(
                "task create requires status CREATED",
            ));
        }
        validate_event(task, created_event, TaskEventType::TaskCreated)?;
        let values = TaskDbValues::from_task(task)?;
        let mut transaction = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(map_sqlx_error)?;

        sqlx::query(
            "INSERT INTO tasks (
                id, project_id, workflow_id, workflow_version_id, recipe_id,
                submission_idempotency_key, submission_attempt, parent_task_id,
                app_version, build_commit, workflow_version, workflow_sha256,
                recipe_version, recipe_sha256, package_name, package_source_path,
                dynamic_binding_targets_json,
                status, prompt_id, queue_number,
                progress_mode, progress_current, progress_total, current_node_id,
                error_code, error_message, raw_error_json,
                created_at, queued_at, started_at, finished_at
            ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(task.id.as_str())
        .bind(&task.project_id)
        .bind(&task.workflow_id)
        .bind(&task.workflow_version_id)
        .bind(&task.recipe_id)
        .bind(&values.submission_idempotency_key)
        .bind(values.submission_attempt)
        .bind(&values.parent_task_id)
        .bind(values.app_version)
        .bind(values.build_commit)
        .bind(values.workflow_version)
        .bind(values.workflow_sha256)
        .bind(values.recipe_version)
        .bind(values.recipe_sha256)
        .bind(values.package_name)
        .bind(values.package_source_path)
        .bind(values.dynamic_binding_targets_json)
        .bind(values.status)
        .bind(values.prompt_id)
        .bind(values.queue_number)
        .bind(values.progress_mode)
        .bind(values.progress_current)
        .bind(values.progress_total)
        .bind(values.current_node_id)
        .bind(values.error_code)
        .bind(values.error_message)
        .bind(values.raw_error_json)
        .bind(values.created_at)
        .bind(values.queued_at)
        .bind(values.started_at)
        .bind(values.finished_at)
        .execute(&mut *transaction)
        .await
        .map_err(map_sqlx_error)?;

        let stored_event = insert_event(&mut transaction, created_event).await?;
        transaction.commit().await.map_err(map_sqlx_error)?;
        Ok(stored_event)
    }

    async fn persist_transition(
        &self,
        task: &Task,
        event: &NewTaskEvent,
        expected_previous_status: TaskStatus,
    ) -> Result<StoredTaskEvent, RepositoryError> {
        if task.status == TaskStatus::Created {
            return Err(RepositoryError::integrity(
                "persist_transition cannot persist status CREATED",
            ));
        }
        if expected_previous_status == task.status || expected_previous_status.is_terminal() {
            return Err(RepositoryError::integrity(format!(
                "invalid expected previous status {} for current status {}",
                expected_previous_status.as_str(),
                task.status.as_str()
            )));
        }
        let expected_event = task.status.event_type().ok_or_else(|| {
            RepositoryError::integrity("task status does not have a transition event")
        })?;
        validate_event(task, event, expected_event)?;
        let values = TaskDbValues::from_task(task)?;
        let mut transaction = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(map_sqlx_error)?;

        let result = sqlx::query(
            "UPDATE tasks SET
                project_id = ?, workflow_id = ?, workflow_version_id = ?, recipe_id = ?,
                submission_idempotency_key = ?, submission_attempt = ?, parent_task_id = ?,
                app_version = ?, build_commit = ?, workflow_version = ?, workflow_sha256 = ?,
                recipe_version = ?, recipe_sha256 = ?, package_name = ?, package_source_path = ?,
                dynamic_binding_targets_json = ?,
                status = ?, prompt_id = ?, queue_number = ?,
                progress_mode = ?, progress_current = ?, progress_total = ?, current_node_id = ?,
                error_code = ?, error_message = ?, raw_error_json = ?,
                created_at = ?, queued_at = ?, started_at = ?, finished_at = ?
             WHERE id = ? AND status = ?",
        )
        .bind(&task.project_id)
        .bind(&task.workflow_id)
        .bind(&task.workflow_version_id)
        .bind(&task.recipe_id)
        .bind(&values.submission_idempotency_key)
        .bind(values.submission_attempt)
        .bind(&values.parent_task_id)
        .bind(values.app_version)
        .bind(values.build_commit)
        .bind(values.workflow_version)
        .bind(values.workflow_sha256)
        .bind(values.recipe_version)
        .bind(values.recipe_sha256)
        .bind(values.package_name)
        .bind(values.package_source_path)
        .bind(values.dynamic_binding_targets_json)
        .bind(values.status)
        .bind(values.prompt_id)
        .bind(values.queue_number)
        .bind(values.progress_mode)
        .bind(values.progress_current)
        .bind(values.progress_total)
        .bind(values.current_node_id)
        .bind(values.error_code)
        .bind(values.error_message)
        .bind(values.raw_error_json)
        .bind(values.created_at)
        .bind(values.queued_at)
        .bind(values.started_at)
        .bind(values.finished_at)
        .bind(task.id.as_str())
        .bind(expected_previous_status.as_str())
        .execute(&mut *transaction)
        .await
        .map_err(map_sqlx_error)?;

        sqlx::query(
            "UPDATE tasks SET
                generation_execution_id = ?, compiled_workflow_sha256 = ?,
                runtime_profile = ?, concurrency_class = ?,
                prepare_started_at = ?, prepared_at = ?, submitted_at = ?,
                execution_started_at = ?, execution_finished_at = ?,
                collection_finished_at = ?
             WHERE id = ? AND status = ?",
        )
        .bind(&task.telemetry.generation_execution_id)
        .bind(&task.telemetry.compiled_workflow_sha256)
        .bind(&task.telemetry.runtime_profile)
        .bind(&task.telemetry.concurrency_class)
        .bind(task.telemetry.prepare_started_at.map(format_datetime))
        .bind(task.telemetry.prepared_at.map(format_datetime))
        .bind(task.telemetry.submitted_at.map(format_datetime))
        .bind(task.telemetry.execution_started_at.map(format_datetime))
        .bind(task.telemetry.execution_finished_at.map(format_datetime))
        .bind(task.telemetry.collection_finished_at.map(format_datetime))
        .bind(task.id.as_str())
        .bind(task.status.as_str())
        .execute(&mut *transaction)
        .await
        .map_err(map_sqlx_error)?;

        if result.rows_affected() == 0 {
            return Err(RepositoryError::integrity(
                "stale task transition or task does not exist",
            ));
        }

        let stored_event = insert_event(&mut transaction, event).await?;
        transaction.commit().await.map_err(map_sqlx_error)?;
        Ok(stored_event)
    }

    async fn persist_cancel_request(
        &self,
        task_id: &TaskId,
        event: &NewTaskEvent,
        expected_previous_status: TaskStatus,
    ) -> Result<Option<Task>, RepositoryError> {
        if !matches!(
            expected_previous_status,
            TaskStatus::Created
                | TaskStatus::Validating
                | TaskStatus::Preparing
                | TaskStatus::Queued
                | TaskStatus::Running
        ) {
            return Err(RepositoryError::integrity(format!(
                "invalid expected previous status {} for CANCEL_REQUESTED",
                expected_previous_status.as_str()
            )));
        }
        if event.id.trim().is_empty() {
            return Err(RepositoryError::integrity(
                "task event id must not be empty",
            ));
        }
        if event.task_id != *task_id {
            return Err(RepositoryError::integrity(
                "task event task_id does not match task",
            ));
        }
        if event.event_type != TaskEventType::TaskCancelRequested {
            return Err(RepositoryError::integrity(format!(
                "task status CANCEL_REQUESTED requires event {}, received {}",
                TaskEventType::TaskCancelRequested.as_str(),
                event.event_type.as_str()
            )));
        }

        let mut transaction = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(map_sqlx_error)?;

        let result = sqlx::query("UPDATE tasks SET status = ? WHERE id = ? AND status = ?")
            .bind(TaskStatus::CancelRequested.as_str())
            .bind(task_id.as_str())
            .bind(expected_previous_status.as_str())
            .execute(&mut *transaction)
            .await
            .map_err(map_sqlx_error)?;

        if result.rows_affected() == 0 {
            return Ok(None);
        }

        let Some(row) = sqlx::query_as::<_, TaskRow>(
            "SELECT
                id, project_id, workflow_id, workflow_version_id, recipe_id,
                submission_idempotency_key, submission_attempt, parent_task_id,
                app_version, build_commit, workflow_version, workflow_sha256,
                recipe_version, recipe_sha256, package_name, package_source_path,
                dynamic_binding_targets_json,
                generation_execution_id, compiled_workflow_sha256, runtime_profile,
                concurrency_class, prepare_started_at, prepared_at, submitted_at,
                execution_started_at, execution_finished_at, collection_finished_at,
                status, prompt_id, queue_number,
                progress_mode, progress_current, progress_total, current_node_id,
                error_code, error_message, raw_error_json,
                created_at, queued_at, started_at, finished_at
             FROM tasks WHERE id = ?",
        )
        .bind(task_id.as_str())
        .fetch_optional(&mut *transaction)
        .await
        .map_err(map_sqlx_error)?
        else {
            return Ok(None);
        };

        let updated = row.try_into_domain()?;
        validate_event(&updated, event, TaskEventType::TaskCancelRequested)?;
        insert_event(&mut transaction, event).await?;
        transaction.commit().await.map_err(map_sqlx_error)?;
        Ok(Some(updated))
    }

    async fn persist_runtime_update(
        &self,
        task: &Task,
        event: &NewTaskEvent,
    ) -> Result<StoredTaskEvent, RepositoryError> {
        validate_runtime_event(task, event)?;
        let values = TaskDbValues::from_task(task)?;
        let mut transaction = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(map_sqlx_error)?;

        let result = sqlx::query(
            "UPDATE tasks SET
                project_id = ?, workflow_id = ?, workflow_version_id = ?, recipe_id = ?,
                submission_idempotency_key = ?, submission_attempt = ?, parent_task_id = ?,
                app_version = ?, build_commit = ?, workflow_version = ?, workflow_sha256 = ?,
                recipe_version = ?, recipe_sha256 = ?, package_name = ?, package_source_path = ?,
                dynamic_binding_targets_json = ?,
                status = ?, prompt_id = ?, queue_number = ?,
                progress_mode = ?, progress_current = ?, progress_total = ?, current_node_id = ?,
                error_code = ?, error_message = ?, raw_error_json = ?,
                created_at = ?, queued_at = ?, started_at = ?, finished_at = ?
             WHERE id = ? AND status = ?",
        )
        .bind(&task.project_id)
        .bind(&task.workflow_id)
        .bind(&task.workflow_version_id)
        .bind(&task.recipe_id)
        .bind(&values.submission_idempotency_key)
        .bind(values.submission_attempt)
        .bind(&values.parent_task_id)
        .bind(values.app_version)
        .bind(values.build_commit)
        .bind(values.workflow_version)
        .bind(values.workflow_sha256)
        .bind(values.recipe_version)
        .bind(values.recipe_sha256)
        .bind(values.package_name)
        .bind(values.package_source_path)
        .bind(values.dynamic_binding_targets_json)
        .bind(values.status)
        .bind(values.prompt_id)
        .bind(values.queue_number)
        .bind(values.progress_mode)
        .bind(values.progress_current)
        .bind(values.progress_total)
        .bind(values.current_node_id)
        .bind(values.error_code)
        .bind(values.error_message)
        .bind(values.raw_error_json)
        .bind(values.created_at)
        .bind(values.queued_at)
        .bind(values.started_at)
        .bind(values.finished_at)
        .bind(task.id.as_str())
        .bind(task.status.as_str())
        .execute(&mut *transaction)
        .await
        .map_err(map_sqlx_error)?;

        sqlx::query(
            "UPDATE tasks SET
                generation_execution_id = ?, compiled_workflow_sha256 = ?,
                runtime_profile = ?, concurrency_class = ?,
                prepare_started_at = ?, prepared_at = ?, submitted_at = ?,
                execution_started_at = ?, execution_finished_at = ?,
                collection_finished_at = ?
             WHERE id = ? AND status = ?",
        )
        .bind(&task.telemetry.generation_execution_id)
        .bind(&task.telemetry.compiled_workflow_sha256)
        .bind(&task.telemetry.runtime_profile)
        .bind(&task.telemetry.concurrency_class)
        .bind(task.telemetry.prepare_started_at.map(format_datetime))
        .bind(task.telemetry.prepared_at.map(format_datetime))
        .bind(task.telemetry.submitted_at.map(format_datetime))
        .bind(task.telemetry.execution_started_at.map(format_datetime))
        .bind(task.telemetry.execution_finished_at.map(format_datetime))
        .bind(task.telemetry.collection_finished_at.map(format_datetime))
        .bind(task.id.as_str())
        .bind(task.status.as_str())
        .execute(&mut *transaction)
        .await
        .map_err(map_sqlx_error)?;

        if result.rows_affected() == 0 {
            return Err(RepositoryError::integrity(
                "stale task runtime update or task does not exist",
            ));
        }

        let stored_event = insert_event(&mut transaction, event).await?;
        transaction.commit().await.map_err(map_sqlx_error)?;
        Ok(stored_event)
    }

    async fn find_by_id(&self, task_id: &TaskId) -> Result<Option<Task>, RepositoryError> {
        let row = sqlx::query_as::<_, TaskRow>(
            "SELECT
                id, project_id, workflow_id, workflow_version_id, recipe_id,
                submission_idempotency_key, submission_attempt, parent_task_id,
                app_version, build_commit, workflow_version, workflow_sha256,
                recipe_version, recipe_sha256, package_name, package_source_path,
                dynamic_binding_targets_json,
                generation_execution_id, compiled_workflow_sha256, runtime_profile,
                concurrency_class, prepare_started_at, prepared_at, submitted_at,
                execution_started_at, execution_finished_at, collection_finished_at,
                status, prompt_id, queue_number,
                progress_mode, progress_current, progress_total, current_node_id,
                error_code, error_message, raw_error_json,
                created_at, queued_at, started_at, finished_at
             FROM tasks WHERE id = ?",
        )
        .bind(task_id.as_str())
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx_error)?;

        row.map(TaskRow::try_into_domain).transpose()
    }

    async fn find_many_by_ids(&self, task_ids: &[TaskId]) -> Result<Vec<Task>, RepositoryError> {
        if task_ids.is_empty() {
            return Ok(Vec::new());
        }
        let placeholders = std::iter::repeat_n("?", task_ids.len())
            .collect::<Vec<_>>()
            .join(", ");
        let query = format!(
            "SELECT
                id, project_id, workflow_id, workflow_version_id, recipe_id,
                submission_idempotency_key, submission_attempt, parent_task_id,
                app_version, build_commit, workflow_version, workflow_sha256,
                recipe_version, recipe_sha256, package_name, package_source_path,
                dynamic_binding_targets_json,
                generation_execution_id, compiled_workflow_sha256, runtime_profile,
                concurrency_class, prepare_started_at, prepared_at, submitted_at,
                execution_started_at, execution_finished_at, collection_finished_at,
                status, prompt_id, queue_number,
                progress_mode, progress_current, progress_total, current_node_id,
                error_code, error_message, raw_error_json,
                created_at, queued_at, started_at, finished_at
             FROM tasks WHERE id IN ({placeholders})"
        );
        let mut query = sqlx::query_as::<_, TaskRow>(&query);
        for task_id in task_ids {
            query = query.bind(task_id.as_str());
        }
        let rows = query.fetch_all(&self.pool).await.map_err(map_sqlx_error)?;
        rows.into_iter().map(TaskRow::try_into_domain).collect()
    }

    async fn find_by_submission_idempotency_key(
        &self,
        project_id: &str,
        key: &str,
    ) -> Result<Option<Task>, RepositoryError> {
        let row = sqlx::query_as::<_, TaskRow>(
            "SELECT
                id, project_id, workflow_id, workflow_version_id, recipe_id,
                submission_idempotency_key, submission_attempt, parent_task_id,
                app_version, build_commit, workflow_version, workflow_sha256,
                recipe_version, recipe_sha256, package_name, package_source_path,
                dynamic_binding_targets_json,
                generation_execution_id, compiled_workflow_sha256, runtime_profile,
                concurrency_class, prepare_started_at, prepared_at, submitted_at,
                execution_started_at, execution_finished_at, collection_finished_at,
                status, prompt_id, queue_number,
                progress_mode, progress_current, progress_total, current_node_id,
                error_code, error_message, raw_error_json,
                created_at, queued_at, started_at, finished_at
             FROM tasks
             WHERE project_id = ? AND submission_idempotency_key = ?
             LIMIT 1",
        )
        .bind(project_id)
        .bind(key)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx_error)?;

        row.map(TaskRow::try_into_domain).transpose()
    }

    async fn list_recent(
        &self,
        project_id: &str,
        limit: u32,
    ) -> Result<Vec<Task>, RepositoryError> {
        let rows = sqlx::query_as::<_, TaskRow>(
            "SELECT
                id, project_id, workflow_id, workflow_version_id, recipe_id,
                submission_idempotency_key, submission_attempt, parent_task_id,
                app_version, build_commit, workflow_version, workflow_sha256,
                recipe_version, recipe_sha256, package_name, package_source_path,
                dynamic_binding_targets_json,
                generation_execution_id, compiled_workflow_sha256, runtime_profile,
                concurrency_class, prepare_started_at, prepared_at, submitted_at,
                execution_started_at, execution_finished_at, collection_finished_at,
                status, prompt_id, queue_number,
                progress_mode, progress_current, progress_total, current_node_id,
                error_code, error_message, raw_error_json,
                created_at, queued_at, started_at, finished_at
             FROM tasks
             WHERE project_id = ? AND hidden_at IS NULL
             ORDER BY created_at DESC, id DESC LIMIT ?",
        )
        .bind(project_id)
        .bind(i64::from(limit))
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_error)?;

        rows.into_iter().map(TaskRow::try_into_domain).collect()
    }

    async fn list_recent_with_active(
        &self,
        project_id: &str,
        limit: u32,
    ) -> Result<Vec<Task>, RepositoryError> {
        let rows = sqlx::query_as::<_, TaskRow>(
            "SELECT
                id, project_id, workflow_id, workflow_version_id, recipe_id,
                submission_idempotency_key, submission_attempt, parent_task_id,
                app_version, build_commit, workflow_version, workflow_sha256,
                recipe_version, recipe_sha256, package_name, package_source_path,
                dynamic_binding_targets_json,
                generation_execution_id, compiled_workflow_sha256, runtime_profile,
                concurrency_class, prepare_started_at, prepared_at, submitted_at,
                execution_started_at, execution_finished_at, collection_finished_at,
                status, prompt_id, queue_number,
                progress_mode, progress_current, progress_total, current_node_id,
                error_code, error_message, raw_error_json,
                created_at, queued_at, started_at, finished_at
             FROM tasks
             WHERE project_id = ? AND hidden_at IS NULL
             AND (status NOT IN ('SUCCEEDED', 'FAILED', 'CANCELLED')
                    OR id IN (SELECT id FROM tasks WHERE project_id = ? AND hidden_at IS NULL
                              ORDER BY created_at DESC, id DESC LIMIT ?))
             ORDER BY created_at DESC, id DESC",
        )
        .bind(project_id)
        .bind(project_id)
        .bind(i64::from(limit))
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_error)?;

        rows.into_iter().map(TaskRow::try_into_domain).collect()
    }

    async fn hide_finished(
        &self,
        project_id: &str,
        task_id: &TaskId,
        hidden_at: chrono::DateTime<chrono::Utc>,
    ) -> Result<bool, RepositoryError> {
        let result = sqlx::query(
            "UPDATE tasks SET hidden_at = ?
             WHERE project_id = ? AND id = ? AND hidden_at IS NULL
               AND status IN ('SUCCEEDED', 'FAILED', 'CANCELLED')",
        )
        .bind(format_datetime(hidden_at))
        .bind(project_id)
        .bind(task_id.as_str())
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_error)?;
        Ok(result.rows_affected() > 0)
    }

    async fn active_count_for_memory_release(&self) -> Result<usize, RepositoryError> {
        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM tasks WHERE (status NOT IN ('SUCCEEDED', 'FAILED', 'CANCELLED') OR
                    (status = 'FAILED' AND (
                        error_code IN ('SUBMISSION_STATE_UNCERTAIN','QUEUE_DISPATCH_UNCERTAIN','COMFY_STREAM_DISCONNECTED')
                        OR (error_code = 'COMFY_OFFLINE' AND
                            error_message LIKE 'POST /prompt submission outcome is unknown for execution %')
                    )))",
        )
        .fetch_one(&self.pool)
        .await
        .map_err(map_sqlx_error)?;
        Ok(usize::try_from(count).unwrap_or(usize::MAX))
    }

    async fn list_active(&self) -> Result<Vec<Task>, RepositoryError> {
        let rows = sqlx::query_as::<_, TaskRow>(
            "SELECT
                id, project_id, workflow_id, workflow_version_id, recipe_id,
                submission_idempotency_key, submission_attempt, parent_task_id,
                app_version, build_commit, workflow_version, workflow_sha256,
                recipe_version, recipe_sha256, package_name, package_source_path,
                dynamic_binding_targets_json,
                generation_execution_id, compiled_workflow_sha256, runtime_profile,
                concurrency_class, prepare_started_at, prepared_at, submitted_at,
                execution_started_at, execution_finished_at, collection_finished_at,
                status, prompt_id, queue_number,
                progress_mode, progress_current, progress_total, current_node_id,
                error_code, error_message, raw_error_json,
                created_at, queued_at, started_at, finished_at
             FROM tasks
             WHERE status IN (
                'CREATED', 'VALIDATING', 'PREPARING', 'QUEUED',
                'RUNNING', 'COLLECTING', 'CANCEL_REQUESTED'
             )
             ORDER BY created_at ASC",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_error)?;

        rows.into_iter().map(TaskRow::try_into_domain).collect()
    }

    async fn list_events(&self, task_id: &TaskId) -> Result<Vec<StoredTaskEvent>, RepositoryError> {
        let rows = sqlx::query_as::<_, EventRow>(
            "SELECT id, task_id, sequence, event_type, payload_json, created_at
             FROM task_events WHERE task_id = ? ORDER BY sequence ASC",
        )
        .bind(task_id.as_str())
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_error)?;

        rows.into_iter().map(EventRow::try_into_domain).collect()
    }
}

// Facts intentionally omit all prompt/source/path/raw-error columns. This does
// not affect the validated TaskRow mapper used by execution, recovery or writes.
const DIAGNOSTIC_TASK_SELECT: &str = "SELECT id, project_id, status, error_code,
    generation_execution_id, compiled_workflow_sha256, runtime_profile, concurrency_class,
    prepare_started_at, prepared_at, submitted_at, execution_started_at,
    execution_finished_at, collection_finished_at, created_at, queued_at, started_at, finished_at FROM tasks";

#[derive(sqlx::FromRow)]
struct DiagnosticTaskRow {
    id: String,
    project_id: String,
    status: String,
    error_code: Option<String>,
    generation_execution_id: Option<String>,
    compiled_workflow_sha256: Option<String>,
    runtime_profile: Option<String>,
    concurrency_class: Option<String>,
    prepare_started_at: Option<String>,
    prepared_at: Option<String>,
    submitted_at: Option<String>,
    execution_started_at: Option<String>,
    execution_finished_at: Option<String>,
    collection_finished_at: Option<String>,
    created_at: String,
    queued_at: Option<String>,
    started_at: Option<String>,
    finished_at: Option<String>,
}

impl DiagnosticTaskRow {
    fn into_facts(self) -> Result<TaskDiagnosticFacts, RepositoryError> {
        Ok(TaskDiagnosticFacts {
            id: TaskId::parse(&self.id)
                .map_err(|error| map_domain_error("diagnostic task id", error))?,
            project_id: self.project_id,
            status: TaskStatus::try_from_db(&self.status)
                .map_err(|error| map_domain_error("diagnostic status", error))?,
            error_code: self.error_code,
            telemetry: TaskTelemetry {
                generation_execution_id: self.generation_execution_id,
                compiled_workflow_sha256: self.compiled_workflow_sha256,
                runtime_profile: self.runtime_profile,
                concurrency_class: self.concurrency_class,
                prepare_started_at: parse_optional_datetime(
                    "prepare_started_at",
                    self.prepare_started_at.as_deref(),
                )?,
                prepared_at: parse_optional_datetime("prepared_at", self.prepared_at.as_deref())?,
                submitted_at: parse_optional_datetime(
                    "submitted_at",
                    self.submitted_at.as_deref(),
                )?,
                execution_started_at: parse_optional_datetime(
                    "execution_started_at",
                    self.execution_started_at.as_deref(),
                )?,
                execution_finished_at: parse_optional_datetime(
                    "execution_finished_at",
                    self.execution_finished_at.as_deref(),
                )?,
                collection_finished_at: parse_optional_datetime(
                    "collection_finished_at",
                    self.collection_finished_at.as_deref(),
                )?,
            },
            created_at: parse_datetime("created_at", &self.created_at)?,
            queued_at: parse_optional_datetime("queued_at", self.queued_at.as_deref())?,
            started_at: parse_optional_datetime("started_at", self.started_at.as_deref())?,
            finished_at: parse_optional_datetime("finished_at", self.finished_at.as_deref())?,
        })
    }
}

fn validate_event(
    task: &Task,
    event: &NewTaskEvent,
    expected: TaskEventType,
) -> Result<(), RepositoryError> {
    if event.id.trim().is_empty() {
        return Err(RepositoryError::integrity(
            "task event id must not be empty",
        ));
    }
    if event.task_id != task.id {
        return Err(RepositoryError::integrity(
            "task event task_id does not match task",
        ));
    }
    if event.event_type != expected {
        return Err(RepositoryError::integrity(format!(
            "task status {} requires event {}, received {}",
            task.status.as_str(),
            expected.as_str(),
            event.event_type.as_str()
        )));
    }
    if event.created_at < task.created_at {
        return Err(RepositoryError::integrity(
            "task event created_at must not precede task created_at",
        ));
    }
    Ok(())
}

fn validate_runtime_event(task: &Task, event: &NewTaskEvent) -> Result<(), RepositoryError> {
    let allowed = match event.event_type {
        TaskEventType::TaskSubmissionPrepared
        | TaskEventType::TaskSubmissionConfirmed
        | TaskEventType::TaskCompiledWorkflowValidated
        | TaskEventType::TaskTelemetryUpdated => {
            task.status == TaskStatus::Preparing
                || (event.event_type == TaskEventType::TaskSubmissionConfirmed
                    && task.status == TaskStatus::CancelRequested)
                || (event.event_type == TaskEventType::TaskTelemetryUpdated
                    && !task.status.is_terminal())
        }
        TaskEventType::TaskNodeStarted | TaskEventType::TaskProgressUpdated => {
            task.status == TaskStatus::Running
        }
        TaskEventType::TaskStreamDisconnected => matches!(
            task.status,
            TaskStatus::Queued | TaskStatus::Running | TaskStatus::Collecting
        ),
        TaskEventType::TaskCancelNotEffective => task.status == TaskStatus::CancelRequested,
        TaskEventType::TaskRecoveryStarted
        | TaskEventType::TaskRecoverySucceeded
        | TaskEventType::TaskRecoveryDeferred
        | TaskEventType::TaskRecoveryUnresolved => true,
        _ => false,
    };
    if !allowed {
        return Err(RepositoryError::integrity(format!(
            "runtime event {} is not allowed while task is {}",
            event.event_type.as_str(),
            task.status.as_str()
        )));
    }

    if event.id.trim().is_empty() {
        return Err(RepositoryError::integrity(
            "task event id must not be empty",
        ));
    }
    if event.task_id != task.id {
        return Err(RepositoryError::integrity(
            "task event task_id does not match task",
        ));
    }
    if event.created_at < task.created_at {
        return Err(RepositoryError::integrity(
            "task event created_at must not precede task created_at",
        ));
    }
    Ok(())
}

struct TaskDbValues {
    submission_idempotency_key: Option<String>,
    submission_attempt: Option<i64>,
    parent_task_id: Option<String>,
    app_version: Option<String>,
    build_commit: Option<String>,
    workflow_version: Option<String>,
    workflow_sha256: Option<String>,
    recipe_version: Option<String>,
    recipe_sha256: Option<String>,
    package_name: Option<String>,
    package_source_path: Option<String>,
    dynamic_binding_targets_json: Option<String>,
    status: &'static str,
    prompt_id: Option<String>,
    queue_number: Option<i64>,
    progress_mode: &'static str,
    progress_current: Option<i64>,
    progress_total: Option<i64>,
    current_node_id: Option<String>,
    error_code: Option<String>,
    error_message: Option<String>,
    raw_error_json: Option<String>,
    created_at: String,
    queued_at: Option<String>,
    started_at: Option<String>,
    finished_at: Option<String>,
}

impl TaskDbValues {
    fn from_task(task: &Task) -> Result<Self, RepositoryError> {
        task.validate()
            .map_err(|error| map_domain_error("task validation", error))?;

        let (progress_mode, progress_current, progress_total, progress_node_id) =
            match &task.progress {
                TaskProgress::Indeterminate => {
                    if task.current_node_id.is_some() {
                        return Err(RepositoryError::integrity(
                            "indeterminate progress cannot have current_node_id",
                        ));
                    }
                    ("indeterminate", None, None, None)
                }
                TaskProgress::Node { node_id } => {
                    if task.current_node_id.as_deref() != Some(node_id.as_str()) {
                        return Err(RepositoryError::integrity(
                            "node progress and current_node_id must match",
                        ));
                    }
                    ("node", None, None, Some(node_id.clone()))
                }
                TaskProgress::Step {
                    current,
                    total,
                    node_id,
                } => {
                    if task.current_node_id.as_deref() != node_id.as_deref() {
                        return Err(RepositoryError::integrity(
                            "step progress and current_node_id must match",
                        ));
                    }
                    let current = i64::try_from(*current).map_err(|_| {
                        RepositoryError::serialization(
                            "progress_current",
                            "value exceeds SQLite INTEGER range",
                        )
                    })?;
                    let total = i64::try_from(*total).map_err(|_| {
                        RepositoryError::serialization(
                            "progress_total",
                            "value exceeds SQLite INTEGER range",
                        )
                    })?;
                    ("step", Some(current), Some(total), node_id.clone())
                }
            };

        let (error_code, error_message, raw_error_json) = match &task.error {
            None => (None, None, None),
            Some(error) => (
                Some(error.code.clone()),
                Some(error.message.clone()),
                serialize_json("task error raw", error.raw.as_ref())?,
            ),
        };

        let provenance = task.runtime_provenance.as_ref();
        let dynamic_binding_targets_json = provenance
            .map(|value| {
                serde_json::to_string(&value.dynamic_binding_targets).map_err(|error| {
                    RepositoryError::serialization(
                        "task dynamic binding targets",
                        error.to_string(),
                    )
                })
            })
            .transpose()?;

        Ok(Self {
            submission_idempotency_key: task.submission_idempotency_key.clone(),
            submission_attempt: Some(i64::from(task.submission_attempt)),
            parent_task_id: task
                .parent_task_id
                .as_ref()
                .map(|id| id.as_str().to_owned()),
            app_version: provenance.map(|value| value.app_version.clone()),
            build_commit: provenance.map(|value| value.build_commit.clone()),
            workflow_version: provenance.map(|value| value.workflow_version.clone()),
            workflow_sha256: provenance.map(|value| value.workflow_sha256.clone()),
            recipe_version: provenance.map(|value| value.recipe_version.clone()),
            recipe_sha256: provenance.map(|value| value.recipe_sha256.clone()),
            package_name: provenance.and_then(|value| value.package_name.clone()),
            package_source_path: provenance.and_then(|value| value.package_source_path.clone()),
            dynamic_binding_targets_json,
            status: task.status.as_str(),
            prompt_id: task.prompt_id.clone(),
            queue_number: task.queue_number,
            progress_mode,
            progress_current,
            progress_total,
            current_node_id: progress_node_id,
            error_code,
            error_message,
            raw_error_json,
            created_at: format_datetime(task.created_at),
            queued_at: task.queued_at.map(format_datetime),
            started_at: task.started_at.map(format_datetime),
            finished_at: task.finished_at.map(format_datetime),
        })
    }
}

#[derive(sqlx::FromRow)]
struct TaskRow {
    id: String,
    project_id: String,
    workflow_id: String,
    workflow_version_id: String,
    recipe_id: String,
    submission_idempotency_key: Option<String>,
    submission_attempt: Option<i64>,
    parent_task_id: Option<String>,
    app_version: Option<String>,
    build_commit: Option<String>,
    workflow_version: Option<String>,
    workflow_sha256: Option<String>,
    recipe_version: Option<String>,
    recipe_sha256: Option<String>,
    package_name: Option<String>,
    package_source_path: Option<String>,
    dynamic_binding_targets_json: Option<String>,
    generation_execution_id: Option<String>,
    compiled_workflow_sha256: Option<String>,
    runtime_profile: Option<String>,
    concurrency_class: Option<String>,
    prepare_started_at: Option<String>,
    prepared_at: Option<String>,
    submitted_at: Option<String>,
    execution_started_at: Option<String>,
    execution_finished_at: Option<String>,
    collection_finished_at: Option<String>,
    status: String,
    prompt_id: Option<String>,
    queue_number: Option<i64>,
    progress_mode: String,
    progress_current: Option<i64>,
    progress_total: Option<i64>,
    current_node_id: Option<String>,
    error_code: Option<String>,
    error_message: Option<String>,
    raw_error_json: Option<String>,
    created_at: String,
    queued_at: Option<String>,
    started_at: Option<String>,
    finished_at: Option<String>,
}

impl TaskRow {
    fn try_into_domain(self) -> Result<Task, RepositoryError> {
        let status = TaskStatus::try_from_db(&self.status)
            .map_err(|error| map_domain_error("task status", error))?;
        let progress = match self.progress_mode.as_str() {
            "indeterminate" => {
                if self.progress_current.is_some()
                    || self.progress_total.is_some()
                    || self.current_node_id.is_some()
                {
                    return Err(RepositoryError::integrity(
                        "indeterminate progress must not have progress values or current_node_id",
                    ));
                }
                TaskProgress::Indeterminate
            }
            "node" => {
                if self.progress_current.is_some() || self.progress_total.is_some() {
                    return Err(RepositoryError::integrity(
                        "node progress must not have step values",
                    ));
                }
                let node_id = self.current_node_id.clone().ok_or_else(|| {
                    RepositoryError::integrity("node progress requires current_node_id")
                })?;
                TaskProgress::node(node_id)
                    .map_err(|error| map_domain_error("node progress", error))?
            }
            "step" => {
                let current = self.progress_current.ok_or_else(|| {
                    RepositoryError::integrity("step progress requires progress_current")
                })?;
                let total = self.progress_total.ok_or_else(|| {
                    RepositoryError::integrity("step progress requires progress_total")
                })?;
                let current = i64_to_u64("progress_current", current)?;
                let total = i64_to_u64("progress_total", total)?;
                TaskProgress::step(current, total, self.current_node_id.clone())
                    .map_err(|error| map_domain_error("step progress", error))?
            }
            other => {
                return Err(RepositoryError::integrity(format!(
                    "unknown progress_mode \"{other}\""
                )))
            }
        };

        let error = match (&self.error_code, &self.error_message, &self.raw_error_json) {
            (None, None, None) => None,
            (Some(code), Some(message), raw) => Some(TaskError {
                code: code.clone(),
                message: message.clone(),
                raw: parse_json("task error raw", raw.as_deref())?,
            }),
            _ => {
                return Err(RepositoryError::integrity(
                    "task error requires both error_code and error_message",
                ))
            }
        };

        let runtime_provenance = match (
            self.app_version,
            self.build_commit,
            self.workflow_version,
            self.workflow_sha256,
            self.recipe_version,
            self.recipe_sha256,
            self.package_name,
            self.package_source_path,
            self.dynamic_binding_targets_json,
        ) {
            (None, None, None, None, None, None, None, None, None) => None,
            (
                Some(app_version),
                Some(build_commit),
                Some(workflow_version),
                Some(workflow_sha256),
                Some(recipe_version),
                Some(recipe_sha256),
                package_name,
                package_source_path,
                Some(dynamic_binding_targets_json),
            ) => Some(RuntimeProvenance {
                app_version,
                build_commit,
                workflow_id: self.workflow_id.clone(),
                workflow_version_id: self.workflow_version_id.clone(),
                workflow_version,
                workflow_sha256,
                recipe_id: self.recipe_id.clone(),
                recipe_version,
                recipe_sha256,
                package_name,
                package_source_path,
                dynamic_binding_targets: serde_json::from_value(
                    parse_json(
                        "task dynamic binding targets",
                        Some(&dynamic_binding_targets_json),
                    )?
                    .ok_or_else(|| {
                        RepositoryError::integrity(
                            "task dynamic binding targets must contain a JSON array",
                        )
                    })?,
                )
                .map_err(|error| {
                    RepositoryError::serialization(
                        "task dynamic binding targets",
                        error.to_string(),
                    )
                })?,
            }),
            _ => {
                return Err(RepositoryError::integrity(
                    "task runtime provenance columns must be complete",
                ))
            }
        };

        let submission_attempt = match self.submission_attempt {
            None => 1,
            Some(value) => u32::try_from(value).map_err(|_| {
                RepositoryError::serialization(
                    "task submission_attempt",
                    format!("value {value} is outside the valid u32 range"),
                )
            })?,
        };
        if submission_attempt == 0 {
            return Err(RepositoryError::integrity(
                "task submission_attempt must be at least 1",
            ));
        }
        let parent_task_id = self
            .parent_task_id
            .map(|value| {
                TaskId::parse(value).map_err(|error| map_domain_error("task parent_task_id", error))
            })
            .transpose()?;

        let task = Task {
            id: TaskId::parse(self.id).map_err(|error| map_domain_error("task id", error))?,
            project_id: self.project_id,
            workflow_id: self.workflow_id,
            workflow_version_id: self.workflow_version_id,
            recipe_id: self.recipe_id,
            submission_idempotency_key: self.submission_idempotency_key,
            submission_attempt,
            parent_task_id,
            runtime_provenance,
            telemetry: TaskTelemetry {
                generation_execution_id: self.generation_execution_id,
                compiled_workflow_sha256: self.compiled_workflow_sha256,
                runtime_profile: self.runtime_profile,
                concurrency_class: self.concurrency_class,
                prepare_started_at: parse_optional_datetime(
                    "task prepare_started_at",
                    self.prepare_started_at.as_deref(),
                )?,
                prepared_at: parse_optional_datetime(
                    "task prepared_at",
                    self.prepared_at.as_deref(),
                )?,
                submitted_at: parse_optional_datetime(
                    "task submitted_at",
                    self.submitted_at.as_deref(),
                )?,
                execution_started_at: parse_optional_datetime(
                    "task execution_started_at",
                    self.execution_started_at.as_deref(),
                )?,
                execution_finished_at: parse_optional_datetime(
                    "task execution_finished_at",
                    self.execution_finished_at.as_deref(),
                )?,
                collection_finished_at: parse_optional_datetime(
                    "task collection_finished_at",
                    self.collection_finished_at.as_deref(),
                )?,
            },
            status,
            prompt_id: self.prompt_id,
            queue_number: self.queue_number,
            progress,
            current_node_id: self.current_node_id,
            error,
            created_at: parse_datetime("created_at", &self.created_at)?,
            queued_at: parse_optional_datetime("queued_at", self.queued_at.as_deref())?,
            started_at: parse_optional_datetime("started_at", self.started_at.as_deref())?,
            finished_at: parse_optional_datetime("finished_at", self.finished_at.as_deref())?,
        };
        task.validate()
            .map_err(|error| map_domain_error("task integrity", error))?;
        Ok(task)
    }
}

#[derive(sqlx::FromRow)]
struct EventRow {
    id: String,
    task_id: String,
    sequence: i64,
    event_type: String,
    payload_json: Option<String>,
    created_at: String,
}

impl EventRow {
    fn try_into_domain(self) -> Result<StoredTaskEvent, RepositoryError> {
        Ok(StoredTaskEvent {
            id: self.id,
            task_id: TaskId::parse(self.task_id)
                .map_err(|error| map_domain_error("task event task_id", error))?,
            sequence: i64_to_u64("task event sequence", self.sequence)?,
            event_type: TaskEventType::try_from_db(&self.event_type)
                .map_err(|error| map_domain_error("task event type", error))?,
            payload: parse_json("task event payload", self.payload_json.as_deref())?,
            created_at: parse_datetime("task event created_at", &self.created_at)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::SqliteTaskRepository;
    use crate::application::ports::{RepositoryError, TaskRepository};
    use crate::domain::{
        RuntimeProvenance, Task, TaskError, TaskEventType, TaskProgress, TaskStateMachine,
        TaskStatus, TaskTelemetryPatch,
    };
    use crate::infrastructure::database::{initialize, repositories::test_support};
    use chrono::{Duration, TimeZone, Utc};
    use serde_json::json;
    use sqlx::SqlitePool;
    use tempfile::{tempdir, TempDir};

    async fn setup() -> (TempDir, SqlitePool, SqliteTaskRepository) {
        let directory = tempdir().expect("temporary directory should exist");
        let pool = initialize(&directory.path().join("app.db"))
            .await
            .expect("database should initialize");
        test_support::seed_task_dependencies(&pool).await;
        let repository = SqliteTaskRepository::new(pool.clone());
        (directory, pool, repository)
    }

    fn new_task() -> Task {
        Task::new(
            "project-1",
            "workflow-1",
            "workflow-version-1",
            "recipe-1",
            Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap(),
        )
    }

    #[tokio::test]
    async fn phase13_diagnostic_facts_read_undated_and_invalid_without_weakening_task_authority() {
        use crate::application::diagnostics_service::execution::{
            recent_failures, TaskTimeline, TelemetryCompleteness,
        };
        let (_directory, pool, repository) = setup().await;
        let task = new_task();
        repository
            .create(&task, &task.created_event())
            .await
            .unwrap();
        sqlx::query("UPDATE tasks SET status='FAILED', error_code='COMFY_OFFLINE', error_message='prompt=PRIVATE_NATIVE', finished_at=NULL WHERE id=?")
            .bind(task.id.as_str()).execute(&pool).await.unwrap();
        assert!(repository.find_by_id(&task.id).await.is_err());
        let facts = repository
            .find_diagnostic_facts("project-1", &task.id)
            .await
            .unwrap()
            .unwrap();
        assert!(facts.finished_at.is_none());
        assert!(recent_failures("project-1", &[facts.clone()])[0]
            .latest_at
            .is_none());
        assert!(repository
            .find_diagnostic_facts("other-project", &task.id)
            .await
            .unwrap()
            .is_none());
        assert!(repository
            .list_recent_diagnostic_facts("other-project", 50)
            .await
            .unwrap()
            .is_empty());
        let invalid_at = super::format_datetime(task.created_at - Duration::seconds(1));
        sqlx::query("UPDATE tasks SET prepare_started_at=? WHERE id=?")
            .bind(&invalid_at)
            .bind(task.id.as_str())
            .execute(&pool)
            .await
            .unwrap();
        let facts = repository
            .list_recent_diagnostic_facts("project-1", 500)
            .await
            .unwrap();
        assert_eq!(facts.len(), 1);
        let view = TaskTimeline::from_facts(&facts[0]);
        assert_eq!(view.completeness, TelemetryCompleteness::Invalid);
        assert!(view.finished_at.is_none());
        assert!(view.durations.prepare_ms.is_none());
        assert!(repository.find_by_id(&task.id).await.is_err());
        let stored: (String, Option<String>, String) =
            sqlx::query_as("SELECT status,finished_at,prepare_started_at FROM tasks WHERE id=?")
                .bind(task.id.as_str())
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(stored, ("FAILED".to_owned(), None, invalid_at));
    }

    #[tokio::test]
    async fn telemetry_roundtrips_and_legacy_task_columns_remain_nullable() {
        let (_directory, _pool, repository) = setup().await;
        let mut task = new_task();
        repository
            .create(&task, &task.created_event())
            .await
            .expect("task should be created");
        let event = task
            .record_telemetry_update(
                TaskTelemetryPatch {
                    generation_execution_id: Some("gen_repo".to_owned()),
                    compiled_workflow_sha256: Some("compiled-sha".to_owned()),
                    runtime_profile: Some("KREA2_IMAGE".to_owned()),
                    concurrency_class: Some("GPU_HEAVY_SERIAL".to_owned()),
                    ..TaskTelemetryPatch::default()
                },
                task.created_at,
            )
            .unwrap();
        repository
            .persist_runtime_update(&task, &event)
            .await
            .expect("telemetry should persist");

        let restored = repository
            .find_by_id(&task.id)
            .await
            .expect("task should load")
            .expect("task should exist");
        assert_eq!(
            restored.telemetry.generation_execution_id.as_deref(),
            Some("gen_repo")
        );
        assert_eq!(
            restored.telemetry.compiled_workflow_sha256.as_deref(),
            Some("compiled-sha")
        );
        assert!(restored.telemetry.prepare_started_at.is_none());
    }

    #[tokio::test]
    async fn create_find_and_created_event_are_consistent() {
        let (_directory, _pool, repository) = setup().await;
        let task = new_task();
        let mut event = task.created_event();
        event.payload = Some(json!({"source": "test"}));

        let stored_event = repository
            .create(&task, &event)
            .await
            .expect("task and event should commit");
        let found = repository
            .find_by_id(&task.id)
            .await
            .expect("task lookup should succeed")
            .expect("task should exist");
        let events = repository
            .list_events(&task.id)
            .await
            .expect("event lookup should succeed");

        assert_eq!(found, task);
        assert_eq!(stored_event.sequence, 1);
        assert_eq!(stored_event.event_type, TaskEventType::TaskCreated);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].sequence, 1);
        assert_eq!(events[0].payload, event.payload);
    }

    #[tokio::test]
    async fn runtime_provenance_roundtrips_with_dynamic_binding_targets() {
        let (_directory, _pool, repository) = setup().await;
        let mut task = new_task();
        task.runtime_provenance = Some(RuntimeProvenance {
            app_version: "0.3.0".to_owned(),
            build_commit: "abc123".to_owned(),
            workflow_id: task.workflow_id.clone(),
            workflow_version_id: task.workflow_version_id.clone(),
            workflow_version: "2.0.0".to_owned(),
            workflow_sha256: "workflow-sha".to_owned(),
            recipe_id: task.recipe_id.clone(),
            recipe_version: "1.2.0".to_owned(),
            recipe_sha256: "recipe-sha".to_owned(),
            package_name: Some("runtime-package".to_owned()),
            package_source_path: Some("C:/runtime-package".to_owned()),
            dynamic_binding_targets: vec!["14.first_frame".to_owned(), "24.image".to_owned()],
        });
        repository
            .create(&task, &task.created_event())
            .await
            .expect("task should commit");

        let found = repository
            .find_by_id(&task.id)
            .await
            .expect("task lookup should succeed")
            .expect("task should exist");
        assert_eq!(found.runtime_provenance, task.runtime_provenance);
    }

    #[tokio::test]
    async fn list_active_returns_only_non_terminal_recovery_states() {
        let (_directory, _pool, repository) = setup().await;
        let statuses = [
            TaskStatus::Created,
            TaskStatus::Validating,
            TaskStatus::Preparing,
            TaskStatus::Queued,
            TaskStatus::Running,
            TaskStatus::Collecting,
            TaskStatus::CancelRequested,
        ];

        for (index, status) in statuses.into_iter().enumerate() {
            let mut task = new_task();
            task.id = crate::domain::TaskId::parse(format!("tsk_active_{index}")).unwrap();
            repository
                .create(&task, &task.created_event())
                .await
                .expect("active task should create");
            let base = task.created_at + Duration::seconds((index * 10) as i64);
            if status != TaskStatus::Created {
                let event = TaskStateMachine::transition(
                    &mut task,
                    TaskStatus::Validating,
                    base + Duration::seconds(1),
                )
                .unwrap();
                repository
                    .persist_transition(&task, &event, TaskStatus::Created)
                    .await
                    .unwrap();
            }
            if matches!(
                status,
                TaskStatus::Preparing
                    | TaskStatus::Queued
                    | TaskStatus::Running
                    | TaskStatus::Collecting
                    | TaskStatus::CancelRequested
            ) {
                let event = TaskStateMachine::transition(
                    &mut task,
                    TaskStatus::Preparing,
                    base + Duration::seconds(2),
                )
                .unwrap();
                repository
                    .persist_transition(&task, &event, TaskStatus::Validating)
                    .await
                    .unwrap();
            }
            if matches!(
                status,
                TaskStatus::Queued
                    | TaskStatus::Running
                    | TaskStatus::Collecting
                    | TaskStatus::CancelRequested
            ) {
                let prepared = task
                    .prepare_submission(
                        format!("prompt-{index}"),
                        format!("client-{index}"),
                        base + Duration::seconds(3),
                    )
                    .unwrap();
                repository
                    .persist_runtime_update(&task, &prepared)
                    .await
                    .unwrap();
                task.set_queue_number(Some(index as i64)).unwrap();
                let event = TaskStateMachine::transition(
                    &mut task,
                    TaskStatus::Queued,
                    base + Duration::seconds(4),
                )
                .unwrap();
                repository
                    .persist_transition(&task, &event, TaskStatus::Preparing)
                    .await
                    .unwrap();
            }
            if matches!(status, TaskStatus::Running | TaskStatus::Collecting) {
                let event = TaskStateMachine::transition(
                    &mut task,
                    TaskStatus::Running,
                    base + Duration::seconds(5),
                )
                .unwrap();
                repository
                    .persist_transition(&task, &event, TaskStatus::Queued)
                    .await
                    .unwrap();
            }
            if status == TaskStatus::Collecting {
                let event = TaskStateMachine::transition(
                    &mut task,
                    TaskStatus::Collecting,
                    base + Duration::seconds(6),
                )
                .unwrap();
                repository
                    .persist_transition(&task, &event, TaskStatus::Running)
                    .await
                    .unwrap();
            }
            if status == TaskStatus::CancelRequested {
                let event = task.request_cancel(base + Duration::seconds(5)).unwrap();
                repository
                    .persist_transition(&task, &event, TaskStatus::Queued)
                    .await
                    .unwrap();
            }
            assert_eq!(task.status, status);
        }

        let mut succeeded = new_task();
        succeeded.id = crate::domain::TaskId::parse("tsk_succeeded").unwrap();
        repository
            .create(&succeeded, &succeeded.created_event())
            .await
            .unwrap();
        let event = succeeded
            .fail(
                TaskError {
                    code: "TEST".to_owned(),
                    message: "terminal".to_owned(),
                    raw: None,
                },
                succeeded.created_at + Duration::seconds(1),
            )
            .unwrap();
        repository
            .persist_transition(&succeeded, &event, TaskStatus::Created)
            .await
            .unwrap();

        let mut active = repository.list_active().await.unwrap();
        active.sort_by_key(|task| task.id.as_str().to_owned());
        assert_eq!(
            active.iter().map(|task| task.status).collect::<Vec<_>>(),
            statuses
        );
    }

    #[tokio::test]
    async fn transition_persists_task_and_second_event_atomically() {
        let (_directory, _pool, repository) = setup().await;
        let mut task = new_task();
        repository
            .create(&task, &task.created_event())
            .await
            .expect("create should succeed");

        let at = task.created_at + Duration::seconds(1);
        let event = TaskStateMachine::transition(&mut task, TaskStatus::Validating, at)
            .expect("transition should succeed");
        let stored_event = repository
            .persist_transition(&task, &event, TaskStatus::Created)
            .await
            .expect("transition should commit");
        let found = repository
            .find_by_id(&task.id)
            .await
            .expect("lookup should succeed")
            .expect("task should exist");
        let events = repository
            .list_events(&task.id)
            .await
            .expect("events should load");

        assert_eq!(found.status, TaskStatus::Validating);
        assert_eq!(stored_event.sequence, 2);
        assert_eq!(
            events
                .iter()
                .map(|event| event.sequence)
                .collect::<Vec<_>>(),
            [1, 2]
        );
        assert_eq!(
            repository.list_recent("project-1", 1).await.unwrap().len(),
            1
        );
    }

    #[tokio::test]
    async fn recent_snapshot_includes_an_old_active_task_beyond_the_history_limit() {
        let (_directory, pool, repo) = setup().await;
        let task = new_task();
        repo.create(&task, &task.created_event()).await.unwrap();
        for day in 2..=14 {
            sqlx::query("INSERT INTO tasks (id, project_id, workflow_id, workflow_version_id, recipe_id, status, created_at, finished_at)
                         VALUES (?, 'project-1', 'workflow-1', 'workflow-version-1', 'recipe-1', 'CANCELLED', ?, ?)")
                .bind(format!("tsk_history-{day}")).bind(format!("2026-01-{day:02}T00:00:00Z"))
                .bind(format!("2026-01-{day:02}T00:00:00Z")).execute(&pool).await.unwrap();
        }
        let recent = repo.list_recent("project-1", 10).await.unwrap();
        assert!(recent.iter().all(|found| found.id != task.id));
        let visible = repo.list_recent_with_active("project-1", 10).await.unwrap();
        assert_eq!(visible.len(), 11);
        assert!(visible.iter().any(|found| found.id == task.id));
        assert!(repo
            .list_recent_with_active("project-other", 10)
            .await
            .unwrap()
            .is_empty());
    }

    #[tokio::test]
    async fn list_recent_is_scoped_to_project() {
        let (_directory, pool, repository) = setup().await;
        sqlx::query(
            "INSERT INTO projects (id, name, root_path, created_at, updated_at)
             VALUES ('project-2', 'Other', 'C:/other', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        )
        .execute(&pool)
        .await
        .unwrap();
        let first = new_task();
        let second = Task::new(
            "project-2",
            "workflow-1",
            "workflow-version-1",
            "recipe-1",
            first.created_at + Duration::seconds(1),
        );
        repository
            .create(&first, &first.created_event())
            .await
            .unwrap();
        repository
            .create(&second, &second.created_event())
            .await
            .unwrap();

        assert_eq!(
            repository.list_recent("project-1", 10).await.unwrap().len(),
            1
        );
        assert_eq!(
            repository.list_recent("project-2", 10).await.unwrap().len(),
            1
        );
    }

    #[tokio::test]
    async fn persists_created_to_failed_transition_and_failed_event() {
        let (_directory, _pool, repository) = setup().await;
        let mut task = new_task();
        repository
            .create(&task, &task.created_event())
            .await
            .expect("create should succeed");

        let failed_at = task.created_at + Duration::seconds(1);
        let event = task
            .fail(
                TaskError {
                    code: "TEST_FAILURE".to_owned(),
                    message: "expected failure".to_owned(),
                    raw: None,
                },
                failed_at,
            )
            .expect("failure transition should succeed");
        repository
            .persist_transition(&task, &event, TaskStatus::Created)
            .await
            .expect("terminal failure transition should persist");

        let found = repository.find_by_id(&task.id).await.unwrap().unwrap();
        let events = repository.list_events(&task.id).await.unwrap();
        assert_eq!(found.status, TaskStatus::Failed);
        assert_eq!(found.finished_at, Some(failed_at));
        assert_eq!(
            events
                .iter()
                .map(|event| event.event_type)
                .collect::<Vec<_>>(),
            vec![TaskEventType::TaskCreated, TaskEventType::TaskFailed]
        );
    }

    #[tokio::test]
    async fn persists_complete_lifecycle_through_succeeded() {
        let (_directory, _pool, repository) = setup().await;
        let mut task = new_task();
        repository
            .create(&task, &task.created_event())
            .await
            .expect("create should succeed");

        let previous = task.status;
        let at = task.created_at + Duration::seconds(1);
        let event = TaskStateMachine::transition(&mut task, TaskStatus::Validating, at)
            .expect("transition should succeed");
        repository
            .persist_transition(&task, &event, previous)
            .await
            .unwrap();
        let previous = task.status;
        let at = task.created_at + Duration::seconds(2);
        let event = TaskStateMachine::transition(&mut task, TaskStatus::Preparing, at)
            .expect("transition should succeed");
        repository
            .persist_transition(&task, &event, previous)
            .await
            .unwrap();
        task.set_queue_number(Some(1)).unwrap();
        let previous = task.status;
        let at = task.created_at + Duration::seconds(3);
        let event = TaskStateMachine::transition(&mut task, TaskStatus::Queued, at)
            .expect("transition should succeed");
        repository
            .persist_transition(&task, &event, previous)
            .await
            .unwrap();
        let previous = task.status;
        let at = task.created_at + Duration::seconds(4);
        let event = TaskStateMachine::transition(&mut task, TaskStatus::Running, at)
            .expect("transition should succeed");
        repository
            .persist_transition(&task, &event, previous)
            .await
            .unwrap();
        let previous = task.status;
        let at = task.created_at + Duration::seconds(5);
        let event = TaskStateMachine::transition(&mut task, TaskStatus::Collecting, at)
            .expect("transition should succeed");
        repository
            .persist_transition(&task, &event, previous)
            .await
            .unwrap();
        let previous = task.status;
        let at = task.created_at + Duration::seconds(6);
        let event = task.succeed(at).expect("success transition should succeed");
        repository
            .persist_transition(&task, &event, previous)
            .await
            .expect("terminal success transition should persist");

        let found = repository.find_by_id(&task.id).await.unwrap().unwrap();
        let events = repository.list_events(&task.id).await.unwrap();
        assert_eq!(found.status, TaskStatus::Succeeded);
        assert_eq!(found.current_node_id, None);
        assert_eq!(
            events
                .iter()
                .map(|event| event.event_type)
                .collect::<Vec<_>>(),
            vec![
                TaskEventType::TaskCreated,
                TaskEventType::TaskValidating,
                TaskEventType::TaskPreparing,
                TaskEventType::TaskQueued,
                TaskEventType::TaskRunning,
                TaskEventType::TaskCollecting,
                TaskEventType::TaskSucceeded,
            ]
        );
    }

    #[tokio::test]
    async fn event_failure_rolls_back_task_update() {
        let (_directory, _pool, repository) = setup().await;
        let mut task = new_task();
        repository
            .create(&task, &task.created_event())
            .await
            .expect("create should succeed");
        let created_event_id = repository.list_events(&task.id).await.unwrap()[0]
            .id
            .clone();

        let transition_at = task.created_at + Duration::seconds(1);
        let event = TaskStateMachine::transition(&mut task, TaskStatus::Validating, transition_at)
            .expect("transition should succeed");
        let mut duplicate_event = event;
        duplicate_event.id = created_event_id;

        assert!(repository
            .persist_transition(&task, &duplicate_event, TaskStatus::Created)
            .await
            .is_err());
        let found = repository
            .find_by_id(&task.id)
            .await
            .unwrap()
            .expect("task should remain");
        let events = repository.list_events(&task.id).await.unwrap();

        assert_eq!(found.status, TaskStatus::Created);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].sequence, 1);
    }

    #[tokio::test]
    async fn progress_modes_round_trip_and_corrupt_progress_is_rejected() {
        let (_directory, pool, repository) = setup().await;
        let mut task = new_task();
        task.progress = TaskProgress::node("3").unwrap();
        task.current_node_id = Some("3".to_owned());
        repository
            .create(&task, &task.created_event())
            .await
            .expect("node progress task should create");
        assert_eq!(
            repository.find_by_id(&task.id).await.unwrap(),
            Some(task.clone())
        );

        sqlx::query("UPDATE tasks SET progress_mode = 'step', progress_current = 2, progress_total = NULL WHERE id = ?")
            .bind(task.id.as_str())
            .execute(&pool)
            .await
            .expect("corrupt progress should be writable for test");
        assert!(repository.find_by_id(&task.id).await.is_err());
    }

    #[tokio::test]
    async fn unknown_database_status_is_not_silently_converted() {
        let (_directory, pool, repository) = setup().await;
        let task = new_task();
        repository
            .create(&task, &task.created_event())
            .await
            .expect("create should succeed");
        sqlx::query("UPDATE tasks SET status = 'FOOBAR' WHERE id = ?")
            .bind(task.id.as_str())
            .execute(&pool)
            .await
            .expect("corrupt status should be writable for test");

        assert!(repository.find_by_id(&task.id).await.is_err());
    }

    #[tokio::test]
    async fn runtime_updates_round_trip_and_stale_status_is_rejected() {
        let (_directory, _pool, repository) = setup().await;
        let mut task = new_task();
        repository
            .create(&task, &task.created_event())
            .await
            .expect("create should succeed");

        let validating_at = task.created_at + Duration::seconds(1);
        let validating_event =
            TaskStateMachine::transition(&mut task, TaskStatus::Validating, validating_at)
                .expect("validating transition should succeed");
        repository
            .persist_transition(&task, &validating_event, TaskStatus::Created)
            .await
            .expect("validating transition should persist");

        let preparing_at = task.created_at + Duration::seconds(2);
        let preparing_event =
            TaskStateMachine::transition(&mut task, TaskStatus::Preparing, preparing_at)
                .expect("preparing transition should succeed");
        repository
            .persist_transition(&task, &preparing_event, TaskStatus::Validating)
            .await
            .expect("preparing transition should persist");

        let prepared_event = task
            .prepare_submission(
                "550e8400-e29b-41d4-a716-446655440000",
                "client-1",
                task.created_at + Duration::seconds(3),
            )
            .expect("submission should prepare");
        repository
            .persist_runtime_update(&task, &prepared_event)
            .await
            .expect("submission preparation should persist");
        let stale_task = task.clone();

        task.set_queue_number(Some(4))
            .expect("queue number should be set");
        let queued_at = task.created_at + Duration::seconds(4);
        let queued_event = TaskStateMachine::transition(&mut task, TaskStatus::Queued, queued_at)
            .expect("queued transition should succeed");
        repository
            .persist_transition(&task, &queued_event, TaskStatus::Preparing)
            .await
            .expect("queued transition should persist");

        assert!(repository
            .persist_runtime_update(&stale_task, &prepared_event)
            .await
            .is_err());
        let found = repository
            .find_by_id(&task.id)
            .await
            .expect("task lookup should succeed")
            .expect("task should exist");
        assert_eq!(found.status, TaskStatus::Queued);
        assert_eq!(
            found.prompt_id.as_deref(),
            Some("550e8400-e29b-41d4-a716-446655440000")
        );
        assert_eq!(repository.list_events(&task.id).await.unwrap().len(), 5);
    }

    #[tokio::test]
    async fn submission_idempotency_lookup_survives_repository_reload() {
        let (_directory, _pool, repository) = setup().await;
        let mut task = new_task();
        task.submission_idempotency_key = Some("request-idempotent".to_owned());
        repository
            .create(&task, &task.created_event())
            .await
            .expect("create should succeed");
        let base = task.created_at;
        let validating = TaskStateMachine::transition(
            &mut task,
            TaskStatus::Validating,
            base + Duration::seconds(1),
        )
        .unwrap();
        repository
            .persist_transition(&task, &validating, TaskStatus::Created)
            .await
            .unwrap();
        let preparing = TaskStateMachine::transition(
            &mut task,
            TaskStatus::Preparing,
            base + Duration::seconds(2),
        )
        .unwrap();
        repository
            .persist_transition(&task, &preparing, TaskStatus::Validating)
            .await
            .unwrap();
        let prepared = task
            .prepare_submission_with_identity(
                "prompt-idempotent",
                "client-idempotent",
                Some("gen-idempotent"),
                Some("request-idempotent"),
                Some("compiled-idempotent"),
                base + Duration::seconds(3),
            )
            .unwrap();
        repository
            .persist_runtime_update(&task, &prepared)
            .await
            .unwrap();

        let found = repository
            .find_by_submission_idempotency_key("project-1", "request-idempotent")
            .await
            .unwrap()
            .expect("idempotency key should resolve to the original task");
        assert_eq!(found.id, task.id);
        assert!(repository
            .find_by_submission_idempotency_key("project-1", "other-request")
            .await
            .unwrap()
            .is_none());
    }

    #[tokio::test]
    async fn same_project_and_same_key_are_rejected_by_the_database() {
        let (_directory, _pool, repository) = setup().await;
        let mut first = new_task();
        first.submission_idempotency_key = Some("same-project-key".to_owned());
        repository
            .create(&first, &first.created_event())
            .await
            .expect("first task should create");

        let mut duplicate = new_task();
        duplicate.submission_idempotency_key = Some("same-project-key".to_owned());
        let result = repository
            .create(&duplicate, &duplicate.created_event())
            .await;
        assert!(matches!(result, Err(RepositoryError::Integrity { .. })));
    }

    #[tokio::test]
    async fn different_projects_may_reuse_the_same_key() {
        let (_directory, pool, repository) = setup().await;
        sqlx::query(
            "INSERT INTO projects (id, name, root_path, created_at, updated_at)
             VALUES ('project-2', 'Project 2', 'C:/project-2',
                     '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        )
        .execute(&pool)
        .await
        .expect("second project should exist");
        let mut first = new_task();
        first.submission_idempotency_key = Some("cross-project-key".to_owned());
        repository
            .create(&first, &first.created_event())
            .await
            .expect("first task should create");

        let mut second = Task::new(
            "project-2",
            "workflow-1",
            "workflow-version-1",
            "recipe-1",
            Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 1).unwrap(),
        );
        second.submission_idempotency_key = Some("cross-project-key".to_owned());
        repository
            .create(&second, &second.created_event())
            .await
            .expect("same key should be allowed in another project");
    }

    #[tokio::test]
    async fn concurrent_same_key_inserts_have_one_database_winner() {
        let (_directory, _pool, repository) = setup().await;
        let repository = std::sync::Arc::new(repository);
        let mut first = new_task();
        first.submission_idempotency_key = Some("concurrent-key".to_owned());
        let mut second = new_task();
        second.submission_idempotency_key = Some("concurrent-key".to_owned());
        let first_event = first.created_event();
        let second_event = second.created_event();
        let (first_result, second_result) = tokio::join!(
            repository.create(&first, &first_event),
            repository.create(&second, &second_event)
        );
        assert_eq!(
            [first_result.is_ok(), second_result.is_ok()]
                .into_iter()
                .filter(|value| *value)
                .count(),
            1
        );
    }

    #[tokio::test]
    async fn legacy_null_identity_remains_readable() {
        let (_directory, _pool, repository) = setup().await;
        let task = new_task();
        repository
            .create(&task, &task.created_event())
            .await
            .expect("legacy-compatible task should create");
        let restored = repository
            .find_by_id(&task.id)
            .await
            .unwrap()
            .expect("legacy-compatible task should load");
        assert!(restored.submission_idempotency_key.is_none());
        assert_eq!(restored.submission_attempt, 1);
        assert!(restored.parent_task_id.is_none());
    }

    #[tokio::test]
    async fn retry_identity_round_trips_without_mutating_parent_task() {
        let (_directory, _pool, repository) = setup().await;
        let mut parent = new_task();
        parent.submission_idempotency_key = Some("attempt-1".to_owned());
        repository
            .create(&parent, &parent.created_event())
            .await
            .expect("parent task should create");

        let mut retry = new_task();
        retry.submission_idempotency_key = Some("attempt-2".to_owned());
        retry.submission_attempt = 2;
        retry.parent_task_id = Some(parent.id.clone());
        repository
            .create(&retry, &retry.created_event())
            .await
            .expect("retry task should create");

        let restored = repository
            .find_by_id(&retry.id)
            .await
            .unwrap()
            .expect("retry task should load");
        assert_eq!(restored.submission_attempt, 2);
        assert_eq!(restored.parent_task_id, Some(parent.id.clone()));
        let parent_restored = repository
            .find_by_id(&parent.id)
            .await
            .unwrap()
            .expect("parent task should remain");
        assert_eq!(parent_restored.submission_attempt, 1);
        assert_eq!(
            parent_restored.submission_idempotency_key.as_deref(),
            Some("attempt-1")
        );
    }
}
