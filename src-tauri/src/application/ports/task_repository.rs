use super::RepositoryError;
use crate::domain::{NewTaskEvent, StoredTaskEvent, Task, TaskId, TaskStatus, TaskTelemetry};
use async_trait::async_trait;

/// Read-only persisted diagnostic facts, not an executable Task. Intentionally
/// excludes prompt, workflow source, paths, raw error and write/state operations.
#[derive(Clone, Debug, PartialEq)]
pub struct TaskDiagnosticFacts {
    pub id: TaskId,
    pub project_id: String,
    pub status: TaskStatus,
    pub error_code: Option<String>,
    pub telemetry: TaskTelemetry,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub queued_at: Option<chrono::DateTime<chrono::Utc>>,
    pub started_at: Option<chrono::DateTime<chrono::Utc>>,
    pub finished_at: Option<chrono::DateTime<chrono::Utc>>,
}

impl From<&Task> for TaskDiagnosticFacts {
    fn from(task: &Task) -> Self {
        Self {
            id: task.id.clone(),
            project_id: task.project_id.clone(),
            status: task.status,
            error_code: task.error.as_ref().map(|error| error.code.clone()),
            telemetry: task.telemetry.clone(),
            created_at: task.created_at,
            queued_at: task.queued_at,
            started_at: task.started_at,
            finished_at: task.finished_at,
        }
    }
}

#[async_trait]
pub trait TaskRepository: Send + Sync {
    /// Production implementations read facts without weakening executable Task validation.
    async fn list_recent_diagnostic_facts(
        &self,
        project_id: &str,
        limit: u32,
    ) -> Result<Vec<TaskDiagnosticFacts>, RepositoryError> {
        Ok(self
            .list_recent(project_id, limit.min(50))
            .await?
            .iter()
            .map(TaskDiagnosticFacts::from)
            .collect())
    }

    async fn find_diagnostic_facts(
        &self,
        project_id: &str,
        task_id: &TaskId,
    ) -> Result<Option<TaskDiagnosticFacts>, RepositoryError> {
        Ok(self
            .find_by_id(task_id)
            .await?
            .filter(|task| task.project_id == project_id)
            .as_ref()
            .map(TaskDiagnosticFacts::from))
    }
    async fn create(
        &self,
        task: &Task,
        created_event: &NewTaskEvent,
    ) -> Result<StoredTaskEvent, RepositoryError>;

    async fn persist_transition(
        &self,
        task: &Task,
        event: &NewTaskEvent,
        expected_previous_status: TaskStatus,
    ) -> Result<StoredTaskEvent, RepositoryError>;

    /// Atomically transitions a cancellable task to `CANCEL_REQUESTED` via status-only CAS,
    /// preserving any concurrently persisted runtime fields (such as `prompt_id` or telemetry)
    /// and returning the freshly read `Task`. Returns `Ok(None)` when the task does not exist
    /// or its status already moved past `expected_previous_status`.
    async fn persist_cancel_request(
        &self,
        task_id: &TaskId,
        event: &NewTaskEvent,
        expected_previous_status: TaskStatus,
    ) -> Result<Option<Task>, RepositoryError> {
        let Some(mut current) = self.find_by_id(task_id).await? else {
            return Ok(None);
        };
        if current.status != expected_previous_status {
            return Ok(None);
        }
        current.status = TaskStatus::CancelRequested;
        self.persist_transition(&current, event, expected_previous_status)
            .await?;
        Ok(Some(current))
    }

    async fn persist_runtime_update(
        &self,
        task: &Task,
        event: &NewTaskEvent,
    ) -> Result<StoredTaskEvent, RepositoryError>;

    async fn find_by_id(&self, task_id: &TaskId) -> Result<Option<Task>, RepositoryError>;

    /// Loads a set of tasks for list hydration.  Lightweight repositories may
    /// use the compatible single-row fallback; production repositories should
    /// override this with one set-based query.
    async fn find_many_by_ids(&self, task_ids: &[TaskId]) -> Result<Vec<Task>, RepositoryError> {
        let mut tasks = Vec::with_capacity(task_ids.len());
        for task_id in task_ids {
            if let Some(task) = self.find_by_id(task_id).await? {
                tasks.push(task);
            }
        }
        Ok(tasks)
    }

    /// Finds the original task for a caller-owned submission idempotency key.
    /// Implementations must use the indexed task identity column; task event
    /// history is retained for audit only and is not a production lookup path.
    async fn find_by_submission_idempotency_key(
        &self,
        project_id: &str,
        key: &str,
    ) -> Result<Option<Task>, RepositoryError>;

    async fn list_recent(&self, project_id: &str, limit: u32)
        -> Result<Vec<Task>, RepositoryError>;

    /// Latest history plus every visible active task. The SQLite adapter
    /// reads these from a single snapshot to avoid dropping a transitioning task.
    async fn list_recent_with_active(
        &self,
        project_id: &str,
        limit: u32,
    ) -> Result<Vec<Task>, RepositoryError> {
        let mut tasks = self.list_recent(project_id, limit).await?;
        let seen: std::collections::HashSet<_> = tasks.iter().map(|task| task.id.clone()).collect();
        tasks.extend(
            self.list_active()
                .await?
                .into_iter()
                .filter(|task| task.project_id == project_id && !seen.contains(&task.id)),
        );
        Ok(tasks)
    }

    async fn list_active(&self) -> Result<Vec<Task>, RepositoryError>;

    async fn active_count_for_memory_release(&self) -> Result<usize, RepositoryError> {
        Ok(self
            .list_active()
            .await?
            .into_iter()
            .filter(|task| !task.status.is_terminal())
            .count())
    }

    /// Hides a finished task record from task lists (soft delete). Generated
    /// files, assets and the audit trail are kept. Returns false when the task
    /// is not in this project or not finished.
    async fn hide_finished(
        &self,
        project_id: &str,
        task_id: &TaskId,
        hidden_at: chrono::DateTime<chrono::Utc>,
    ) -> Result<bool, RepositoryError> {
        let _ = (project_id, task_id, hidden_at);
        Ok(false)
    }

    async fn list_events(&self, task_id: &TaskId) -> Result<Vec<StoredTaskEvent>, RepositoryError>;
}
